package app.memelib.editor

import android.content.res.AssetManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BlurMaskFilter
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.fonts.Font
import android.graphics.fonts.FontFamily
import app.memelib.model.MemeId
import java.io.ByteArrayOutputStream
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin

/**
 * The faces behind each [FontId]. Three are packed in the APK (see `editorFonts` in build.gradle.kts); 明體 and 正黑 use the
 * phone's own CJK fonts; 楷書 and 手寫 are desktop-only and draw with the phone's serif, keeping their id so the computer
 * still draws them right.
 */
class FontBook(private val assets: AssetManager?) {
  private val cache = HashMap<FontId, Typeface>()

  fun typeface(font: FontId): Typeface = synchronized(cache) { cache.getOrPut(font) { load(font) } }

  private fun asset(name: String): FontFamily? = try {
    assets?.let { FontFamily.Builder(Font.Builder(it, "fonts/$name").build()).build() }
  } catch (_: Exception) {
    null
  }

  /** The chosen face first; characters it lacks come from the next face, then the system's CJK fallback. */
  private fun chain(vararg names: String, system: String): Typeface {
    val families = names.mapNotNull(::asset)
    if (families.isEmpty()) return Typeface.create(system, Typeface.BOLD)
    val b = Typeface.CustomFallbackBuilder(families[0])
    families.drop(1).forEach(b::addCustomFallback)
    return b.setSystemFallback(system).build()
  }

  private fun load(font: FontId): Typeface = when (font) {
    FontId.BLACK -> chain(BLACK, system = "sans-serif")
    FontId.ROUND -> chain(ROUND, BLACK, system = "sans-serif")
    FontId.TYPEWRITER -> chain(COURIER, system = "serif")
    FontId.JHENGHEI -> Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD)
    FontId.SERIF -> Typeface.create(Typeface.SERIF, Typeface.BOLD)
    FontId.KAI, FontId.HAND -> Typeface.create(Typeface.SERIF, Typeface.NORMAL)
  }

  companion object {
    const val BLACK = "NotoSansTC-Black.otf"
    const val ROUND = "jf-openhuninn-2.1.ttf"
    const val COURIER = "CourierPrime-Bold.ttf"

    /** What the font row offers on the phone, in the desktop's order. */
    val ON_PHONE = listOf(FontId.BLACK, FontId.JHENGHEI, FontId.SERIF, FontId.ROUND, FontId.TYPEWRITER)
  }
}

/**
 * Lays out and draws one text layer exactly like the desktop's `render\text.rs`: fixed line height and baseline (so switching
 * fonts does not make the block jump), wrap at 90% of the canvas width, centre at [TextLayer.pos], rotate, then scale.
 */
object TextPainter {
  private const val LINE_HEIGHT = 1.25f
  private const val BASELINE = (LINE_HEIGHT - 1f) / 2f + 0.88f
  private const val OUTLINE_WIDTH = 0.18f

  class Line(val text: String, val x0: Float, val top: Float, val width: Float)
  class Laid(val lines: List<Line>, val width: Float, val height: Float, val px: Float)

  private fun breakableAfter(cp: Int) = Character.isWhitespace(cp) || cp >= 0x2E80

  fun paint(fonts: FontBook, layer: TextLayer, px: Float) = Paint(Paint.ANTI_ALIAS_FLAG).apply {
    typeface = fonts.typeface(layer.font)
    textSize = px
  }

  fun layOut(fonts: FontBook, layer: TextLayer, canvasW: Float, canvasH: Float): Laid {
    val px = layer.size * min(canvasW, canvasH)
    val maxWidth = max(0.9f * canvasW / layer.scale, px)
    val p = paint(fonts, layer, px)
    val raw = ArrayList<Pair<String, Float>>()
    for (source in layer.text.replace("\r", "").replace('\t', ' ').split('\n')) wrap(source, p, maxWidth, raw)
    val width = raw.maxOfOrNull { it.second } ?: 0f
    val lh = LINE_HEIGHT * px
    val lines = raw.mapIndexed { i, (text, w) ->
      val x0 = when (layer.align) {
        Align.LEFT -> 0f
        Align.CENTER -> (width - w) / 2f
        Align.RIGHT -> width - w
      }
      Line(text, x0, lh * i, w)
    }
    return Laid(lines, width, lh * lines.size, px)
  }

