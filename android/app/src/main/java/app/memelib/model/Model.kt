package app.memelib.model

import kotlinx.serialization.EncodeDefault
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonDecoder
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonEncoder
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

/** The wire format shared with the desktop (docs/資料形狀.md): `type` tags, snake_case names, unknown fields ignored. */
val WireJson: Json = Json {
  classDiscriminator = "type"
  ignoreUnknownKeys = true
  encodeDefaults = true
}

@Serializable
enum class MediaKind(val ext: String, val mime: String) {
  @SerialName("png") PNG("png", "image/png"),
  @SerialName("jpeg") JPEG("jpg", "image/jpeg"),
  @SerialName("webp") WEBP("webp", "image/webp"),
  @SerialName("gif") GIF("gif", "image/gif"),
  @SerialName("mp4") MP4("mp4", "video/mp4"),
}

@Serializable
sealed interface Source {
  @Serializable @SerialName("clipboard") data object Clipboard : Source
  @Serializable @SerialName("drop") data class Drop(@SerialName("original_name") val originalName: String) : Source
  @Serializable @SerialName("share_sheet") data class ShareSheet(@SerialName("from_app") val fromApp: String) : Source
  @Serializable @SerialName("file") data class File(val path: String) : Source
  @Serializable @SerialName("url") data class Url(val url: String) : Source
  /** Saved from the editor; always comes with `derived_from`. */
  @Serializable @SerialName("editor") data object Editor : Source
}

/** Pixel rectangle in the original image (the OCR engine reports fractions of a pixel). */
@Serializable
data class OcrRect(val x: Float, val y: Float, val w: Float, val h: Float)

@Serializable
data class OcrLine(val text: String, val rect: OcrRect)

/** Not run yet / ran and found nothing / found text: three states, so pending work can be told from an empty result. */
@Serializable(with = OcrTextSerializer::class)
sealed interface OcrText {
  data object NotRun : OcrText
  data object Empty : OcrText
  data class Text(val lines: List<OcrLine>) : OcrText

  /** One line per row, for searching. */
  fun plain(): String = (this as? Text)?.lines?.joinToString("\n") { it.text } ?: ""

  companion object {
    fun fromLines(lines: List<OcrLine>): OcrText = if (lines.isEmpty()) Empty else Text(lines)
  }
}

object OcrTextSerializer : KSerializer<OcrText> {
  override val descriptor: SerialDescriptor = JsonElement.serializer().descriptor

  override fun serialize(encoder: Encoder, value: OcrText) {
    val json = (encoder as JsonEncoder).json
    val element = when (value) {
      OcrText.NotRun -> buildJsonObject { put("state", "not_run") }
      OcrText.Empty -> buildJsonObject { put("state", "empty") }
      is OcrText.Text -> buildJsonObject {
        put("state", "text")
        put("lines", json.encodeToJsonElement(kotlinx.serialization.builtins.ListSerializer(OcrLine.serializer()), value.lines))
      }
    }
    encoder.encodeJsonElement(element)
  }

  override fun deserialize(decoder: Decoder): OcrText {
    val json = (decoder as JsonDecoder).json
    val obj = decoder.decodeJsonElement().jsonObject
    return when (val state = obj.getValue("state").jsonPrimitive.content) {
      "not_run" -> OcrText.NotRun
      "empty" -> OcrText.Empty
      "text" -> OcrText.fromLines(
        json.decodeFromJsonElement(
          kotlinx.serialization.builtins.ListSerializer(OcrLine.serializer()),
          obj.getValue("lines") as JsonArray,
        ),
      )
      else -> throw ParseError("OcrText 不認得的 state：$state")
    }
  }
}

/**
 * The editor's document as it came over the wire, kept verbatim: sync must not drop a change because this phone's editor
 * reads an older or newer document shape. The editor parses it with `EditDoc.parse` when the picture is reopened.
 */
@Serializable
@JvmInline
value class EditDocJson(val json: JsonElement)

@Serializable
data class Derived(val from: MemeId, @SerialName("edit_doc") val editDoc: EditDocJson)

/** Facts fixed when a picture is first added; this is what AddMeme carries. */
typealias MemeFacts = Op.AddMeme

@Serializable
sealed interface Op {
  val memeId: MemeId

  @Serializable @SerialName("add_meme")
  data class AddMeme(
    val id: MemeId,
    val sha256: Sha256,
    val phash: PHash,
    val kind: MediaKind,
    val width: Int,
    val height: Int,
    val bytes: Long,
    @SerialName("added_at") val addedAt: Time,
    val source: Source,
    @SerialName("derived_from") val derivedFrom: Derived?,
  ) : Op {
    override val memeId get() = id
  }

  @Serializable @SerialName("set_note") data class SetNote(val id: MemeId, val note: String) : Op {
    override val memeId get() = id
  }

  @Serializable @SerialName("tag_add") data class TagAdd(val id: MemeId, val tag: TagId) : Op {
    override val memeId get() = id
  }

  @Serializable @SerialName("tag_remove") data class TagRemove(val id: MemeId, val tag: TagId) : Op {
    override val memeId get() = id
  }

  @Serializable @SerialName("set_favorite") data class SetFavorite(val id: MemeId, val on: Boolean) : Op {
    override val memeId get() = id
  }

  @Serializable @SerialName("used") data class Used(val id: MemeId, val at: Time) : Op {
    override val memeId get() = id
  }

  /** Soft delete into the recycle bin. Later edits are still stored; only Restore brings the picture back. */
  @Serializable @SerialName("delete") data class Delete(val id: MemeId) : Op {
    override val memeId get() = id
  }

