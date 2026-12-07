package app.memelib.editor

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import androidx.test.core.app.ApplicationProvider
import app.memelib.model.MemeId
import app.memelib.model.mid
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35])
class RenderTest {
  private val context = ApplicationProvider.getApplicationContext<android.content.Context>()
  private val fonts = FontBook(context.assets)

  /** Every pixel different, so a moved or resampled pixel shows. */
  private fun pattern(w: Int, h: Int): Bitmap = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).apply {
    for (y in 0 until h) for (x in 0 until w) setPixel(x, y, Color.argb(255, x * 255 / w, y * 255 / h, (x * 7 + y * 13) % 256))
  }

  private fun pixels(b: Bitmap) = IntArray(b.width * b.height).also { b.getPixels(it, 0, b.width, 0, 0, b.width, b.height) }

  private fun solid(color: Int, w: Int = 60, h: Int = 40): ByteArray =
    Renderer.png(Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).apply { eraseColor(color) })

  @Test
  fun fourQuarterTurnsGiveThePictureBackPixelForPixel() {
    val src = pattern(64, 40)
    var img = src
    repeat(4) { img = Renderer.crop(img, Crop(quarterTurns = 1)) }
    assertArrayEquals(pixels(src), pixels(img))
    val once = Renderer.crop(src, Crop(quarterTurns = 1))
    assertEquals(40, once.width)
    assertEquals(64, once.height)
    assertEquals("順時針轉：原圖左下角到了左上角", src.getPixel(0, 39), once.getPixel(0, 0))
  }

  @Test
  fun flipsMovePixelsAndTwiceIsNothing() {
    val src = pattern(30, 20)
    val flipped = Renderer.crop(src, Crop(flipH = true))
    assertEquals(src.getPixel(29, 5), flipped.getPixel(0, 5))
    assertArrayEquals(pixels(src), pixels(Renderer.crop(flipped, Crop(flipH = true))))
  }

  @Test
  fun theFrameCutsTheFractionOfTheCanvas() {
    val src = pattern(640, 400)
    val out = Renderer.crop(src, Crop(rect = NRect(0.1875f, 0f, 0.625f, 1f)))
    assertEquals(400, out.width)
    assertEquals(400, out.height)
    assertEquals(src.getPixel(120, 0), out.getPixel(0, 0))
  }

  @Test
  fun aFineAngleZoomsInSoNoCornerIsBlank() {
    val src = pattern(200, 120)
    val out = Renderer.crop(src, Crop(angle = 20f))
    assertEquals(200, out.width)
    assertEquals(120, out.height)
    for ((x, y) in listOf(0 to 0, 199 to 0, 0 to 119, 199 to 119)) assertEquals("角落 ($x,$y) 不透明", 255, Color.alpha(out.getPixel(x, y)))
  }

  @Test
  fun aFineAngleActuallyTiltsThePicture() {
    val src = Bitmap.createBitmap(200, 120, Bitmap.Config.ARGB_8888)
    Canvas(src).apply {
      drawColor(Color.RED)
      drawRect(100f, 0f, 200f, 120f, Paint().apply { color = Color.BLUE })
    }
    val out = Renderer.crop(src, Crop(angle = 20f))
    val tilted = listOf(80, 90, 110, 120).any { x -> out.getPixel(x, 2) != out.getPixel(x, 117) }
    assertTrue("左紅右藍的分界轉 20° 後要變斜：同一欄上下顏色應該不同", tilted)
  }

  @Test
  fun collageCellsFollowTheDesktopsFormula() {
    val c = Base.Collage.of(Layout.BIG_LEFT, listOf(mid(1), mid(2), mid(3)))
    val r = Renderer.cellRects(c)
    assertEquals(listOf(6, 6, 537, 1074), listOf(r[0].left, r[0].top, r[0].right, r[0].bottom))
    assertEquals(listOf(543, 6, 1074, 537), listOf(r[1].left, r[1].top, r[1].right, r[1].bottom))
    assertEquals(listOf(543, 543, 1074, 1074), listOf(r[2].left, r[2].top, r[2].right, r[2].bottom))
  }

  @Test
  fun aCollageDrawsEachPictureInItsCellOnTheBackground() {
    val files = mapOf(mid(1) to solid(Color.RED), mid(2) to solid(Color.BLUE))
    val renderer = Renderer(fonts) { files[it] }
    val img = renderer.base(Base.Collage.of(Layout.SIDE2, listOf(mid(1), mid(2))), 4096)
    assertEquals(1080, img.width)
    assertEquals(Color.RED, img.getPixel(270, 540))
    assertEquals(Color.BLUE, img.getPixel(810, 540))
    assertEquals("外框是底色", Color.WHITE, img.getPixel(2, 540))
    assertEquals("中間的間距是底色", Color.WHITE, img.getPixel(540, 540))
  }

  @Test
  fun containKeepsTheCaptionsAndCoverCutsThem() {
    val yellow = Color.rgb(250, 210, 20)
    val green = Color.rgb(30, 150, 70)
    val captioned = Bitmap.createBitmap(300, 300, Bitmap.Config.ARGB_8888).apply {
      eraseColor(yellow)
      Canvas(this).drawRect(0f, 30f, 300f, 270f, Paint().apply { color = green })
    }
    val bytes = Renderer.png(captioned)
    val renderer = Renderer(fonts) { bytes }
    val bg = Color.rgb(1, 2, 3)
    val base = Base.Collage.of(Layout.STACK2, listOf(mid(1), mid(2))).let {
      it.copy(width = 900, height = 600, gap = 10, bg = Rgba(bg), cells = listOf(it.cells[0], it.cells[1]!!.copy(fit = Fit.COVER)))
    }
    val img = renderer.base(base, 4096)
    val (whole, filled) = Renderer.cellRects(base)
    assertEquals("上面的字幕整條在", yellow, img.getPixel(whole.centerX(), whole.top + 2))
    assertEquals("下面的字幕整條在", yellow, img.getPixel(whole.centerX(), whole.bottom - 3))
    assertEquals("左右塞不滿的地方是底色", bg, img.getPixel(whole.left + 2, whole.centerY()))
    assertEquals(bg, img.getPixel(whole.right - 3, whole.centerY()))
    assertEquals("蓋滿就把上面的字幕裁掉", green, img.getPixel(filled.centerX(), filled.top + 2))
    assertEquals("蓋滿時格子裡沒有底色", green, img.getPixel(filled.left + 2, filled.centerY()))
  }

  @Test
  fun aMissingOriginalIsAnErrorNotABlankPicture() {
    val renderer = Renderer(fonts) { null }
    try {
      renderer.base(Base.Single(mid(1)), 100)
      error("應該丟出 RenderError")
    } catch (e: RenderError) {
      assertTrue(e.message!!.contains("原圖"))
    }
  }

  @Test
  fun theBundledFacesAreLoadedNotTheDefault() {
    val black = fonts.typeface(FontId.BLACK)
    val round = fonts.typeface(FontId.ROUND)
    assertNotEquals(Typeface.DEFAULT, black)
    val p = TextPainter.paint(fonts, TextLayer(LayerId(0), "x"), 100f)
    val wBlack = p.measureText("Wide Text 下班")
    p.typeface = round
    assertNotEquals("圓體與粗體的字寬不同（兩套字型都讀到了）", wBlack, p.measureText("Wide Text 下班"))
  }

  @Test
  fun anOutlinedBlockIsCentredOnItsPositionWithFillAndOutline() {
    val img = Bitmap.createBitmap(400, 300, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.rgb(128, 128, 128)) }
    val layer = TextLayer(LayerId(0), "下班下班", size = 0.2f, pos = Pt(0.5f, 0.5f))
    val out = Renderer(fonts) { null }.withText(img, listOf(layer))
    val px = pixels(out)
    assertTrue("白字", px.any { it == Color.WHITE })
    assertTrue("黑邊", px.any { it == Color.BLACK })
    val b = TextPainter.bounds(fonts, layer, 400f, 300f)
    assertEquals(200f, b.centerX(), 2f)
    assertEquals(150f, b.centerY(), 2f)
    assertEquals("框外不動", Color.rgb(128, 128, 128), out.getPixel(5, 5))
    assertTrue(TextPainter.hit(fonts, layer, 400f, 300f, 200f, 150f))
    assertTrue(!TextPainter.hit(fonts, layer, 400f, 300f, 5f, 5f))
  }

  @Test
  fun aBoxBlockPaintsItsColourBehindContrastingText() {
    val img = Bitmap.createBitmap(400, 300, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.rgb(20, 20, 20)) }
    val yellow = Rgba.parse("#ffd60a")
    val layer = TextLayer(LayerId(0), "好", size = 0.2f, style = TextStyle.BOX, color = yellow)
    val out = Renderer(fonts) { null }.withText(img, listOf(layer))
    val b = TextPainter.bounds(fonts, layer, 400f, 300f)
    assertEquals("底框的左緣內側是框的顏色", yellow.argb, out.getPixel((b.left + 16).toInt(), 150))
    assertTrue("字是對比色（黑）", pixels(out).any { it == Color.BLACK })
  }

  @Test
  fun aLongLineWrapsInsideNinetyPercentOfTheWidth() {
    val layer = TextLayer(LayerId(0), "老闆說下班前再開個短會老闆說下班前再開個短會", size = 0.1f)
    val laid = TextPainter.layOut(fonts, layer, 400f, 400f)
    assertTrue("換成多行", laid.lines.size > 1)
    assertTrue(laid.width <= 360f + 0.01f)
    assertEquals(laid.lines.size * 1.25f * 40f, laid.height, 0.01f)
    val latin = TextPainter.layOut(fonts, layer.copy(text = "overtime again tonight please"), 200f, 400f)
    assertTrue("英文只在空白換行", latin.lines.all { !it.text.startsWith(" ") && it.text.isNotEmpty() })
  }

  @Test
  fun theSameDocumentDrawsTheSameBytesTwice() {
    val files = mapOf<MemeId, ByteArray>(mid(1) to Renderer.png(pattern(120, 80)))
    val renderer = Renderer(fonts) { files[it] }
    val doc = EditDoc.of(
      Base.Single(mid(1)),
      listOf(
        EditOp.CropOp(Crop(angle = 5f, rect = NRect(0.1f, 0.1f, 0.8f, 0.8f))),
        EditOp.Erase(EraseMask(rects = listOf(NRect(0.2f, 0.2f, 0.3f, 0.2f)))),
        EditOp.AddText(TextLayer(LayerId(0), "下班", shadow = true)),
      ),
    )
    assertArrayEquals(Renderer.png(renderer.render(doc)), Renderer.png(renderer.render(doc)))
    assertEquals(96, renderer.render(doc).width)
  }
}
