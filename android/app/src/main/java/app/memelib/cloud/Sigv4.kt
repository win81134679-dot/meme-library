package app.memelib.cloud

import java.security.MessageDigest
import java.time.Instant
import java.time.LocalDateTime
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

/**
 * AWS Signature Version 4, only the parts S3 needs: header signing and presigned URLs. Same rules as the desktop's
 * `sigv4.rs`; both are checked against the examples in the S3 developer guide. Nothing here touches the network or the
 * clock: the caller passes the time in.
 */
object Sigv4 {
  const val ALGORITHM = "AWS4-HMAC-SHA256"
  const val UNSIGNED_PAYLOAD = "UNSIGNED-PAYLOAD"

  /** X-Amz-Expires is limited to 1..604800 seconds (7 days). */
  const val MAX_PRESIGN_SECS = 604_800L

  private val DATE_FORMAT = DateTimeFormatter.ofPattern("yyyyMMdd'T'HHmmss'Z'").withZone(ZoneOffset.UTC)

  fun sha256Hex(data: ByteArray): String = MessageDigest.getInstance("SHA-256").digest(data).hex()

  private fun ByteArray.hex(): String = joinToString("") { "%02x".format(it) }

  private fun hmac(key: ByteArray, msg: ByteArray): ByteArray =
    Mac.getInstance("HmacSHA256").apply { init(SecretKeySpec(key, "HmacSHA256")) }.doFinal(msg)

  /** The guide's UriEncode: everything except `A-Za-z0-9-._~` becomes `%XX` (upper case); `/` only when [encodeSlash]. */
  fun uriEncode(input: String, encodeSlash: Boolean): String {
    val out = StringBuilder(input.length)
    for (b in input.toByteArray(Charsets.UTF_8)) {
      val c = b.toInt() and 0xFF
      val plain = c in 'A'.code..'Z'.code || c in 'a'.code..'z'.code || c in '0'.code..'9'.code ||
        c == '-'.code || c == '.'.code || c == '_'.code || c == '~'.code
      when {
        plain -> out.append(c.toChar())
        c == '/'.code && !encodeSlash -> out.append('/')
        else -> out.append('%').append("%02X".format(c))
      }
    }
    return out.toString()
  }

  /** Names and values are encoded separately, then sorted; the URL and the signature use this same string. */
  fun canonicalQuery(query: List<Pair<String, String>>): String =
    query.map { uriEncode(it.first, true) to uriEncode(it.second, true) }
      .sortedWith(compareBy({ it.first }, { it.second }))
      .joinToString("&") { "${it.first}=${it.second}" }

  class CanonicalRequest(val text: String, val signedHeaders: String)

  /** [path] and [query] are the raw, unencoded values; S3 encodes the path once and never normalizes it. */
  fun canonicalRequest(
    method: String,
    path: String,
    query: List<Pair<String, String>>,
    headers: List<Pair<String, String>>,
    payloadHash: String,
  ): CanonicalRequest {
    val uri = if (path.isEmpty()) "/" else uriEncode(path, false)
    val h = headers
      .map { (k, v) -> k.lowercase() to v.split(' ', '\t', '\n', '\r').filter { it.isNotEmpty() }.joinToString(" ") }
      .sortedBy { it.first }
    val canonicalHeaders = h.joinToString("") { "${it.first}:${it.second}\n" }
    val signed = h.joinToString(";") { it.first }
    return CanonicalRequest("$method\n$uri\n${canonicalQuery(query)}\n$canonicalHeaders\n$signed\n$payloadHash", signed)
  }

  /** `20130524T000000Z`. */
  fun amzDate(ms: Long): String = DATE_FORMAT.format(Instant.ofEpochMilli(ms))

  fun parseAmzDate(s: String): Long? =
    if (s.length != 16) null
    else try {
      LocalDateTime.parse(s, DATE_FORMAT).toInstant(ZoneOffset.UTC).toEpochMilli()
    } catch (_: Exception) {
      null
    }

  /** Query string of a presigned GET, signature last: `host` is the only signed header and the payload is unsigned. */
  fun presignQuery(
    signer: Signer,
    method: String,
    host: String,
    path: String,
    extraQuery: List<Pair<String, String>>,
    atMs: Long,
    expiresSecs: Long,
  ): String? {
    if (expiresSecs !in 1..MAX_PRESIGN_SECS) return null
    val date = amzDate(atMs)
    val query = listOf(
      "X-Amz-Algorithm" to ALGORITHM,
      "X-Amz-Credential" to signer.credential(date.substring(0, 8)),
      "X-Amz-Date" to date,
      "X-Amz-Expires" to expiresSecs.toString(),
      "X-Amz-SignedHeaders" to "host",
    ) + extraQuery
    val canonical = canonicalRequest(method, path, query, listOf("host" to host), UNSIGNED_PAYLOAD)
    return "${canonicalQuery(query)}&X-Amz-Signature=${signer.signature(date, canonical.text)}"
  }

  /** Identity and scope of a signature. */
  class Signer(val accessKey: String, private val secret: String, val region: String, val service: String = "s3") {
    private fun scope(date8: String) = "$date8/$region/$service/aws4_request"

    fun credential(date8: String) = "$accessKey/${scope(date8)}"

    private fun signingKey(date8: String): ByteArray {
      val kDate = hmac("AWS4$secret".toByteArray(), date8.toByteArray())
      val kRegion = hmac(kDate, region.toByteArray())
      val kService = hmac(kRegion, service.toByteArray())
      return hmac(kService, "aws4_request".toByteArray())
    }

    fun stringToSign(amzDate: String, canonicalRequest: String): String =
      "$ALGORITHM\n$amzDate\n${scope(amzDate.substring(0, 8))}\n${sha256Hex(canonicalRequest.toByteArray())}"

    fun signature(amzDate: String, canonicalRequest: String): String =
      hmac(signingKey(amzDate.substring(0, 8)), stringToSign(amzDate, canonicalRequest).toByteArray()).hex()

    fun authorization(amzDate: String, signedHeaders: String, canonicalRequest: String): String =
      "$ALGORITHM Credential=${credential(amzDate.substring(0, 8))},SignedHeaders=$signedHeaders," +
        "Signature=${signature(amzDate, canonicalRequest)}"
  }
}