  @Serializable @SerialName("restore") data class Restore(val id: MemeId) : Op {
    override val memeId get() = id
  }
}

/** Identity of a change is (device, seq): one already seen is never applied twice. */
@Serializable
data class Change(val seq: Seq, val device: DeviceId, val lamport: Lamport, val at: Time, val op: Op) {
  val stamp: Stamp get() = Stamp(lamport, device)
}

/** Order for conflicts: lamport first, then the device id string. Field order is the comparison order. */
@Serializable
data class Stamp(val lamport: Lamport, val device: DeviceId) : Comparable<Stamp> {
  override fun compareTo(other: Stamp): Int {
    val byLamport = lamport.compareTo(other.lamport)
    return if (byLamport != 0) byLamport else device.compareTo(other.device)
  }
}

/** Last-writer-wins register; before anything is written, [stamp] is null and any write beats the default. */
@Serializable
data class Lww<T>(val stamp: Stamp?, val value: T) {
  fun set(newStamp: Stamp, newValue: T): Lww<T> =
    if (stamp == null || newStamp > stamp) Lww(newStamp, newValue) else this
}

@Serializable
data class StampedFacts(val stamp: Stamp, val facts: MemeFacts)

/**
 * Everything derived from the changes that point at one picture. [facts] stays null while only later ops have arrived;
 * the picture becomes visible once its AddMeme shows up.
 */
@OptIn(ExperimentalSerializationApi::class)
@Serializable
data class MemeState(
  @EncodeDefault val facts: StampedFacts? = null,
  @EncodeDefault val note: Lww<String> = Lww(null, ""),
  @EncodeDefault val favorite: Lww<Boolean> = Lww(null, false),
  @EncodeDefault val deletedAt: Lww<Time?> = Lww(null, null),
  /** One register per tag; `false` is a tag that was removed, kept so a late older TagAdd cannot bring it back. */
  @EncodeDefault val tags: Map<TagId, Lww<Boolean>> = emptyMap(),
  @EncodeDefault val useCount: Int = 0,
  @EncodeDefault val lastUsedAt: Time? = null,
) {
  /** Replay protection for Used (the only op that accumulates) is the caller's job: it dedups on (device, seq). */
  fun apply(change: Change): MemeState {
    val stamp = change.stamp
    return when (val op = change.op) {
      is Op.AddMeme ->
        // The same id arriving twice keeps the smaller stamp, so two devices choose the same copy.
        if (facts == null || stamp < facts.stamp) copy(facts = StampedFacts(stamp, op)) else this
      is Op.SetNote -> copy(note = note.set(stamp, op.note))
      is Op.TagAdd -> copy(tags = tags + (op.tag to (tags[op.tag] ?: Lww(null, false)).set(stamp, true)))
      is Op.TagRemove -> copy(tags = tags + (op.tag to (tags[op.tag] ?: Lww(null, false)).set(stamp, false)))
      is Op.SetFavorite -> copy(favorite = favorite.set(stamp, op.on))
      is Op.Used -> copy(
        useCount = useCount + 1,
        lastUsedAt = listOfNotNull(lastUsedAt, op.at).maxByOrNull { it.ms },
      )
      is Op.Delete -> copy(deletedAt = deletedAt.set(stamp, change.at))
      is Op.Restore -> copy(deletedAt = deletedAt.set(stamp, null))
    }
  }

  /** What the screens show; null until the AddMeme has arrived. */
  fun view(ocr: OcrText): Meme? {
    val f = facts?.facts ?: return null
    return Meme(
      facts = f,
      note = note.value,
      tags = tags.filterValues { it.value }.keys.sorted(),
      favorite = favorite.value,
      useCount = useCount,
      lastUsedAt = lastUsedAt,
      deletedAt = deletedAt.value,
      ocr = ocr,
    )
  }
}

data class Meme(
  val facts: MemeFacts,
  val note: String,
  val tags: List<TagId>,
  val favorite: Boolean,
  val useCount: Int,
  val lastUsedAt: Time?,
  val deletedAt: Time?,
  val ocr: OcrText,
) {
  val id: MemeId get() = facts.id
  val sha256: Sha256 get() = facts.sha256
  val trashed: Boolean get() = deletedAt != null
}

enum class Applied { New, Duplicate }

/** In-memory reference model: what the persistent store must agree with, and what tests replay changes into. */
class Library {
  private val memes = LinkedHashMap<MemeId, MemeState>()
  private val seen = HashSet<Pair<DeviceId, Seq>>()
  private val ocr = HashMap<MemeId, OcrText>()
  var clock = Lamport(0)
    private set

  fun apply(change: Change): Applied {
    if (!seen.add(change.device to change.seq)) return Applied.Duplicate
    if (change.lamport > clock) clock = change.lamport
    memes[change.op.memeId] = (memes[change.op.memeId] ?: MemeState()).apply(change)
    return Applied.New
  }

  fun meme(id: MemeId): Meme? = memes[id]?.view(ocr[id] ?: OcrText.NotRun)

  fun setOcr(id: MemeId, text: OcrText) {
    ocr[id] = text
  }

  fun visible(): List<Meme> = all().filter { !it.trashed }
  fun trash(): List<Meme> = all().filter { it.trashed }
  fun all(): List<Meme> = memes.keys.mapNotNull { meme(it) }

  /** Ids that later ops point at but whose AddMeme has not arrived. */
  fun pending(): List<MemeId> = memes.filterValues { it.facts == null }.keys.sorted()
}