  /** Chinese can break after any character, Latin only after a space; trailing spaces do not count toward a line's width. */
  private fun wrap(source: String, p: Paint, maxWidth: Float, out: MutableList<Pair<String, Float>>) {
    val cps = source.codePoints().toArray()
    val adv = cps.map { p.measureText(String(Character.toChars(it))) }
    fun trimmedWidth(from: Int, to: Int): Float {
      var end = to
      while (end > from && Character.isWhitespace(cps[end - 1])) end--
      return (from until end).sumOf { adv[it].toDouble() }.toFloat()
    }
    fun text(from: Int, to: Int) = String(cps, from, to - from).trimEnd()
    var start = 0
    var width = 0f
    var lastBreak = -1
    var i = 0
    while (i < cps.size) {
      val cp = cps[i]
      if (width + adv[i] > maxWidth && i > start && !Character.isWhitespace(cp)) {
        val cut = if (lastBreak > start) lastBreak else i
        out += text(start, cut) to trimmedWidth(start, cut)
        start = cut
        while (start < cps.size && start < i && Character.isWhitespace(cps[start])) start++
        width = (start until i).sumOf { adv[it].toDouble() }.toFloat()
        lastBreak = -1
      }
      width += adv[i]
      if (breakableAfter(cp)) lastBreak = i + 1
      i++
    }
    out += text(start, cps.size) to trimmedWidth(start, cps.size)
  }

  /** Canvas pixels ← the layer's local block coordinates (origin at the block's top-left, unscaled, unrotated). */
  fun matrix(layer: TextLayer, laid: Laid, canvasW: Float, canvasH: Float) = Matrix().apply {
    setTranslate(-laid.width / 2f, -laid.height / 2f)
    postScale(layer.scale, layer.scale)
    postRotate(layer.rotation)
    postTranslate(layer.pos.x * canvasW, layer.pos.y * canvasH)
  }

  /** The block plus its box padding and outline, in local coordinates. */
  private fun localBounds(layer: TextLayer, laid: Laid): RectF {
    val grow = OUTLINE_WIDTH * laid.px + if (layer.shadow) 0.25f * laid.px else 0f
    val pad = if (layer.style == TextStyle.BOX) 0.3f * laid.px else 0f
    return RectF(-pad - grow, -grow, laid.width + pad + grow, laid.height + grow)
  }

  /** Where the layer lands on the canvas (for the drag handles and hit tests). */
  fun bounds(fonts: FontBook, layer: TextLayer, canvasW: Float, canvasH: Float): RectF {
    val laid = layOut(fonts, layer, canvasW, canvasH)
    return RectF(localBounds(layer, laid)).also { matrix(layer, laid, canvasW, canvasH).mapRect(it) }
  }

  fun hit(fonts: FontBook, layer: TextLayer, canvasW: Float, canvasH: Float, x: Float, y: Float, slop: Float = 0f): Boolean {
    val laid = layOut(fonts, layer, canvasW, canvasH)
    if (laid.lines.all { it.text.isBlank() }) return false
    val inverse = Matrix().also { matrix(layer, laid, canvasW, canvasH).invert(it) }
    val p = floatArrayOf(x, y).also(inverse::mapPoints)
    val local = localBounds(layer, laid).apply { inset(-slop / layer.scale, -slop / layer.scale) }
    return local.contains(p[0], p[1])
  }

  /** Draws [layer] on a canvas that is [canvasW]×[canvasH] pixels. Preview and saving both come here. */
  fun draw(canvas: Canvas, fonts: FontBook, layer: TextLayer, canvasW: Float, canvasH: Float) {
    val laid = layOut(fonts, layer, canvasW, canvasH)
    if (laid.lines.all { it.text.isBlank() }) return
    canvas.save()
    canvas.concat(matrix(layer, laid, canvasW, canvasH))
    if (layer.shadow) {
      canvas.save()
      canvas.translate(0.03f * laid.px, 0.05f * laid.px)
      paintBlock(canvas, fonts, layer, laid, shadow = true)
      canvas.restore()
    }
    paintBlock(canvas, fonts, layer, laid, shadow = false)
    canvas.restore()
  }

  private fun paintBlock(canvas: Canvas, fonts: FontBook, layer: TextLayer, laid: Laid, shadow: Boolean) {
    val px = laid.px
    val (fill, back) = when (layer.style) {
      TextStyle.OUTLINE -> layer.color to layer.color.contrast()
      TextStyle.BOX -> layer.color.contrast() to null
      TextStyle.PLAIN -> layer.color to null
    }
    fun Paint.colour(c: Rgba) {
      color = if (shadow) 0x8C000000.toInt() else c.argb
      if (shadow) maskFilter = BlurMaskFilter(max(0.12f * px, 1f), BlurMaskFilter.Blur.NORMAL)
    }
    val lh = LINE_HEIGHT * px
    if (layer.style == TextStyle.BOX) {
      val box = Paint(Paint.ANTI_ALIAS_FLAG).apply { colour(layer.color) }
      for (l in laid.lines) {
        if (l.width <= 0f) continue
        canvas.drawRoundRect(RectF(l.x0 - 0.3f * px, l.top, l.x0 + l.width + 0.3f * px, l.top + lh), 0.28f * px, 0.28f * px, box)
      }
    }
    val text = paint(fonts, layer, px)
    for (l in laid.lines) {
      val baseline = l.top + BASELINE * px
      if (back != null) {
        val stroke = Paint(text).apply {
          style = Paint.Style.STROKE
          strokeWidth = OUTLINE_WIDTH * px
          strokeJoin = Paint.Join.ROUND
          strokeCap = Paint.Cap.ROUND
          colour(back)
        }
        canvas.drawText(l.text, l.x0, baseline, stroke)
      }
      canvas.drawText(l.text, l.x0, baseline, Paint(text).apply { colour(fill) })
    }
  }

