package app.memelib.sync

import app.memelib.model.Change
import app.memelib.model.DeviceId
import app.memelib.model.ParseError
import app.memelib.model.Sha256
import app.memelib.model.WireJson
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerializationException
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import java.io.IOException
import java.util.concurrent.TimeUnit

/** Every way a direct request can fail. The screens and the sync loop branch on the type, never on the message. */
sealed class DirectError(message: String) : Exception(message) {
  /** No token, or the computer no longer knows it (re-paired elsewhere, library replaced): pair again. */
  class Unauthorized : DirectError("沒有配對或權杖失效")
  class Refused(val refusal: PairRefusal, val serverMessage: String) : DirectError("${refusal.code}：$serverMessage")
  class Forbidden(detail: String) : DirectError(detail)
  class BadRequest(detail: String) : DirectError(detail)
  class Protocol(detail: String) : DirectError(detail)
  class Transport(detail: String, cause: Throwable? = null) : DirectError(detail) {
    init {
      cause?.let(::initCause)
    }
  }
  /** `429 too_many_attempts`: this address guessed wrong too often; [retryAfterSeconds] comes from `Retry-After`. */
  class TooManyAttempts(val retryAfterSeconds: Long?) : DirectError("嘗試太多次")
  class HashMismatch(val expected: Sha256, val actual: Sha256) : DirectError("內容的 sha256 是 $actual，跟要的 $expected 不同")
}

/** The host as the sync loop sees it; [HttpPeer] is the real one. */
interface Peer {
  suspend fun status(): Status
  suspend fun pull(since: LogPos, limit: Int): Page
  suspend fun push(changes: List<Change>): List<ApplyResult>
  suspend fun getBlob(sha: Sha256): ByteArray?
  suspend fun getThumb(sha: Sha256): ByteArray?
  suspend fun missingBlobs(): List<Sha256>
  suspend fun putBlob(sha: Sha256, bytes: ByteArray)
}

/** `base` is `IP:port` (as in the QR code) or a full `http://` URL. Redirects are errors so the token never leaves the host. */
class DirectClient(base: String, private val http: OkHttpClient = defaultHttp()) {
  private val root = (if (base.startsWith("http://")) base else "http://$base").trimEnd('/')

  /** Trades a PIN or a QR pair_token for a device token. No token is needed for this one. */
  suspend fun pair(secret: PairSecret, device: DeviceId, name: String): PairResponse {
    val body = WireJson.encodeToString(PairRequest.serializer(), PairRequest.of(secret, device, name))
    return call(Request.Builder().url("$root/pair").post(body.toRequestBody(JSON)).build(), PairResponse.serializer())
  }

  /** `GET /status` without a token: is this address a meme library at all, and which one. */
  suspend fun publicStatus(): Status = call(Request.Builder().url("$root/status").get().build(), Status.serializer())

  fun peer(token: DeviceToken): Peer = HttpPeer(token)

  private inner class HttpPeer(token: DeviceToken) : Peer {
    private val auth = "Bearer ${token.expose()}"

    private fun get(path: String) = Request.Builder().url("$root$path").header("Authorization", auth).get().build()

    override suspend fun status() = call(get("/status"), Status.serializer())

    override suspend fun pull(since: LogPos, limit: Int) = call(get("/changes?since=${since.value}&limit=$limit"), Page.serializer())

    override suspend fun push(changes: List<Change>): List<ApplyResult> {
      val body = WireJson.encodeToString(PushRequest.serializer(), PushRequest(changes))
      val req = Request.Builder().url("$root/changes").header("Authorization", auth).post(body.toRequestBody(JSON)).build()
      return call(req, PushResponse.serializer()).results
    }

    override suspend fun getBlob(sha: Sha256) = bytes(get("/blob/$sha"), Protocol.BLOB_MAX_BYTES)

    override suspend fun getThumb(sha: Sha256) = bytes(get("/thumb/$sha"), Protocol.THUMB_MAX_BYTES)

    override suspend fun missingBlobs() = call(get("/blobs/missing"), MissingBlobs.serializer()).missing

    override suspend fun putBlob(sha: Sha256, bytes: ByteArray) {
      val req = Request.Builder().url("$root/blob/$sha").header("Authorization", auth)
        .put(bytes.toRequestBody(OCTETS)).build()
      execute(req) { resp -> if (!resp.isSuccessful) throw statusError(resp) }
    }
  }

  private suspend fun <T> call(req: Request, serializer: KSerializer<T>): T = execute(req) { resp ->
    if (!resp.isSuccessful) throw statusError(resp)
    val text = resp.body.string()
    try {
      WireJson.decodeFromString(serializer, text)
    } catch (e: SerializationException) {
      throw DirectError.Protocol("回應不是預期的 JSON：${e.message}")
    } catch (e: ParseError) {
      throw DirectError.Protocol("回應裡有不合法的值：${e.message}")
    }
  }

  /** 404 is "the computer does not have it"; anything above [limit] bytes is a protocol error, not a picture. */
  private suspend fun bytes(req: Request, limit: Long): ByteArray? = execute(req) { resp ->
    when {
      resp.code == 404 -> null
      !resp.isSuccessful -> throw statusError(resp)
      else -> {
        val source = resp.body.source()
        if (source.request(limit + 1)) throw DirectError.Protocol("檔案超過 $limit 位元組")
        source.buffer.readByteArray()
      }
    }
  }

  private suspend fun <T> execute(req: Request, read: (Response) -> T): T = withContext(Dispatchers.IO) {
    try {
      http.newCall(req).execute().use { resp ->
        if (resp.isRedirect) throw DirectError.Protocol("電腦回了轉址（${resp.code}），不跟")
        read(resp)
      }
    } catch (e: IOException) {
      throw DirectError.Transport("連不到電腦：${e.message}", e)
    }
  }

  private fun statusError(resp: Response): DirectError {
    val body = runCatching { WireJson.decodeFromString(ErrorBody.serializer(), resp.body.string()) }.getOrNull()
    val message = body?.let { "${it.error}：${it.message}" } ?: "HTTP ${resp.code}"
    return when {
      resp.code == 401 -> DirectError.Unauthorized()
      resp.code == 429 -> DirectError.TooManyAttempts(resp.header("Retry-After")?.trim()?.toLongOrNull()?.takeIf { it >= 0 })
      resp.code == 403 && body != null && PairRefusal.of(body.error) != PairRefusal.OTHER ->
        DirectError.Refused(PairRefusal.of(body.error), body.message)
      resp.code == 403 -> DirectError.Forbidden(message)
      resp.code in setOf(400, 404, 413, 422) -> DirectError.BadRequest(message)
      else -> DirectError.Transport(message)
    }
  }

  companion object {
    private val JSON = "application/json; charset=utf-8".toMediaType()
    private val OCTETS = "application/octet-stream".toMediaType()

    fun defaultHttp(): OkHttpClient = OkHttpClient.Builder()
      .followRedirects(false).followSslRedirects(false)
      .connectTimeout(3, TimeUnit.SECONDS).readTimeout(60, TimeUnit.SECONDS).callTimeout(120, TimeUnit.SECONDS)
      .build()
  }
}
