package app.memelib.model

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import java.security.SecureRandom

/** Raised at the boundary (JSON, share intents, user input) when a value is not a valid id or name. */
class ParseError(message: String) : IllegalArgumentException(message)

/** Wire form of an id type: one JSON string, validated by [parse] on the way in. */
abstract class StringIdSerializer<T>(name: String, private val parse: (String) -> T, private val render: (T) -> String) :
  KSerializer<T> {
  override val descriptor: SerialDescriptor = PrimitiveSerialDescriptor(name, PrimitiveKind.STRING)
  override fun deserialize(decoder: Decoder): T = parse(decoder.decodeString())
  override fun serialize(encoder: Encoder, value: T) = encoder.encodeString(render(value))
}

private const val CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"

/** 26-character ULID: 48-bit millisecond timestamp, 80 random bits. */
object Ulid {
  private val random = SecureRandom()

  fun generate(nowMs: Long = System.currentTimeMillis()): String {
    val bytes = ByteArray(10).also { random.nextBytes(it) }
    return encode(nowMs, bytes)
  }

  fun encode(timestampMs: Long, randomBytes: ByteArray): String {
    require(randomBytes.size == 10)
    val out = CharArray(26)
    var t = timestampMs
    for (i in 9 downTo 0) {
      out[i] = CROCKFORD[(t and 31).toInt()]
      t = t ushr 5
    }
    var acc = 0
    var bits = 0
    var idx = 10
    for (b in randomBytes) {
      acc = (acc shl 8) or (b.toInt() and 0xFF)
      bits += 8
      while (bits >= 5) {
        out[idx++] = CROCKFORD[(acc shr (bits - 5)) and 31]
        bits -= 5
      }
      acc = acc and ((1 shl bits) - 1)
    }
    return String(out)
  }

  fun isValid(s: String): Boolean =
    s.length == 26 && s.all { it.uppercaseChar() in CROCKFORD } && s[0] in '0'..'7'
}

@Serializable(with = MemeIdSerializer::class)
@JvmInline
value class MemeId private constructor(val value: String) : Comparable<MemeId> {
  override fun compareTo(other: MemeId) = value.compareTo(other.value)
  override fun toString() = value

  companion object {
    fun generate() = MemeId(Ulid.generate())
    fun parse(s: String): MemeId =
      if (Ulid.isValid(s)) MemeId(s.uppercase()) else throw ParseError("MemeId 不是 26 字的 ULID：$s")
  }
}

object MemeIdSerializer : StringIdSerializer<MemeId>("MemeId", MemeId::parse, MemeId::value)

/** Hash of the original file's bytes; also the blob's file name. 64 lowercase hex characters. */
@Serializable(with = Sha256Serializer::class)
@JvmInline
value class Sha256 private constructor(val hex: String) {
  override fun toString() = hex
  val shard: String get() = hex.substring(0, 2)

  companion object {
    fun of(bytes: ByteArray): Sha256 =
      Sha256(java.security.MessageDigest.getInstance("SHA-256").digest(bytes).toHex())

    fun parse(s: String): Sha256 =
      if (s.length == 64 && s.all { it in '0'..'9' || it in 'a'..'f' }) Sha256(s)
      else throw ParseError("Sha256 要 64 個小寫十六進位字元：$s")
  }
}

object Sha256Serializer : StringIdSerializer<Sha256>("Sha256", Sha256::parse, Sha256::hex)

/** 64-bit perceptual hash. Carried as 16 hex characters because integers above 2^53 do not survive JavaScript. */
@Serializable(with = PHashSerializer::class)
@JvmInline
value class PHash(val bits: Long) {
  override fun toString() = "%016x".format(bits)
  fun distance(other: PHash): Int = java.lang.Long.bitCount(bits xor other.bits)

  companion object {
    fun parse(s: String): PHash =
      if (s.length == 16 && s.all { it in '0'..'9' || it in 'a'..'f' }) PHash(java.lang.Long.parseUnsignedLong(s, 16))
      else throw ParseError("PHash 要 16 個小寫十六進位字元：$s")
  }
}

object PHashSerializer : StringIdSerializer<PHash>("PHash", PHash::parse, PHash::toString)

/** A tag is its name: no leading `#`, trimmed, inner whitespace collapsed to single spaces, case kept. */
@Serializable(with = TagIdSerializer::class)
@JvmInline
value class TagId private constructor(val name: String) : Comparable<TagId> {
  override fun compareTo(other: TagId) = name.compareTo(other.name)
  override fun toString() = name

  companion object {
    fun parse(s: String): TagId {
      val name = s.trim().trimStart('#').split(' ', '\t', '\n', '\u3000').filter { it.isNotEmpty() }.joinToString(" ")
      if (name.isEmpty()) throw ParseError("標籤不能是空的")
      return TagId(name)
    }

    fun parseOrNull(s: String): TagId? = try { parse(s) } catch (_: ParseError) { null }
  }
}

object TagIdSerializer : StringIdSerializer<TagId>("TagId", TagId::parse, TagId::name)

/** Ties between equal lamports are broken by comparing this string (ASCII, so UTF-16 order equals byte order). */
@Serializable(with = DeviceIdSerializer::class)
@JvmInline
value class DeviceId private constructor(val value: String) : Comparable<DeviceId> {
  override fun compareTo(other: DeviceId) = value.compareTo(other.value)
  override fun toString() = value

  companion object {
    fun generate() = DeviceId(Ulid.generate())
    fun parse(s: String): DeviceId =
      if (s.length in 1..64 && s.all { it.isAsciiAlnum() || it == '-' }) DeviceId(s)
      else throw ParseError("DeviceId 要 1–64 個英數字或 -：$s")
  }
}

object DeviceIdSerializer : StringIdSerializer<DeviceId>("DeviceId", DeviceId::parse, DeviceId::value)

@Serializable @JvmInline value class Lamport(val value: Long) : Comparable<Lamport> {
  override fun compareTo(other: Lamport) = value.compareTo(other.value)
}

@Serializable @JvmInline value class Seq(val value: Long)

/** UTC milliseconds since 1970-01-01. */
@Serializable @JvmInline value class Time(val ms: Long)

private fun Char.isAsciiAlnum() = this in '0'..'9' || this in 'a'..'z' || this in 'A'..'Z'

fun ByteArray.toHex(): String = joinToString("") { "%02x".format(it) }
