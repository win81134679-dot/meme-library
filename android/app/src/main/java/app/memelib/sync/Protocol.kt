package app.memelib.sync

import app.memelib.model.Change
import app.memelib.model.DeviceId
import app.memelib.model.ParseError
import app.memelib.model.Seq
import app.memelib.model.Sha256
import app.memelib.model.StringIdSerializer
import app.memelib.pair.PairToken
import kotlinx.serialization.EncodeDefault
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** Wire types of the direct (LAN/VPN) protocol; the spec is docs/協定.md and the examples are docs/vectors/wire.json. */
object Protocol {
  const val PORT = 45790
  const val PAGE_MAX = 500
  const val MAX_COUNTER = (1L shl 53) - 1
  const val THUMB_MAX_BYTES = 2L * 1024 * 1024
  const val BLOB_MAX_BYTES = 64L * 1024 * 1024
}

/** The desktop's journal position (`changes.pos`). Not interchangeable with a device's own [Seq]. */
@Serializable
@JvmInline
value class LogPos(val value: Long) : Comparable<LogPos> {
  override fun compareTo(other: LogPos) = value.compareTo(other.value)
}

/** What `POST /pair` hands back: 64 lowercase hex characters. A secret, so it never prints. */
@Serializable(with = DeviceTokenSerializer::class)
@JvmInline
value class DeviceToken private constructor(private val raw: String) {
  fun expose(): String = raw
  override fun toString() = "DeviceToken(***)"

  companion object {
    fun parse(s: String): DeviceToken =
      if (s.length == 64 && s.all { it in '0'..'9' || it in 'a'..'f' }) DeviceToken(s)
      else throw ParseError("權杖要是 64 個小寫十六進位字元")
  }
}

object DeviceTokenSerializer : StringIdSerializer<DeviceToken>("DeviceToken", DeviceToken::parse, DeviceToken::expose)

/** The six digits shown on the computer. */
@JvmInline
value class Pin private constructor(val digits: String) {
  override fun toString() = "Pin(***)"

  companion object {
    const val LENGTH = 6

    fun parse(s: String): Pin =
      if (s.length == LENGTH && s.all { it in '0'..'9' }) Pin(s) else throw ParseError("配對碼要是 6 個數字")
  }
}

/** Either way of pairing ends in the same kind of [DeviceToken]. */
sealed interface PairSecret {
  data class Code(val pin: Pin) : PairSecret
  data class Qr(val token: PairToken) : PairSecret
}

@Serializable
data class Status(
  val app: String,
  val protocol: Int,
  val version: String,
  val device: DeviceId,
  val paired: Boolean,
  val head: LogPos? = null,
  @SerialName("have_from_you") val haveFromYou: Seq? = null,
  /** The computer's display name; older computers do not send it. */
  val name: String? = null,
)

/** Exactly one of [pin] and [pairToken] is present on the wire; build it with [PairRequest.of]. */
@OptIn(ExperimentalSerializationApi::class)
@Serializable
class PairRequest private constructor(
  @EncodeDefault(EncodeDefault.Mode.NEVER) val pin: String? = null,
  @EncodeDefault(EncodeDefault.Mode.NEVER) @SerialName("pair_token") val pairToken: String? = null,
  val device: DeviceId,
  val name: String,
) {
  companion object {
    fun of(secret: PairSecret, device: DeviceId, name: String) = when (secret) {
      is PairSecret.Code -> PairRequest(pin = secret.pin.digits, device = device, name = name)
      is PairSecret.Qr -> PairRequest(pairToken = secret.token.expose(), device = device, name = name)
    }
  }
}

@Serializable
data class PairResponse(val token: DeviceToken, val device: DeviceId, val name: String? = null)

@Serializable
data class Page(val changes: List<Change>, val next: LogPos, val head: LogPos, val more: Boolean)

@Serializable
data class PushRequest(val changes: List<Change>)

@Serializable
enum class ApplyResult {
  @SerialName("new") NEW,
  @SerialName("duplicate") DUPLICATE,
}

@Serializable
data class PushResponse(val results: List<ApplyResult>)

@Serializable
data class MissingBlobs(val missing: List<Sha256>)

@Serializable
data class ErrorBody(val error: String, val message: String)

/** Why the computer refused `POST /pair`. Codes from docs/協定.md §4; one the app does not know becomes [OTHER]. */
enum class PairRefusal(val code: String) {
  NO_PIN("no_pin"),
  PIN_EXPIRED("pin_expired"),
  WRONG_PIN("wrong_pin"),
  PIN_BURNED("pin_burned"),
  PAIR_TOKEN_INVALID("pair_token_invalid"),
  PAIR_TOKEN_EXPIRED("pair_token_expired"),
  SELF_DEVICE("self_device"),
  OTHER("");

  companion object {
    fun of(code: String) = entries.firstOrNull { it.code == code && it != OTHER } ?: OTHER
  }
}