  /** The end of the last line, for the typing caret, in canvas pixels. */
  fun caret(fonts: FontBook, layer: TextLayer, canvasW: Float, canvasH: Float): Pair<FloatArray, FloatArray> {
    val laid = layOut(fonts, layer, canvasW, canvasH)
    val m = matrix(layer, laid, canvasW, canvasH)
    val last = laid.lines.lastOrNull()
    val x = last?.let { it.x0 + it.width + 0.04f * laid.px } ?: (laid.width / 2f)
    val top = last?.top ?: 0f
    val pts = floatArrayOf(x, top + 0.1f * laid.px, x, top + 1.15f * laid.px).also(m::mapPoints)
    return floatArrayOf(pts[0], pts[1]) to floatArrayOf(pts[2], pts[3])
  }
}

class RenderError(message: String) : Exception(message)

/**
 * Draws an [EditDoc] into a bitmap: base (one picture or a collage; a GIF's first frame) → crops and erases in order → text
 * layers on top. [load] returns the original's bytes, or null when it is not on the phone.
 */
class Renderer(val fonts: FontBook, private val load: (MemeId) -> ByteArray?) {

  fun decode(id: MemeId, maxSide: Int): Bitmap {
    val bytes = load(id) ?: throw RenderError("這張的原圖不在手機上")
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) throw RenderError("圖檔解不開")
    var sample = 1
    while (max(bounds.outWidth, bounds.outHeight) / (sample * 2) >= maxSide) sample *= 2
    val opts = BitmapFactory.Options().apply { inSampleSize = sample; inPreferredConfig = Bitmap.Config.ARGB_8888; inMutable = true }
    val bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts) ?: throw RenderError("圖檔解不開")
    val long = max(bmp.width, bmp.height)
    if (long <= maxSide) return bmp
    val s = maxSide.toFloat() / long
    return Bitmap.createScaledBitmap(bmp, max(1, (bmp.width * s).roundToInt()), max(1, (bmp.height * s).roundToInt()), true)
  }

  /** The base picture, its long side at most [maxSide] (a collage is drawn at its own size, scaled the same way). */
  fun base(base: Base, maxSide: Int): Bitmap = when (base) {
    is Base.Single -> decode(base.meme, maxSide)
    is Base.Collage -> collage(base, maxSide)
  }

  private fun collage(c: Base.Collage, maxSide: Int): Bitmap {
    val s = min(1f, maxSide.toFloat() / max(c.width, c.height))
    val out = Bitmap.createBitmap(max(1, (c.width * s).roundToInt()), max(1, (c.height * s).roundToInt()), Bitmap.Config.ARGB_8888)
    val canvas = Canvas(out)
    canvas.drawColor(c.bg.argb)
    canvas.scale(out.width.toFloat() / c.width, out.height.toFloat() / c.height)
    val filter = Paint(Paint.FILTER_BITMAP_FLAG or Paint.ANTI_ALIAS_FLAG)
    for ((cell, r) in c.cells.zip(cellRects(c))) {
      cell ?: continue
      val img = decode(cell.meme, min(MAX_SIDE, (max(r.width(), r.height()) * cell.zoom * 2).roundToInt()))
      val cw = r.width().toFloat()
      val ch = r.height().toFloat()
      val sc = cell.scale(cw, ch, img.width.toFloat(), img.height.toFloat())
      var sw = max((img.width * sc).roundToInt(), 1)
      var sh = max((img.height * sc).roundToInt(), 1)
      // Rounding can leave a covered cell one pixel short; clamping keeps a line of background from showing at its edge.
      if (cell.fit == Fit.COVER) {
        sw = max(sw, r.width())
        sh = max(sh, r.height())
      }
      val at = cell.offset(cw, ch, sw.toFloat(), sh.toFloat())
      val left = r.left + at.x.roundToInt()
      val top = r.top + at.y.roundToInt()
      canvas.save()
      canvas.clipRect(r)
      canvas.drawBitmap(img, Rect(0, 0, img.width, img.height), Rect(left, top, left + sw, top + sh), filter)
      canvas.restore()
    }
    return out
  }

  /** Crops and erases in order. [onErase] hears how clean each fill came out (the editor warns on busy backgrounds). */
  fun raster(src: Bitmap, ops: List<RasterOp>, onErase: (Inpaint.Report) -> Unit = {}): Bitmap {
    var img = src
    for (op in ops) {
      img = when (op) {
        is RasterOp.CropStep -> crop(img, op.crop)
        is RasterOp.EraseStep -> erase(img, op.mask).also { onErase(it.second) }.first
      }
    }
    return img
  }

  /** Text on top, in a fresh copy. */
  fun withText(img: Bitmap, layers: List<TextLayer>): Bitmap {
    val out = img.copy(Bitmap.Config.ARGB_8888, true)
    val canvas = Canvas(out)
    for (l in layers) TextPainter.draw(canvas, fonts, l, out.width.toFloat(), out.height.toFloat())
    return out
  }

  fun render(doc: EditDoc, maxSide: Int = MAX_SIDE): Bitmap {
    val scene = doc.scene()
    return withText(raster(base(doc.base, maxSide), scene.raster), scene.layers)
  }

  companion object {
    /** Saving caps the long side here: a phone photo fits, and the fill's working memory stays bounded. */
    const val MAX_SIDE = 4096

    /** The pixel rect of each collage cell at the collage's own size; the outer frame and the gaps between cells are [Base.Collage.gap]. */
    fun cellRects(c: Base.Collage): List<Rect> {
      fun edge(f: Float, side: Int) = (c.gap + f * (side - c.gap)).roundToInt()
      return c.layout.slots.map { (fx0, fy0, fx1, fy1) ->
        val x0 = edge(fx0, c.width)
        val y0 = edge(fy0, c.height)
        val x1 = max(edge(fx1, c.width) - c.gap, x0 + 1)
        val y1 = max(edge(fy1, c.height) - c.gap, y0 + 1)
        Rect(x0, y0, x1, y1)
      }
    }

    /** Flips and quarter turns move pixels (four turns give the picture back); only a fine angle resamples. */
    fun crop(src: Bitmap, c: Crop): Bitmap {
      val m = Matrix()
      if (c.flipH) m.postScale(-1f, 1f)
      if (c.flipV) m.postScale(1f, -1f)
      m.postRotate(90f * c.quarterTurns)
      val o = if (m.isIdentity) src else Bitmap.createBitmap(src, 0, 0, src.width, src.height, m, false)
      val w = o.width.toFloat()
      val h = o.height.toFloat()
      val r = c.rect
      val x0 = (r.x * w).roundToInt()
      val y0 = (r.y * h).roundToInt()
      val x1 = min(((r.x + r.w) * w).roundToInt(), o.width)
      val y1 = min(((r.y + r.h) * h).roundToInt(), o.height)
      val cx = x0.coerceIn(0, o.width - 1)
      val cy = y0.coerceIn(0, o.height - 1)
      val cw = max(x1 - x0, 1).coerceAtMost(o.width - cx)
      val ch = max(y1 - y0, 1).coerceAtMost(o.height - cy)
      if (c.angle == 0f) return if (cx == 0 && cy == 0 && cw == o.width && ch == o.height) o else Bitmap.createBitmap(o, cx, cy, cw, ch)
      val theta = Math.toRadians(c.angle.toDouble())
      val sn = abs(sin(theta)).toFloat()
      val cs = abs(cos(theta)).toFloat()
      val cover = max((w * cs + h * sn) / w, (w * sn + h * cs) / h)
      val dst = Bitmap.createBitmap(cw, ch, Bitmap.Config.ARGB_8888)
      val t = Matrix().apply {
        setTranslate(-w / 2f, -h / 2f)
        postScale(cover, cover)
        postRotate(c.angle)
        postTranslate(w / 2f - cx, h / 2f - cy)
      }
      Canvas(dst).drawBitmap(o, t, Paint(Paint.FILTER_BITMAP_FLAG or Paint.ANTI_ALIAS_FLAG))
      return dst
    }

    fun erase(src: Bitmap, mask: EraseMask): Pair<Bitmap, Inpaint.Report> {
      val w = src.width
      val h = src.height
      val px = IntArray(w * h).also { src.getPixels(it, 0, w, 0, 0, w, h) }
      val report = Inpaint.fillScaled(px, w, h, Inpaint.rasterize(mask, w, h))
      val out = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
      out.setPixels(px, 0, w, 0, 0, w, h)
      return out to report
    }

    fun png(bmp: Bitmap): ByteArray = ByteArrayOutputStream().also { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
  }
}
