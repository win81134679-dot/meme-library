package app.memelib.editor

import app.memelib.model.MemeId
import app.memelib.model.WireJson
import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.JsonDecoder
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonEncoder
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/**
 * The editor's document, the same JSON as the desktop's `edit.rs` (docs/資料形狀.md〈編輯文件〉): one base picture plus a list of
 * operations. Coordinates are fractions of the canvas at the moment an op applies, so the phone can draw at any resolution.
 */
class EditError(message: String) : IllegalArgumentException(message)

private fun check(field: String, v: Float, lo: Float, hi: Float) {
  if (!v.isFinite()) throw EditError("$field 不是有限的數：$v")
  if (v < lo || v > hi) throw EditError("$field 超出範圍：$v")
}

@Serializable
data class Pt(val x: Float, val y: Float)

@Serializable
data class NRect(val x: Float, val y: Float, val w: Float, val h: Float) {
  fun validate(field: String) {
    listOf(x, y, w, h).forEach { if (!it.isFinite()) throw EditError("$field 不是有限的數") }
    val ok = x >= 0f && y >= 0f && w > 0f && h > 0f && x + w <= 1f + EPS && y + h <= 1f + EPS
    if (!ok) throw EditError("$field 超出範圍：$x,$y,$w,$h")
  }

  companion object {
    private const val EPS = 1e-4f
    val FULL = NRect(0f, 0f, 1f, 1f)
  }
}

/** Colour with alpha; on the wire `#rrggbbaa` (`#rrggbb` is accepted when reading). */
@Serializable(with = RgbaSerializer::class)
@JvmInline
value class Rgba(val argb: Int) {
  val r get() = (argb ushr 16) and 0xFF
  val g get() = (argb ushr 8) and 0xFF
  val b get() = argb and 0xFF
  val a get() = argb ushr 24

  /** 0–1, Rec.601, picks the black or white of an outline or a box's text. */
  fun luma(): Float = (0.299f * r + 0.587f * g + 0.114f * b) / 255f
  fun contrast(): Rgba = if (luma() >= 0.6f) BLACK else WHITE
  override fun toString() = "#%02x%02x%02x%02x".format(r, g, b, a)

  companion object {
    val WHITE = Rgba(0xFFFFFFFF.toInt())
    val BLACK = Rgba(0xFF000000.toInt())

    fun parse(s: String): Rgba {
      val hex = s.removePrefix("#")
      if (hex.length == s.length || (hex.length != 6 && hex.length != 8) || hex.any { it !in "0123456789abcdefABCDEF" }) {
        throw EditError("顏色要是 #rrggbb 或 #rrggbbaa：$s")
      }
      val v = hex.toLong(16)
      return if (hex.length == 6) Rgba((0xFF000000 or v).toInt()) else Rgba(((v and 0xFF) shl 24 or (v ushr 8)).toInt())
    }
  }
}

object RgbaSerializer : KSerializer<Rgba> {
  override val descriptor: SerialDescriptor = PrimitiveSerialDescriptor("Rgba", PrimitiveKind.STRING)
  override fun serialize(encoder: Encoder, value: Rgba) = encoder.encodeString(value.toString())
  override fun deserialize(decoder: Decoder): Rgba = Rgba.parse(decoder.decodeString())
}

/** The six collage layouts. Cells go top to bottom, left to right; the big one is cell 0. */
@Serializable
enum class Layout(val label: String, val slots: List<FloatArray>) {
  @SerialName("stack2") STACK2("上下 2", listOf(f(0f, 0f, 1f, H), f(0f, H, 1f, 1f))),
  @SerialName("side2") SIDE2("左右 2", listOf(f(0f, 0f, H, 1f), f(H, 0f, 1f, 1f))),
  @SerialName("stack3") STACK3("上下 3", listOf(f(0f, 0f, 1f, T1), f(0f, T1, 1f, T2), f(0f, T2, 1f, 1f))),
  @SerialName("grid4") GRID4("2×2", listOf(f(0f, 0f, H, H), f(H, 0f, 1f, H), f(0f, H, H, 1f), f(H, H, 1f, 1f))),
  @SerialName("big_left") BIG_LEFT("左大右二", listOf(f(0f, 0f, H, 1f), f(H, 0f, 1f, H), f(H, H, 1f, 1f))),
  @SerialName("big_top") BIG_TOP("上大下二", listOf(f(0f, 0f, 1f, H), f(0f, H, H, 1f), f(H, H, 1f, 1f))),
}

