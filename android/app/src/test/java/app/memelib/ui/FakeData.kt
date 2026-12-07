package app.memelib.ui

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Shader
import androidx.compose.foundation.Image
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import app.memelib.data.Blobs
import app.memelib.model.MediaKind
import app.memelib.model.Meme
import app.memelib.model.MemeFacts
import app.memelib.model.OcrLine
import app.memelib.model.OcrRect
import app.memelib.model.OcrText
import app.memelib.model.PHash
import app.memelib.model.Sha256
import app.memelib.model.Source
import app.memelib.model.Time
import app.memelib.model.mid
import app.memelib.model.tag
import java.io.ByteArrayOutputStream
import java.io.File

/** Decodes the file on the spot so a screenshot never catches an image half-loaded. */
object BitmapRenderer : ImageRenderer {
  @Composable
  override fun Render(file: File, description: String, modifier: Modifier, scale: ContentScale) {
    val bmp = remember(file.path) { BitmapFactory.decodeFile(file.path).asImageBitmap() }
    Image(bmp, description, modifier, contentScale = scale)
  }
}

enum class Mood { Smile, Frown, Flat, Cat }

private class Art(
  val top: Int, val bottom: Int, val head: String, val foot: String, val mood: Mood, val w: Int = 480, val h: Int = 480,
  val gif: Boolean = false, val tags: List<String> = emptyList(), val favorite: Boolean = false,
  val note: String = "", val used: Int = 0, val usedAt: Long? = null, val addedHoursAgo: Int = 1,
)

/**
 * Pictures drawn by code (gradient, a plain face, two caption lines): enough to look like a wall without using any real
 * meme or photo. Files go where the app keeps originals, so the screens run their normal lookups.
 */
class FakeLibrary(root: File, val now: Long) {
  val blobs = Blobs(root)

  private val arts = listOf(
    Art(0xFF6F9BFF.toInt(), 0xFF3B5FC9.toInt(), "我先下班了", "明天見", Mood.Smile, h = 560, tags = listOf("上班"), addedHoursAgo = 1),
    Art(0xFF7FD6A4.toInt(), 0xFF2E9B6B.toInt(), "準時下班", "是一種態度", Mood.Smile, h = 420, note = "週五傍晚專用", favorite = true, addedHoursAgo = 2),
    Art(0xFFFF9A62.toInt(), 0xFFD9632F.toInt(), "距離下班還有", "七小時", Mood.Flat, h = 400, tags = listOf("上班"), used = 3, usedAt = now - 3_600_000, addedHoursAgo = 5),
    Art(0xFFFF8FA3.toInt(), 0xFFC83B5E.toInt(), "老闆說下班前", "再開個短會", Mood.Frown, w = 640, h = 400, tags = listOf("上班", "開會", "老闆"), used = 12, usedAt = now - 600_000, addedHoursAgo = 30, note = "週五傍晚專用"),
    Art(0xFF565B6A.toInt(), 0xFF22252E.toInt(), "下班？", "", Mood.Cat, h = 580, gif = true, tags = listOf("貓"), addedHoursAgo = 31),
    Art(0xFF8FD3E4.toInt(), 0xFF3A8CA8.toInt(), "下班後的我", "不接電話", Mood.Cat, h = 620, tags = listOf("貓", "上班"), used = 2, usedAt = now - 26 * 3_600_000, addedHoursAgo = 50),
    Art(0xFFC7A6FF.toInt(), 0xFF7A56D8.toInt(), "五點", "週末", Mood.Smile, tags = listOf("週末"), addedHoursAgo = 60),
    Art(0xFFFFE08A.toInt(), 0xFFE0A92A.toInt(), "下班了沒", "好喔", Mood.Flat, favorite = true, addedHoursAgo = 70),
    Art(0xFFE9E2C8.toInt(), 0xFF9A9275.toInt(), "週五", "下班", Mood.Smile, h = 440, addedHoursAgo = 80),
  )

  private val trashed = Art(0xFFB0B7C8.toInt(), 0xFF6E7488.toInt(), "刪掉的圖", "", Mood.Flat, addedHoursAgo = 100)

  val memes: List<Meme> = arts.mapIndexed { i, a -> build(i + 1, a, false) }
  val deleted: Meme = build(arts.size + 1, trashed, true)

  /** Everything the library holds, in the order the store would list it (newest first). */
  val all: List<Meme> = (memes + deleted).sortedByDescending { it.facts.addedAt.ms }

