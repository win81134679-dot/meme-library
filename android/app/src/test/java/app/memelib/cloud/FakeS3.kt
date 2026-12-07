package app.memelib.cloud

import mockwebserver3.Dispatcher
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import mockwebserver3.RecordedRequest
import okio.Buffer
import java.util.TreeMap
import java.util.concurrent.CopyOnWriteArrayList

/**
 * A minimal S3 in memory behind a local HTTP server: PUT, GET, HEAD, ListObjectsV2 and DELETE on a path-style bucket.
 * It recomputes every SigV4 signature (header form and presigned form) from what actually arrived, so a request signed
 * wrongly, or sent differently from how it was signed, is answered 403 like the real service would.
 */
class FakeS3(
  val accessKey: String = "AKFAKEACCESSKEY0001",
  private val secret: String = "fake-secret-for-tests-only",
  val region: String = "auto",
  val bucket: String = "memes",
  /** The fake service's idea of "now", for expiring presigned URLs. */
  var nowMs: () -> Long = System::currentTimeMillis,
  var pageSize: Int = 1000,
) : AutoCloseable {
  class Stored(val bytes: ByteArray, val contentType: String)

  val objects = TreeMap<String, Stored>()

  /** `"PUT key"`, `"GET key"`, `"HEAD key"`, `"DELETE key"`, `"LIST prefix"` in arrival order. */
  val log = CopyOnWriteArrayList<String>()

  private val server = MockWebServer()

  init {
    server.dispatcher = object : Dispatcher() {
      override fun dispatch(request: RecordedRequest): MockResponse = handle(request)
    }
    server.start()
  }

  val endpoint: String get() = "http://${server.hostName}:${server.port}"

  fun config(secretOverride: String? = null, addressing: Addressing = Addressing.PATH) =
    CloudConfig(endpoint, bucket, region, accessKey, Secret(secretOverride ?: secret), addressing)

  fun remote(secretOverride: String? = null, clock: () -> Long = System::currentTimeMillis) =
    S3Remote(config(secretOverride), clock = clock)

  fun put(key: String, bytes: ByteArray, contentType: String = "application/octet-stream") {
    objects[key] = Stored(bytes, contentType)
  }

  fun puts(): List<String> = log.filter { it.startsWith("PUT ") }.map { it.removePrefix("PUT ") }

  override fun close() = server.close()

  private fun reply(code: Int, body: String = "", contentType: String = "application/xml"): MockResponse =
    MockResponse.Builder().code(code).addHeader("Content-Type", contentType).body(body).build()

  private fun error(code: Int, s3Code: String, message: String) =
    reply(code, "<?xml version=\"1.0\"?><Error><Code>$s3Code</Code><Message>$message</Message></Error>")

  private fun handle(request: RecordedRequest): MockResponse {
    val url = request.url
    val path = decode(url.encodedPath)
    val query = (url.encodedQuery ?: "").split('&').filter { it.isNotEmpty() }.map {
      val i = it.indexOf('=')
      if (i < 0) decode(it) to "" else decode(it.substring(0, i)) to decode(it.substring(i + 1))
    }
    val body = bodyOf(request)

    val denied = verify(request, path, query, body)
    if (denied != null) return denied

    val bucketRoot = "/$bucket"
    if (path != bucketRoot && !path.startsWith("$bucketRoot/")) return error(404, "NoSuchBucket", "no such bucket")
    val key = path.removePrefix(bucketRoot).removePrefix("/")
    return when {
      key.isEmpty() && request.method == "GET" -> list(query)
      request.method == "PUT" -> {
        log += "PUT $key"
        objects[key] = Stored(body, request.headers["Content-Type"] ?: "application/octet-stream")
        MockResponse.Builder().code(200).addHeader("ETag", "\"fake\"").build()
      }
      request.method == "GET" -> {
        log += "GET $key"
        val o = objects[key] ?: return error(404, "NoSuchKey", "no such key")
        MockResponse.Builder().code(200).addHeader("Content-Type", o.contentType).body(Buffer().write(o.bytes)).build()
      }
      request.method == "HEAD" -> {
        log += "HEAD $key"
        val o = objects[key] ?: return MockResponse.Builder().code(404).build()
        MockResponse.Builder().code(200).addHeader("Content-Length", o.bytes.size.toString()).build()
      }
      request.method == "DELETE" -> {
        log += "DELETE $key"
        objects.remove(key)
        MockResponse.Builder().code(204).build()
      }
      else -> error(405, "MethodNotAllowed", request.method.orEmpty())
    }
  }

  private fun list(query: List<Pair<String, String>>): MockResponse {
    val prefix = query.firstOrNull { it.first == "prefix" }?.second.orEmpty()
    val after = query.firstOrNull { it.first == "continuation-token" }?.second
    log += "LIST $prefix"
    val matching = objects.keys.filter { it.startsWith(prefix) && (after == null || it > after) }
    val page = matching.take(pageSize)
    val truncated = matching.size > page.size
    val xml = buildString {
      append("<?xml version=\"1.0\"?><ListBucketResult><Name>$bucket</Name><Prefix>${escape(prefix)}</Prefix>")
      append("<IsTruncated>$truncated</IsTruncated>")
      if (truncated) append("<NextContinuationToken>${escape(page.last())}</NextContinuationToken>")
      for (k in page) append("<Contents><Key>${escape(k)}</Key><Size>${objects.getValue(k).bytes.size}</Size></Contents>")
      append("</ListBucketResult>")
    }
    return reply(200, xml)
  }

  /** `null` when the request is correctly signed; otherwise the 403 to send. */
  private fun verify(request: RecordedRequest, path: String, query: List<Pair<String, String>>, body: ByteArray): MockResponse? {
    val signer = Sigv4.Signer(accessKey, secret, region)
    val auth = request.headers["Authorization"]
    if (auth != null) {
      val fields = auth.removePrefix("${Sigv4.ALGORITHM} ").split(',').associate { it.substringBefore('=') to it.substringAfter('=') }
      val signedNames = fields["SignedHeaders"].orEmpty().split(';')
      val headers = signedNames.map { it to request.headers[it].orEmpty() }
      val payloadHash = request.headers["x-amz-content-sha256"].orEmpty()
      if (payloadHash != Sigv4.sha256Hex(body)) return error(400, "XAmzContentSHA256Mismatch", "body does not match its hash")
      val date = request.headers["x-amz-date"].orEmpty()
      val canonical = Sigv4.canonicalRequest(request.method.orEmpty(), path, query, headers, payloadHash)
      val credentialOk = fields["Credential"] == signer.credential(date.take(8))
      return if (credentialOk && fields["Signature"] == signer.signature(date, canonical.text)) null
      else error(403, "SignatureDoesNotMatch", "signature mismatch")
    }
    val given = query.firstOrNull { it.first == "X-Amz-Signature" }?.second ?: return error(403, "AccessDenied", "no credentials")
    val rest = query.filter { it.first != "X-Amz-Signature" }
    val date = rest.firstOrNull { it.first == "X-Amz-Date" }?.second.orEmpty()
    val expires = rest.firstOrNull { it.first == "X-Amz-Expires" }?.second?.toLongOrNull() ?: return error(403, "AccessDenied", "no expiry")
    val signedAt = Sigv4.parseAmzDate(date) ?: return error(403, "AccessDenied", "bad date")
    if (nowMs() > signedAt + expires * 1000) return error(403, "AccessDenied", "Request has expired")
    val canonical = Sigv4.canonicalRequest(request.method.orEmpty(), path, rest, listOf("host" to request.headers["Host"].orEmpty()), Sigv4.UNSIGNED_PAYLOAD)
    return if (given == signer.signature(date, canonical.text)) null else error(403, "SignatureDoesNotMatch", "signature mismatch")
  }

  private fun bodyOf(request: RecordedRequest): ByteArray = request.body?.toByteArray() ?: ByteArray(0)

  private fun escape(s: String) = s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")

  private fun decode(s: String): String {
    val out = java.io.ByteArrayOutputStream()
    var i = 0
    val b = s.toByteArray(Charsets.UTF_8)
    while (i < b.size) {
      if (b[i] == '%'.code.toByte()) {
        out.write(String(b, i + 1, 2, Charsets.US_ASCII).toInt(16))
        i += 3
      } else {
        out.write(b[i].toInt())
        i++
      }
    }
    return String(out.toByteArray(), Charsets.UTF_8)
  }
}