private const val H = 0.5f
private const val T1 = 1f / 3f
private const val T2 = 2f / 3f
private fun f(vararg v: Float) = v

/** How a picture sits in its cell: [CONTAIN] shows all of it (the collage's background around it), [COVER] fills the cell and cuts the rest. */
@Serializable
enum class Fit {
  @SerialName("cover") COVER,
  @SerialName("contain") CONTAIN,
}

/**
 * One collage cell: the picture is scaled to fit ([Fit.CONTAIN]) or fill ([Fit.COVER]) the cell, times [zoom]; [pan] -1..1 splits
 * the difference between cell and picture: -1 at the left/top edge, 0 centred, 1 at the right/bottom edge.
 *
 * [fit] defaults to [Fit.COVER] only because documents written before the field existed were all drawn that way; a picture put in a
 * cell here is [placed] whole (a meme's caption is its content).
 */
@Serializable
data class Cell(val meme: MemeId, val fit: Fit = Fit.COVER, val zoom: Float = 1f, val pan: Pt = Pt(0f, 0f)) {
  fun validate() {
    check("cell.zoom", zoom, 1f, 8f)
    check("cell.pan.x", pan.x, -1f, 1f)
    check("cell.pan.y", pan.y, -1f, 1f)
  }

  /** Cell pixels per picture pixel, the desktop's `Cell::scale`. */
  fun scale(cw: Float, ch: Float, iw: Float, ih: Float): Float {
    val sx = cw / max(iw, 1f)
    val sy = ch / max(ih, 1f)
    return (if (fit == Fit.COVER) max(sx, sy) else min(sx, sy)) * zoom
  }

  /** Top-left of a [w]×[h] scaled picture inside the cell (negative when it sticks out and gets cut). */
  fun offset(cw: Float, ch: Float, w: Float, h: Float) = Pt((cw - w) * (pan.x + 1f) / 2f, (ch - h) * (pan.y + 1f) / 2f)

  /** [pan] after the picture was dragged by ([dx], [dy]) in the cell's units: it follows the finger until an edge. */
  fun dragged(cw: Float, ch: Float, iw: Float, ih: Float, dx: Float, dy: Float): Pt {
    val s = scale(cw, ch, iw, ih)
    fun axis(p: Float, d: Float, slack: Float) = if (abs(slack) < 1f) p else (p + 2f * d / slack).coerceIn(-1f, 1f)
    return Pt(axis(pan.x, dx, cw - iw * s), axis(pan.y, dy, ch - ih * s))
  }

  companion object {
    fun placed(meme: MemeId) = Cell(meme, fit = Fit.CONTAIN)
  }
}

@Serializable
sealed interface Base {
  /** Every picture the base draws from. */
  val memes: List<MemeId>

  /** What `derived_from.from` names: the picture itself, or a collage's first filled cell. */
  val primary: MemeId get() = memes.first()

  fun validate()

  @Serializable @SerialName("single")
  data class Single(val meme: MemeId) : Base {
    override val memes get() = listOf(meme)
    override fun validate() {}
  }