  private fun build(n: Int, a: Art, deleted: Boolean): Meme {
    val bytes = draw(a)
    val sha = Sha256.of(bytes)
    val facts = MemeFacts(
      id = mid(n), sha256 = sha, phash = PHash(n.toLong()), kind = if (a.gif) MediaKind.GIF else MediaKind.PNG,
      width = a.w, height = a.h, bytes = 180_000L + n * 7_000, addedAt = Time(now - a.addedHoursAgo * 3_600_000L),
      source = if (n % 2 == 0) Source.ShareSheet("Chrome") else Source.Clipboard, derivedFrom = null,
    )
    val file = blobs.original(sha, MediaKind.PNG)
    file.parentFile!!.mkdirs()
    file.writeBytes(bytes)
    // the GIF sample is stored as PNG bytes under a .gif name in the app's lookup, so mirror that path as well
    if (a.gif) blobs.original(sha, MediaKind.GIF).also { it.parentFile!!.mkdirs() }.writeBytes(bytes)
    val lines = listOf(a.head, a.foot).filter { it.isNotEmpty() }
    return Meme(
      facts = facts, note = a.note, tags = a.tags.map(::tag).sorted(), favorite = a.favorite, useCount = a.used,
      lastUsedAt = a.usedAt?.let(::Time), deletedAt = if (deleted) Time(now - 2 * 3_600_000L) else null,
      ocr = OcrText.Text(lines.mapIndexed { i, t -> OcrLine(t, OcrRect(0f, i * 40f, 200f, 40f)) }),
    )
  }

  private fun draw(a: Art): ByteArray {
    val bmp = Bitmap.createBitmap(a.w, a.h, Bitmap.Config.ARGB_8888)
    val c = Canvas(bmp)
    val p = Paint(Paint.ANTI_ALIAS_FLAG)
    p.shader = LinearGradient(0f, 0f, 0f, a.h.toFloat(), a.top, a.bottom, Shader.TileMode.CLAMP)
    c.drawRect(0f, 0f, a.w.toFloat(), a.h.toFloat(), p)
    p.shader = null
    val cx = a.w / 2f
    val cy = a.h / 2f
    val r = minOf(a.w, a.h) * 0.2f
    when (a.mood) {
      Mood.Cat -> {
        p.color = 0xFF2B2E36.toInt()
        c.drawCircle(cx, cy + r * 0.3f, r * 1.1f, p)
        val ear = android.graphics.Path().apply {
          moveTo(cx - r * 1.05f, cy - r * 0.3f); lineTo(cx - r * 0.9f, cy - r * 1.4f); lineTo(cx - r * 0.2f, cy - r * 0.7f); close()
          moveTo(cx + r * 1.05f, cy - r * 0.3f); lineTo(cx + r * 0.9f, cy - r * 1.4f); lineTo(cx + r * 0.2f, cy - r * 0.7f); close()
        }
        c.drawPath(ear, p)
        p.color = 0xFF7CE06B.toInt()
        c.drawCircle(cx - r * 0.4f, cy + r * 0.2f, r * 0.14f, p)
        c.drawCircle(cx + r * 0.4f, cy + r * 0.2f, r * 0.14f, p)
      }
      else -> {
        p.color = 0xFFFFD85E.toInt()
        c.drawCircle(cx, cy, r, p)
        p.color = 0xFF2B2E36.toInt()
        c.drawCircle(cx - r * 0.35f, cy - r * 0.2f, r * 0.11f, p)
        c.drawCircle(cx + r * 0.35f, cy - r * 0.2f, r * 0.11f, p)
        p.style = Paint.Style.STROKE
        p.strokeWidth = r * 0.1f
        p.strokeCap = Paint.Cap.ROUND
        when (a.mood) {
          Mood.Smile -> c.drawArc(RectF(cx - r * 0.5f, cy - r * 0.1f, cx + r * 0.5f, cy + r * 0.6f), 20f, 140f, false, p)
          Mood.Frown -> c.drawArc(RectF(cx - r * 0.5f, cy + r * 0.25f, cx + r * 0.5f, cy + r * 0.95f), 200f, 140f, false, p)
          else -> c.drawLine(cx - r * 0.4f, cy + r * 0.4f, cx + r * 0.4f, cy + r * 0.4f, p)
        }
      }
    }
    caption(c, a.head, a.w / 2f, a.h * 0.16f, a.w * 0.11f)
    if (a.foot.isNotEmpty()) caption(c, a.foot, a.w / 2f, a.h * 0.93f, a.w * 0.11f)
    return ByteArrayOutputStream().also { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
  }

  private fun caption(c: Canvas, text: String, x: Float, y: Float, size: Float) {
    val p = Paint(Paint.ANTI_ALIAS_FLAG).apply { textSize = size; textAlign = Paint.Align.CENTER; isFakeBoldText = true }
    p.style = Paint.Style.STROKE
    p.strokeWidth = size * 0.18f
    p.color = 0xFF000000.toInt()
    c.drawText(text, x, y, p)
    p.style = Paint.Style.FILL
    p.color = 0xFFFFFFFF.toInt()
    c.drawText(text, x, y, p)
  }
}
