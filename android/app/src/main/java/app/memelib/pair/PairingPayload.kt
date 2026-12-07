package app.memelib.pair

import app.memelib.cloud.CloudConfig
import app.memelib.cloud.CloudError
import app.memelib.model.ParseError
import app.memelib.model.Time
import app.memelib.model.WireJson
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import java.util.Base64

/** Secret handed over by the QR code. 16–128 characters of `A-Za-z0-9_-`; never printed. */
@JvmInline
value class PairToken private constructor(private val raw: String) {
  fun expose(): String = raw
  override fun toString() = "PairToken(***)"

  companion object {
    fun parse(s: String): PairToken {
      val ok = s.length in 16..128 && s.all { it in 'A'..'Z' || it in 'a'..'z' || it in '0'..'9' || it == '-' || it == '_' }
      if (!ok) throw ParseError("pair_token 要是 16 到 128 個英數字、- 或 _")
      return PairToken(s)
    }
  }
}

/** The error codes are the ones in `docs/vectors/pairing-*.json`, in the order the decoder checks them. */
enum class PairingFailure(val code: String) {
  NOT_A_PAIRING_CODE("not_a_pairing_code"),
  UNSUPPORTED_VERSION("unsupported_version"),
  BAD_ENCODING("bad_encoding"),
  BAD_PAYLOAD("bad_payload"),
  VERSION_MISMATCH("version_mismatch"),
  EXPIRED("expired"),
  NO_ROUTE("no_route"),
  BAD_CLOUD_CONFIG("bad_cloud_config"),
}

class PairingError(val failure: PairingFailure, detail: String = "") : Exception("${failure.code} $detail".trim()) {
  /** Sentence for the screen: what is wrong and what to do next. */
  fun userMessage(): String = when (failure) {
    PairingFailure.NOT_A_PAIRING_CODE -> "這不是梗圖庫的配對碼，請掃電腦「設定 › 手機同步」裡的 QR 碼"
    PairingFailure.UNSUPPORTED_VERSION -> "這個配對碼來自更新的版本，請先更新手機上的梗圖庫"
    PairingFailure.BAD_ENCODING, PairingFailure.BAD_PAYLOAD, PairingFailure.VERSION_MISMATCH ->
      "配對碼的內容壞了，請在電腦上按「換一組」再掃一次"
    PairingFailure.EXPIRED -> "配對碼過期了，請在電腦上按「換一組」，再掃新的"
    PairingFailure.NO_ROUTE -> "配對碼裡沒有電腦位址也沒有雲端設定，手機沒有地方可以連"
    PairingFailure.BAD_CLOUD_CONFIG -> "配對碼裡的雲端設定不能用，請到電腦上檢查雲端設定"
  }
}

/** What a scanned QR code carries once it has passed every check. */
class PairingPayload(
  val v: Int,
  val pcName: String,
  /** `IP:port` strings; empty when the desktop only offers the cloud. */
  val addrs: List<String>,
  val pairToken: PairToken,
  val expiresAt: Time,
  val cloud: CloudConfig?,
) {
  /** The same value always encodes to the same string: fixed field order, no whitespace, no escaped non-ASCII. */
  fun encode(): String {
    val wire = Wire(v, pcName, addrs, pairToken.expose(), expiresAt.ms, cloud)
    val json = WireJson.encodeToString(Wire.serializer(), wire).toByteArray(Charsets.UTF_8)
    return "$PREFIX$v:${Base64.getUrlEncoder().withoutPadding().encodeToString(json)}"
  }

  @Serializable
  private class Wire(
    val v: Int,
    @SerialName("pc_name") val pcName: String,
    val addrs: List<String>,
    @SerialName("pair_token") val pairToken: String,
    @SerialName("expires_at") val expiresAt: Long,
    val cloud: CloudConfig? = null,
  )

  companion object {
    const val VERSION = 1
    const val PREFIX = "memelib:"

    /** The version, expiry, content and cloud settings are all checked here; later code trusts the result. */
    fun decode(scanned: String, nowMs: Long): PairingPayload {
      val rest = scanned.trim().takeIf { it.startsWith(PREFIX) }?.removePrefix(PREFIX)
        ?: throw PairingError(PairingFailure.NOT_A_PAIRING_CODE)
      val colon = rest.indexOf(':')
      if (colon < 0) throw PairingError(PairingFailure.NOT_A_PAIRING_CODE)
      val versionText = rest.substring(0, colon)
      val version = versionText.takeIf { it.isNotEmpty() && it.all { c -> c in '0'..'9' } }?.toLongOrNull()
        ?.takeIf { it <= UInt.MAX_VALUE.toLong() } ?: throw PairingError(PairingFailure.NOT_A_PAIRING_CODE)
      if (version != VERSION.toLong()) throw PairingError(PairingFailure.UNSUPPORTED_VERSION, "第 $version 版")
      val body = rest.substring(colon + 1)
      val json = try {
        if ('=' in body) throw IllegalArgumentException("padding")
        Base64.getUrlDecoder().decode(body)
      } catch (_: IllegalArgumentException) {
        throw PairingError(PairingFailure.BAD_ENCODING)
      }
      val wire = try {
        WireJson.decodeFromString(Wire.serializer(), String(json, Charsets.UTF_8))
      } catch (e: Exception) {
        throw PairingError(PairingFailure.BAD_PAYLOAD, e.message.orEmpty())
      }
      if (wire.v != VERSION) throw PairingError(PairingFailure.VERSION_MISMATCH)
      val nameOk = wire.pcName.isNotEmpty() && wire.pcName.codePointCount(0, wire.pcName.length) <= 100 &&
        wire.pcName.none { it.isISOControl() }
      if (!nameOk) throw PairingError(PairingFailure.BAD_PAYLOAD, "pc_name 要是 1 到 100 個字、不含控制字元")
      val token = try {
        PairToken.parse(wire.pairToken)
      } catch (e: ParseError) {
        throw PairingError(PairingFailure.BAD_PAYLOAD, e.message.orEmpty())
      }
      wire.addrs.firstOrNull { !isSocketAddr(it) }?.let { throw PairingError(PairingFailure.BAD_PAYLOAD, "不是 IP:埠：$it") }
      if (wire.expiresAt <= nowMs) throw PairingError(PairingFailure.EXPIRED)
      if (wire.addrs.isEmpty() && wire.cloud == null) throw PairingError(PairingFailure.NO_ROUTE)
      try {
        wire.cloud?.validate()
      } catch (e: CloudError.Config) {
        throw PairingError(PairingFailure.BAD_CLOUD_CONFIG, e.message.orEmpty())
      }
      return PairingPayload(wire.v, wire.pcName, wire.addrs, token, Time(wire.expiresAt), wire.cloud)
    }

    /** `1.2.3.4:5` or `[::1]:5`. */
    fun isSocketAddr(s: String): Boolean {
      val colon = s.lastIndexOf(':')
      if (colon <= 0) return false
      val port = s.substring(colon + 1)
      if (port.isEmpty() || port.length > 5 || !port.all { it in '0'..'9' } || port.toInt() > 65535) return false
      val host = s.substring(0, colon)
      if (host.startsWith("[") && host.endsWith("]")) {
        val inner = host.substring(1, host.length - 1)
        return ':' in inner && inner.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' || it == ':' || it == '.' }
      }
      val parts = host.split('.')
      return parts.size == 4 && parts.all { p ->
        p.isNotEmpty() && p.length <= 3 && p.all { it in '0'..'9' } && p.toInt() <= 255 && (p.length == 1 || p[0] != '0')
      }
    }
  }
}