  @Serializable @SerialName("collage")
  data class Collage(
    val layout: Layout,
    val width: Int = 1080,
    val height: Int = 1080,
    /** null is an empty cell that shows the background; always as many as the layout has. */
    val cells: List<Cell?>,
    val gap: Int = 6,
    val bg: Rgba = Rgba.WHITE,
  ) : Base {
    override val memes get() = cells.filterNotNull().map { it.meme }

    /** Same pictures in the same order, as many as fit; the rest stay empty. */
    fun withLayout(next: Layout): Collage {
      val filled = cells.filterNotNull()
      return copy(layout = next, cells = List(next.slots.size) { filled.getOrNull(it) })
    }

    override fun validate() {
      if (cells.size != layout.slots.size) throw EditError("拼圖的版型 $layout 要 ${layout.slots.size} 格，給了 ${cells.size} 格")
      if (width !in 64..MAX_SIDE || height !in 64..MAX_SIDE) throw EditError("拼圖尺寸超出範圍：$width×$height")
      if (gap < 0 || gap > minOf(width, height) / 8) throw EditError("collage.gap 超出範圍：$gap")
      if (cells.all { it == null }) throw EditError("拼圖至少要有一格放圖")
      cells.filterNotNull().forEach(Cell::validate)
    }

    companion object {
      const val MAX_SIDE = 4096

      fun of(layout: Layout, memes: List<MemeId>) = Collage(layout, cells = List(layout.slots.size) { memes.getOrNull(it)?.let(Cell::placed) })
    }
  }
}

/** Which ratio button is lit; drawing only looks at [Crop.rect]. */
@Serializable
enum class Aspect(val label: String, val ratio: Pair<Int, Int>?) {
  @SerialName("original") ORIGINAL("原圖", null),
  @SerialName("free") FREE("自由", null),
  @SerialName("1:1") SQUARE("1:1", 1 to 1),
  @SerialName("4:5") PORTRAIT("4:5", 4 to 5),
  @SerialName("9:16") STORY("9:16", 9 to 16),
  @SerialName("16:9") WIDE("16:9", 16 to 9),
  @SerialName("4:3") PHOTO("4:3", 4 to 3),
}

@Serializable
enum class FontId(val label: String) {
  @SerialName("black") BLACK("粗體描邊"),
  @SerialName("jhenghei") JHENGHEI("正黑"),
  @SerialName("serif") SERIF("明體"),
  @SerialName("kai") KAI("楷書"),
  @SerialName("round") ROUND("圓體"),
  @SerialName("hand") HAND("手寫"),
  @SerialName("typewriter") TYPEWRITER("打字機"),
}

/** Outline → box → plain, one tap each on the editor's "A". */
@Serializable
enum class TextStyle {
  @SerialName("outline") OUTLINE,
  @SerialName("box") BOX,
  @SerialName("plain") PLAIN;

  fun next(): TextStyle = entries[(ordinal + 1) % entries.size]
}

@Serializable
enum class Align {
  @SerialName("left") LEFT,
  @SerialName("center") CENTER,
  @SerialName("right") RIGHT;

  fun next(): Align = when (this) {
    CENTER -> LEFT
    LEFT -> RIGHT
    RIGHT -> CENTER
  }
}

@Serializable
@JvmInline
value class LayerId(val n: Int)

/** GIF frames from 0, start included, end excluded. */
@Serializable
data class FrameRange(val start: Int, val end: Int)

/**
 * A block of text. [pos] is its centre in canvas fractions; [size] is the em height with the canvas's short side as 1;
 * [scale] and [rotation] (degrees, clockwise) come from the pinch gesture and are kept apart from [size] so the slider and the
 * gesture do not overwrite each other.
 */
@Serializable
data class TextLayer(
  val id: LayerId,
  val text: String,
  val font: FontId = FontId.BLACK,
  val size: Float = 0.08f,
  val color: Rgba = Rgba.WHITE,
  val style: TextStyle = TextStyle.OUTLINE,
  val shadow: Boolean = false,
  val align: Align = Align.CENTER,
  val pos: Pt = Pt(0.5f, 0.5f),
  val scale: Float = 1f,
  val rotation: Float = 0f,
  val frames: FrameRange? = null,
) {
  fun validate() {
    check("text.size", size, 0.005f, 1f)
    check("text.scale", scale, 0.1f, 10f)
    check("text.rotation", rotation, -360f, 360f)
    check("text.pos.x", pos.x, -0.5f, 1.5f)
    check("text.pos.y", pos.y, -0.5f, 1.5f)
    frames?.let { if (it.start < 0 || it.start >= it.end) throw EditError("text.frames 超出範圍：${it.start}..${it.end}") }
  }
}

