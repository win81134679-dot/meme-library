package app.memelib.cloud

import app.memelib.model.DeviceId
import app.memelib.model.Sha256
import app.memelib.model.StringIdSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** Keeps a secret out of `toString`, so logs and crash reports cannot leak it. On the wire it is a plain string. */
@Serializable(with = SecretSerializer::class)
@JvmInline
value class Secret(private val raw: String) {
  fun expose(): String = raw
  override fun toString(): String = "Secret(***)"
}

object SecretSerializer : StringIdSerializer<Secret>("Secret", ::Secret, Secret::expose)

/** Where the bucket lives: `https://host/bucket/key` (path) or `https://bucket.host/key` (virtual_host). */
@Serializable
enum class Addressing {
  @SerialName("path") PATH,
  @SerialName("virtual_host") VIRTUAL_HOST,
}

/** `scheme://host[:port]` split apart; the default port is dropped so it matches the Host header the HTTP client sends. */
data class Endpoint(val https: Boolean, val host: String, val port: Int?) {
  val scheme: String get() = if (https) "https" else "http"

  fun hostHeader(subdomain: String? = null): String {
    val h = if (subdomain != null) "$subdomain.$host" else host
    return if (port != null) "$h:$port" else h
  }

  companion object {
    fun parse(s: String): Endpoint {
      fun bad(why: String): Nothing = throw CloudError.Config("endpoint「$s」$why")
      val (https, rest) = when {
        s.startsWith("https://") -> true to s.removePrefix("https://")
        s.startsWith("http://") -> false to s.removePrefix("http://")
        else -> bad("要以 https:// 或 http:// 開頭")
      }
      val body = rest.removeSuffix("/")
      if (body.isEmpty() || body.any { it in "/?#@ " }) bad("只能是主機名稱加選擇性的埠，不能有路徑、查詢或帳密")
      val colon = body.lastIndexOf(':')
      val host = if (colon >= 0) body.substring(0, colon) else body
      val port = if (colon >= 0) body.substring(colon + 1).toIntOrNull()?.takeIf { it in 0..65535 } ?: bad("的埠不是數字") else null
      if (host.isEmpty() || !host.all { it.isLetterOrDigit() && it.code < 128 || it == '-' || it == '.' }) bad("的主機名稱不合法")
      return Endpoint(https, host.lowercase(), port?.takeIf { it != if (https) 443 else 80 })
    }
  }
}

/** The fields the desktop settings page collects; QR pairing carries the same object to the phone. */
@Serializable
data class CloudConfig(
  val endpoint: String,
  val bucket: String,
  /** R2 uses `auto`. */
  val region: String,
  @SerialName("access_key") val accessKey: String,
  val secret: Secret,
  val addressing: Addressing = Addressing.PATH,
) {
  /** Checked once where the config enters (QR, settings); everything after it trusts the result. */
  fun validate(): Endpoint {
    val parsed = Endpoint.parse(endpoint)
    fun fieldOk(s: String) = s.isNotEmpty() && s.none { it.isWhitespace() || it.isISOControl() }
    if (!fieldOk(bucket) || '/' in bucket || !fieldOk(region) || !fieldOk(accessKey) || secret.expose().isEmpty()) {
      throw CloudError.Config("bucket、region、access_key、secret 都要填，且不能有空白或斜線")
    }
    return parsed
  }
}

/** A key in the bucket: 1–1024 bytes, no leading slash, no control characters. */
@JvmInline
value class ObjectKey private constructor(val value: String) : Comparable<ObjectKey> {
  override fun compareTo(other: ObjectKey) = value.compareTo(other.value)
  override fun toString() = value

  companion object {
    fun of(s: String): ObjectKey {
      val bad = s.isEmpty() || s.toByteArray(Charsets.UTF_8).size > 1024 || s.startsWith('/') || s.any { it.isISOControl() }
      if (bad) throw CloudError.BadKey(s)
      return ObjectKey(s)
    }
  }
}

class ObjectInfo(val key: ObjectKey, val size: Long)

sealed class CloudError(message: String, cause: Throwable? = null) : Exception(message, cause) {
  class Config(why: String) : CloudError("雲端設定不能用：$why")
  class BadKey(val key: String) : CloudError("不是合法的雲端儲存桶 key：$key")
  class PresignTtl(val secs: Long) : CloudError("預簽網址的有效秒數要在 1 到 604800 之間：$secs")
  class Http(val status: Int, val code: String, val detail: String) : CloudError("雲端儲存桶回 $status $code：$detail")
  class Transport(why: String, cause: Throwable? = null) : CloudError("連不上雲端儲存桶：$why", cause)
  class BadResponse(why: String) : CloudError("雲端儲存桶的回應看不懂：$why")
  class Corrupt(why: String) : CloudError("雲端上的內容壞了：$why")
  class HashMismatch(val origin: String, val expected: Sha256, val actual: String) :
    CloudError("$origin 的內容雜湊是 $actual，不是檔名說的 $expected")
  class MissingLocalBlob(val sha: Sha256) : CloudError("本機庫缺原圖 $sha，不能推上去")
  class NotInCloud(val sha: Sha256) : CloudError("雲端上沒有原圖 $sha")
  class SegmentGap(val device: DeviceId, val have: Long, val nextFrom: Long) :
    CloudError("雲端儲存桶裡 $device 的資料少了一段：已經到 $have，下一段卻從 $nextFrom 開始")

  /** What to tell the user: the clock and the credentials are the two mistakes they can fix themselves. */
  fun userMessage(): String = when {
    this is Http && (code == "RequestTimeTooSkewed") -> "手機和電腦的時鐘差超過 15 分鐘，請先校正時間"
    this is Http && (status == 403) -> "雲端金鑰不對或沒有權限，請在電腦上重新產生配對碼"
    this is Http && code == "NoSuchBucket" -> "找不到雲端儲存桶，請確認電腦上的雲端設定"
    this is Transport -> "連不上雲端，檢查網路後再試"
    else -> message ?: "雲端同步失敗"
  }
}
