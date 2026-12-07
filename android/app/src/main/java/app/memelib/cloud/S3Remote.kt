package app.memelib.cloud

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import java.io.IOException
import java.util.concurrent.TimeUnit

/** The bucket as the mailbox sees it. Everything above this interface knows nothing about HTTP or S3's XML. */
interface Remote {
  suspend fun put(key: ObjectKey, body: ByteArray, contentType: String)

  /** `null` when the key is not there; every other failure is an exception. */
  suspend fun get(key: ObjectKey): ByteArray?

  /** Size only, without downloading. */
  suspend fun head(key: ObjectKey): Long?

  /** Sorted by key and followed through every continuation token, not just the first page. */
  suspend fun list(prefix: String): List<ObjectInfo>

  /** A key that is already gone counts as success. */
  suspend fun delete(key: ObjectKey)

  /** A plain GET URL that needs no headers; [ttlSecs] is 1..604800. */
  fun presignGet(key: ObjectKey, ttlSecs: Long): String
}

/** A request that is signed and ready to send. */
class Prepared(val method: String, val url: String, val headers: List<Pair<String, String>>)

class S3Remote(
  private val config: CloudConfig,
  private val client: OkHttpClient = defaultClient(),
  private val clock: () -> Long = System::currentTimeMillis,
) : Remote {
  private val endpoint = config.validate()
  private val signer = Sigv4.Signer(config.accessKey, config.secret.expose(), config.region)

  private fun hostAndPath(key: ObjectKey?): Pair<String, String> = when (config.addressing) {
    Addressing.PATH -> endpoint.hostHeader() to (if (key != null) "/${config.bucket}/$key" else "/${config.bucket}")
    Addressing.VIRTUAL_HOST -> endpoint.hostHeader(config.bucket) to (if (key != null) "/$key" else "/")
  }

  /** Signs a request without sending it; tests and the real calls share this path. */
  fun prepare(method: String, key: ObjectKey?, query: List<Pair<String, String>>, body: ByteArray, atMs: Long): Prepared {
    val (host, path) = hostAndPath(key)
    val date = Sigv4.amzDate(atMs)
    val payloadHash = Sigv4.sha256Hex(body)
    val signed = listOf("host" to host, "x-amz-content-sha256" to payloadHash, "x-amz-date" to date)
    val canonical = Sigv4.canonicalRequest(method, path, query, signed, payloadHash)
    val authorization = signer.authorization(date, canonical.signedHeaders, canonical.text)
    var url = "${endpoint.scheme}://$host${Sigv4.uriEncode(path, false)}"
    if (query.isNotEmpty()) url += "?" + Sigv4.canonicalQuery(query)
    return Prepared(
      method, url,
      listOf("x-amz-content-sha256" to payloadHash, "x-amz-date" to date, "authorization" to authorization),
    )
  }

  fun presignGetAt(key: ObjectKey, ttlSecs: Long, atMs: Long): String {
    val (host, path) = hostAndPath(key)
    val query = Sigv4.presignQuery(signer, "GET", host, path, emptyList(), atMs, ttlSecs) ?: throw CloudError.PresignTtl(ttlSecs)
    return "${endpoint.scheme}://$host${Sigv4.uriEncode(path, false)}?$query"
  }

  override fun presignGet(key: ObjectKey, ttlSecs: Long): String = presignGetAt(key, ttlSecs, clock())

  private class Reply(val status: Int, val contentLength: Long?, val body: ByteArray) {
    val ok get() = status in 200..299

    /** NoSuchBucket is also a 404, but it means the settings are wrong, not that the file is missing. */
    val keyIsAbsent get() = status == 404 && !String(body, Charsets.UTF_8).contains("<Code>NoSuchBucket</Code>")

    fun toError(): CloudError {
      val text = String(body, Charsets.UTF_8)
      return CloudError.Http(status, xmlFirst(text, "Code").orEmpty(), xmlFirst(text, "Message").orEmpty())
    }
  }

  private suspend fun call(method: String, key: ObjectKey?, query: List<Pair<String, String>>, body: ByteArray?, contentType: String?): Reply {
    val prepared = prepare(method, key, query, body ?: ByteArray(0), clock())
    val builder = Request.Builder().url(prepared.url)
    prepared.headers.forEach { (k, v) -> builder.header(k, v) }
    when (method) {
      "PUT" -> builder.put(body!!.toRequestBody((contentType ?: "application/octet-stream").toMediaType()))
      "GET" -> builder.get()
      "HEAD" -> builder.head()
      "DELETE" -> builder.delete()
      else -> error("沒有 $method 這個動作")
    }
    return withContext(Dispatchers.IO) {
      try {
        client.newCall(builder.build()).execute().use { resp ->
          Reply(resp.code, resp.header("Content-Length")?.toLongOrNull(), if (method == "HEAD") ByteArray(0) else resp.body.bytes())
        }
      } catch (e: IOException) {
        throw CloudError.Transport(e.message ?: e.javaClass.simpleName, e)
      }
    }
  }

  override suspend fun put(key: ObjectKey, body: ByteArray, contentType: String) {
    val r = call("PUT", key, emptyList(), body, contentType)
    if (!r.ok) throw r.toError()
  }

  override suspend fun get(key: ObjectKey): ByteArray? {
    val r = call("GET", key, emptyList(), null, null)
    return when {
      r.keyIsAbsent -> null
      r.ok -> r.body
      else -> throw r.toError()
    }
  }

  override suspend fun head(key: ObjectKey): Long? {
    val r = call("HEAD", key, emptyList(), null, null)
    return when {
      r.status == 404 -> null
      r.ok -> r.contentLength ?: throw CloudError.BadResponse("HEAD 沒有 Content-Length")
      else -> throw CloudError.Http(r.status, "", "HEAD 沒有內文，看不到錯誤碼")
    }
  }

  override suspend fun list(prefix: String): List<ObjectInfo> {
    val out = ArrayList<ObjectInfo>()
    var token: String? = null
    while (true) {
      val query = mutableListOf("list-type" to "2", "prefix" to prefix)
      token?.let { query += "continuation-token" to it }
      val r = call("GET", null, query, null, null)
      if (!r.ok) throw r.toError()
      val xml = String(r.body, Charsets.UTF_8)
      for (block in xmlBlocks(xml, "Contents")) {
        val key = xmlFirst(block, "Key") ?: throw CloudError.BadResponse("清單項目沒有 Key")
        val size = xmlFirst(block, "Size")?.toLongOrNull() ?: throw CloudError.BadResponse("$key 沒有合法的 Size")
        val objectKey = try {
          ObjectKey.of(key)
        } catch (e: CloudError.BadKey) {
          throw CloudError.BadResponse(e.message.orEmpty())
        }
        out += ObjectInfo(objectKey, size)
      }
      if (xmlFirst(xml, "IsTruncated") == "true") {
        token = xmlFirst(xml, "NextContinuationToken") ?: throw CloudError.BadResponse("清單說還有下一頁卻沒給 token")
      } else {
        return out
      }
    }
  }

  override suspend fun delete(key: ObjectKey) {
    val r = call("DELETE", key, emptyList(), null, null)
    if (!(r.ok || r.keyIsAbsent)) throw r.toError()
  }

  companion object {
    fun defaultClient(): OkHttpClient = OkHttpClient.Builder()
      .connectTimeout(15, TimeUnit.SECONDS)
      .callTimeout(120, TimeUnit.SECONDS)
      .build()

    private fun xmlUnescape(s: String) = s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")

    /** First `<tag>…</tag>`, unescaped. S3's answers are flat, so a real XML parser would be more than this needs. */
    internal fun xmlFirst(xml: String, tag: String): String? {
      val open = "<$tag>"
      val start = xml.indexOf(open).takeIf { it >= 0 }?.plus(open.length) ?: return null
      val end = xml.indexOf("</$tag>", start).takeIf { it >= 0 } ?: return null
      return xmlUnescape(xml.substring(start, end))
    }

    internal fun xmlBlocks(xml: String, tag: String): List<String> {
      val open = "<$tag>"
      val close = "</$tag>"
      val out = ArrayList<String>()
      var at = 0
      while (true) {
        val i = xml.indexOf(open, at).takeIf { it >= 0 } ?: break
        val from = i + open.length
        val j = xml.indexOf(close, from).takeIf { it >= 0 } ?: break
        out += xml.substring(from, j)
        at = j + close.length
      }
      return out
    }
  }
}