/** One brush stroke: radius with the canvas's short side as 1, points in canvas fractions. */
@Serializable
data class Stroke(val radius: Float, val points: List<Pt>)

@Serializable
data class EraseMask(val rects: List<NRect> = emptyList(), val strokes: List<Stroke> = emptyList()) {
  val isEmpty get() = rects.isEmpty() && strokes.all { it.points.isEmpty() }

  fun validate() {
    if (isEmpty) throw EditError("去字的範圍是空的")
    rects.forEach { it.validate("erase.rect") }
    for (s in strokes) {
      check("erase.stroke.radius", s.radius, 0.001f, 0.5f)
      for (p in s.points) {
        check("erase.stroke.x", p.x, -0.5f, 1.5f)
        check("erase.stroke.y", p.y, -0.5f, 1.5f)
      }
    }
  }
}

@Serializable
enum class Speed {
  @SerialName("0.5x") HALF,
  @SerialName("1x") NORMAL,
  @SerialName("1.5x") ONE_AND_HALF,
  @SerialName("2x") DOUBLE,
}

/**
 * Applied in this order: flip left-right → flip up-down → [quarterTurns] × 90° clockwise → fine [angle] (zoomed in so no
 * blank corner shows, canvas size unchanged) → cut out [rect] (fractions of the canvas after the previous steps).
 */
@Serializable
data class Crop(
  @SerialName("flip_h") val flipH: Boolean = false,
  @SerialName("flip_v") val flipV: Boolean = false,
  @SerialName("quarter_turns") val quarterTurns: Int = 0,
  val angle: Float = 0f,
  val rect: NRect = NRect.FULL,
  val aspect: Aspect = Aspect.ORIGINAL,
) {
  val isIdentity get() = !flipH && !flipV && quarterTurns == 0 && angle == 0f && rect == NRect.FULL

  fun validate() {
    if (quarterTurns !in 0..3) throw EditError("crop.quarter_turns 超出範圍：$quarterTurns")
    check("crop.angle", angle, -45f, 45f)
    rect.validate("crop.rect")
  }

  companion object {
    val IDENTITY = Crop()
  }
}

/** One edit. Text is a layer with an id: changing, moving or scaling it replaces the whole layer with an [UpdateText]. */
@Serializable(with = EditOpSerializer::class)
sealed interface EditOp {
  data class CropOp(val crop: Crop) : EditOp
  data class AddText(val layer: TextLayer) : EditOp
  data class UpdateText(val layer: TextLayer) : EditOp
  data class RemoveText(val id: LayerId) : EditOp
  /** Bring to the top. */
  data class RaiseText(val id: LayerId) : EditOp
  data class Erase(val mask: EraseMask) : EditOp
  /** Only GIFs use it; the last one wins. */
  data class SetSpeed(val speed: Speed) : EditOp
}

/**
 * The desktop flattens each op's fields next to `type` (serde's internally tagged enum), which kotlinx cannot express for a
 * wrapped value, so the tag is added and read here.
 */
object EditOpSerializer : KSerializer<EditOp> {
  override val descriptor: SerialDescriptor = JsonElement.serializer().descriptor

  override fun serialize(encoder: Encoder, value: EditOp) {
    val json = (encoder as JsonEncoder).json
    fun tagged(type: String, body: JsonElement) = buildJsonObject {
      put("type", type)
      body.jsonObject.forEach { (k, v) -> put(k, v) }
    }
    val element = when (value) {
      is EditOp.CropOp -> tagged("crop", json.encodeToJsonElement(Crop.serializer(), value.crop))
      is EditOp.AddText -> tagged("add_text", json.encodeToJsonElement(TextLayer.serializer(), value.layer))
      is EditOp.UpdateText -> tagged("update_text", json.encodeToJsonElement(TextLayer.serializer(), value.layer))
      is EditOp.RemoveText -> buildJsonObject { put("type", "remove_text"); put("id", value.id.n) }
      is EditOp.RaiseText -> buildJsonObject { put("type", "raise_text"); put("id", value.id.n) }
      is EditOp.Erase -> tagged("erase", json.encodeToJsonElement(EraseMask.serializer(), value.mask))
      is EditOp.SetSpeed -> buildJsonObject { put("type", "speed"); put("speed", json.encodeToJsonElement(Speed.serializer(), value.speed)) }
    }
    encoder.encodeJsonElement(element)
  }

