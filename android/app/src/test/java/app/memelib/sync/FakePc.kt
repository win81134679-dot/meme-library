package app.memelib.sync

import app.memelib.model.Change
import app.memelib.model.DeviceId
import app.memelib.model.Op
import app.memelib.model.Seq
import app.memelib.model.Sha256
import app.memelib.model.WireJson
import kotlinx.serialization.KSerializer
import mockwebserver3.Dispatcher
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import mockwebserver3.RecordedRequest
import mockwebserver3.SocketEffect
import okio.Buffer
import java.util.concurrent.CopyOnWriteArrayList

/**
 * The desktop host in memory behind a local HTTP server, answering the endpoints of docs/協定.md §4 with the same rules
 * (journal positions, `have_from_you` counted contiguously, push only of the asker's own changes, blobs by sha256).
 * The real `meme serve` is exercised by InteropTest; this one makes the corner cases cheap to set up.
 */
class FakePc(
  val device: DeviceId = DeviceId.parse("01KC0PCPC000000000000000PC"),
  val token: DeviceToken = DeviceToken.parse("0f".repeat(32)),
  /** Whose token [token] is. */
  val phone: DeviceId,
) : AutoCloseable {
  val journal = CopyOnWriteArrayList<Change>()
  val blobs = HashMap<Sha256, ByteArray>()
  val thumbs = HashMap<Sha256, ByteArray>()

  /** `"GET /changes?since=0&limit=500"`-style lines in arrival order. */
  val log = CopyOnWriteArrayList<String>()

  /** How many changes each `POST /changes` carried. */
  val pushedBatches = CopyOnWriteArrayList<Int>()

  /** From the n-th `GET /changes` on (1-based), drop the connection: a link cut off halfway (OkHttp's own retry fails too). */
  var cutOffPull: Int? = null
  /** Replace the page the host would send. */
  var pageOverride: ((Page) -> Page)? = null
  /** Forget every token, as when the desktop removes the phone. */
  var revoked = false

  private var pulls = 0
  private val server = MockWebServer()

  init {
    server.dispatcher = object : Dispatcher() {
      override fun dispatch(request: RecordedRequest): MockResponse = handle(request)
    }
    server.start()
  }

  val addr: String get() = "${server.hostName}:${server.port}"

  fun add(change: Change) {
    if (journal.none { it.device == change.device && it.seq == change.seq }) journal += change
  }

  override fun close() = server.close()

  private fun <T> json(serializer: KSerializer<T>, value: T, code: Int = 200) =
    MockResponse.Builder().code(code).addHeader("Content-Type", "application/json").body(WireJson.encodeToString(serializer, value)).build()

  private fun error(code: Int, error: String, message: String) = json(ErrorBody.serializer(), ErrorBody(error, message), code)

  private fun bytes(b: ByteArray) = MockResponse.Builder().code(200).body(Buffer().write(b)).build()

  private fun haveFrom(d: DeviceId): Long {
    val seqs = journal.filter { it.device == d }.map { it.seq.value }.toSet()
    var n = 0L
    while (n + 1 in seqs) n++
    return n
  }

  private fun handle(request: RecordedRequest): MockResponse {
    val path = request.url.encodedPath
    val target = path + (request.url.encodedQuery?.let { "?$it" } ?: "")
    log += "${request.method} $target"
    val authed = !revoked && request.headers["Authorization"] == "Bearer ${token.expose()}"
    if (path == "/status") {
      val head = LogPos(journal.size.toLong())
      return json(
        Status.serializer(),
        if (authed) Status("meme", 1, "0.1.0", device, true, head, Seq(haveFrom(phone)))
        else Status("meme", 1, "0.1.0", device, false),
      )
    }
    if (!authed) return error(401, "unauthorized", "沒有配對或權杖失效")
    val body = request.body?.toByteArray() ?: ByteArray(0)
    return when {
      path == "/changes" && request.method == "GET" -> {
        pulls++
        if (cutOffPull?.let { pulls >= it } == true) return MockResponse.Builder().onResponseStart(SocketEffect.CloseSocket()).build()
        val since = request.url.queryParameter("since")!!.toLong()
        val limit = request.url.queryParameter("limit")!!.toInt().coerceIn(1, Protocol.PAGE_MAX)
        val head = journal.size.toLong()
        val rows = journal.drop(since.toInt().coerceAtMost(journal.size)).take(limit)
        val next = if (rows.isEmpty()) since else since + rows.size
        val page = Page(rows, LogPos(next), LogPos(head), next < head)
        json(Page.serializer(), pageOverride?.invoke(page) ?: page)
      }
      path == "/changes" && request.method == "POST" -> {
        val req = WireJson.decodeFromString(PushRequest.serializer(), String(body, Charsets.UTF_8))
        if (req.changes.any { it.device != phone }) return error(403, "forbidden", "只能推自己的 Change")
        pushedBatches += req.changes.size
        val results = req.changes.map { c ->
          if (journal.any { it.device == c.device && it.seq == c.seq }) ApplyResult.DUPLICATE else ApplyResult.NEW.also { journal += c }
        }
        json(PushResponse.serializer(), PushResponse(results))
      }
      path.startsWith("/blob/") && request.method == "GET" -> blobs[Sha256.parse(path.removePrefix("/blob/"))]?.let(::bytes)
        ?: error(404, "not_found", "找不到")
      path.startsWith("/thumb/") -> thumbs[Sha256.parse(path.removePrefix("/thumb/"))]?.let(::bytes) ?: error(404, "not_found", "找不到")
      path.startsWith("/blob/") && request.method == "PUT" -> {
        val sha = Sha256.parse(path.removePrefix("/blob/"))
        if (Sha256.of(body) != sha) return error(422, "hash_mismatch", "sha256 不對")
        val had = blobs.put(sha, body) != null
        MockResponse.Builder().code(if (had) 204 else 201).build()
      }
      path == "/blobs/missing" -> {
        val mine = journal.filter { it.device == phone }.mapNotNull { (it.op as? Op.AddMeme)?.sha256 }.distinct()
        json(MissingBlobs.serializer(), MissingBlobs(mine.filter { it !in blobs }))
      }
      else -> error(404, "not_found", "沒有這個端點")
    }
  }
}