  override fun deserialize(decoder: Decoder): EditOp {
    val json = (decoder as JsonDecoder).json
    val obj = decoder.decodeJsonElement().jsonObject
    val body = JsonObject(obj - "type")
    return when (val type = obj["type"]?.jsonPrimitive?.content) {
      "crop" -> EditOp.CropOp(json.decodeFromJsonElement(Crop.serializer(), body))
      "add_text" -> EditOp.AddText(json.decodeFromJsonElement(TextLayer.serializer(), body))
      "update_text" -> EditOp.UpdateText(json.decodeFromJsonElement(TextLayer.serializer(), body))
      "remove_text" -> EditOp.RemoveText(LayerId(body.getValue("id").jsonPrimitive.int))
      "raise_text" -> EditOp.RaiseText(LayerId(body.getValue("id").jsonPrimitive.int))
      "erase" -> EditOp.Erase(json.decodeFromJsonElement(EraseMask.serializer(), body))
      "speed" -> EditOp.SetSpeed(json.decodeFromJsonElement(Speed.serializer(), body.getValue("speed")))
      else -> throw EditError("不認得的編輯操作：$type")
    }
  }
}

/** Ops that change the base's pixels, applied in order. */
sealed interface RasterOp {
  data class CropStep(val crop: Crop) : RasterOp
  data class EraseStep(val mask: EraseMask) : RasterOp
}

/** A list of ops folded down: pixel ops in order, text layers bottom to top, the speed. */
data class Scene(val raster: List<RasterOp>, val layers: List<TextLayer>, val speed: Speed) {
  fun layer(id: LayerId): TextLayer? = layers.firstOrNull { it.id == id }

  companion object {
    val EMPTY = Scene(emptyList(), emptyList(), Speed.NORMAL)

    /** Checks every op on the way (ranges, layer ids), the same rules as the desktop's `Scene::fold`. */
    fun fold(ops: List<EditOp>): Scene = ops.fold(EMPTY) { s, op -> s.push(op) }
  }

  fun push(op: EditOp): Scene = when (op) {
    is EditOp.CropOp -> op.crop.validate().let { copy(raster = raster + RasterOp.CropStep(op.crop)) }
    is EditOp.Erase -> op.mask.validate().let { copy(raster = raster + RasterOp.EraseStep(op.mask)) }
    is EditOp.AddText -> {
      op.layer.validate()
      if (layers.any { it.id == op.layer.id }) throw EditError("文字圖層 #${op.layer.id.n} 已經存在")
      copy(layers = layers + op.layer)
    }
    is EditOp.UpdateText -> {
      op.layer.validate()
      val i = indexOf(op.layer.id)
      copy(layers = layers.toMutableList().also { it[i] = op.layer })
    }
    is EditOp.RemoveText -> copy(layers = layers.toMutableList().also { it.removeAt(indexOf(op.id)) })
    is EditOp.RaiseText -> {
      val i = indexOf(op.id)
      copy(layers = layers.toMutableList().also { it.add(it.removeAt(i)) })
    }
    is EditOp.SetSpeed -> copy(speed = op.speed)
  }

  private fun indexOf(id: LayerId): Int = layers.indexOfFirst { it.id == id }.also { if (it < 0) throw EditError("沒有文字圖層 #${id.n}") }
}

/** A checked document: only [EditDoc.of] and [EditDoc.parse] make one, both validate, so everything downstream trusts it. */
@Serializable(with = EditDocSerializer::class)
class EditDoc private constructor(val base: Base, val ops: List<EditOp>) {
  fun scene(): Scene = Scene.fold(ops)
  fun toJson(): JsonElement = WireJson.encodeToJsonElement(EditDocSerializer, this)

  override fun equals(other: Any?) = other is EditDoc && other.base == base && other.ops == ops
  override fun hashCode() = 31 * base.hashCode() + ops.hashCode()
  override fun toString() = "EditDoc($base, $ops)"

  companion object {
    fun of(base: Base, ops: List<EditOp>): EditDoc {
      base.validate()
      Scene.fold(ops)
      return EditDoc(base, ops)
    }

    /** Throws [EditError] for anything the desktop would also refuse. */
    fun parse(json: JsonElement): EditDoc = try {
      WireJson.decodeFromJsonElement(EditDocSerializer, json)
    } catch (e: SerializationException) {
      throw EditError("編輯文件讀不懂：${e.message}")
    } catch (e: NoSuchElementException) {
      throw EditError("編輯文件缺欄位：${e.message}")
    }
  }
}

@Serializable
private class RawEditDoc(val base: Base, val ops: List<EditOp>)

object EditDocSerializer : KSerializer<EditDoc> {
  override val descriptor: SerialDescriptor = RawEditDoc.serializer().descriptor
  override fun serialize(encoder: Encoder, value: EditDoc) = encoder.encodeSerializableValue(RawEditDoc.serializer(), RawEditDoc(value.base, value.ops))
  override fun deserialize(decoder: Decoder): EditDoc = decoder.decodeSerializableValue(RawEditDoc.serializer()).let { EditDoc.of(it.base, it.ops) }
}

/** What "discard these changes?" counts. */
data class EditSummary(val texts: Int = 0, val crops: Int = 0, val erases: Int = 0, val collage: Boolean = false, val speedChanged: Boolean = false) {
  val isEmpty get() = this == EditSummary()

  /** "加了 1 段字、裁切 1 次", or "" when nothing changed. */
  fun describe(): String = buildList {
    if (collage) add("排成拼圖")
    if (texts > 0) add("加了 $texts 段字")
    if (crops > 0) add("裁切 $crops 次")
    if (erases > 0) add("去字 $erases 次")
    if (speedChanged) add("改了速度")
  }.joinToString("、")
}

/**
 * Editing in progress: every op plus a cursor. `all.take(cursor)` is what the screen shows; ops after the cursor can be redone
 * until a new op drops them. Undo and redo move the cursor and never snapshot pixels.
 */
data class EditSession(val base: Base, val all: List<EditOp> = emptyList(), val cursor: Int = 0) {
  val ops: List<EditOp> get() = all.take(cursor)
  val canUndo get() = cursor > 0
  val canRedo get() = cursor < all.size

  fun scene(): Scene = Scene.fold(ops)

  /** For saving: the ops before the cursor. */
  fun doc(): EditDoc = EditDoc.of(base, ops)

  /** An invalid op throws and leaves the session as it was. */
  fun push(op: EditOp): EditSession {
    scene().push(op)
    return EditSession(base, ops + op, cursor + 1)
  }

  fun undo() = if (canUndo) copy(cursor = cursor - 1) else this
  fun redo() = if (canRedo) copy(cursor = cursor + 1) else this

  /** Swapping the base (collage layout or cells) is not an op, so undo does not cover it; the ops stay. */
  fun withBase(next: Base): EditSession {
    next.validate()
    return copy(base = next)
  }

  /** Above every id ever used, the redoable ones included, so redoing never collides. */
  fun nextLayerId(): LayerId = LayerId((all.mapNotNull { (it as? EditOp.AddText)?.layer?.id?.n }.maxOrNull() ?: -1) + 1)

  fun summary(initial: Base): EditSummary {
    val s = scene()
    return EditSummary(
      texts = s.layers.size,
      crops = s.raster.count { it is RasterOp.CropStep },
      erases = s.raster.count { it is RasterOp.EraseStep },
      collage = base != initial,
      speedChanged = s.speed != Speed.NORMAL,
    )
  }

  companion object {
    /** Reopening a saved version: every op is there, so undo walks back to the base picture. */
    fun resume(doc: EditDoc) = EditSession(doc.base, doc.ops, doc.ops.size)
  }
}
