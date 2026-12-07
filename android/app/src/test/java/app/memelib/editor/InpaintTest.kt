package app.memelib.editor

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs
import kotlin.random.Random

/** The harmonic fill on small synthetic pictures, with the same expectations as the desktop's inpaint tests. */
class InpaintTest {
  private fun argb(r: Int, g: Int, b: Int) = (0xFF shl 24) or (r shl 16) or (g shl 8) or b

  /** Left-to-right red ramp, top-to-bottom blue ramp: a harmonic function, so the fill should give it back almost exactly. */
  private fun gradient(w: Int, h: Int) = IntArray(w * h) { i ->
    val x = i % w
    val y = i / w
    argb(x * 255 / (w - 1), 80, y * 255 / (h - 1))
  }

  private fun box(w: Int, h: Int, x0: Int, y0: Int, x1: Int, y1: Int) = BooleanArray(w * h) { i -> (i % w) in x0 until x1 && (i / w) in y0 until y1 }

  private fun meanError(a: IntArray, b: IntArray, where: BooleanArray): Double {
    var total = 0.0
    var n = 0
    for (i in a.indices) if (where[i]) {
      for (s in intArrayOf(16, 8, 0)) total += abs(((a[i] shr s) and 0xFF) - ((b[i] shr s) and 0xFF))
      n += 3
    }
    return total / n
  }

  @Test
  fun aGradientUnderTextComesBackAlmostExactly() {
    val (w, h) = 120 to 80
    val truth = gradient(w, h)
    val img = truth.copyOf()
    val mask = box(w, h, 20, 10, 100, 30)
    for (i in img.indices) if (mask[i]) img[i] = argb(255, 255, 255)
    val report = Inpaint.fill(img, w, h, mask)
    assertTrue("補了框內加外圈", report.pixels > 80 * 20)
    assertTrue(report.clean)
    val err = meanError(img, truth, mask)
    assertTrue("每色平均差 $err 應小於 1", err < 1.0)
  }

  @Test
  fun pixelsOutsideTheGrownMaskAreUntouched() {
    val (w, h) = 60 to 40
    val truth = gradient(w, h)
    val img = truth.copyOf()
    val mask = box(w, h, 20, 10, 40, 20)
    Inpaint.fill(img, w, h, mask)
    val grown = Inpaint.grow(mask, w, h, Inpaint.growBy(w, h))
    for (i in img.indices) if (!grown[i]) assertEquals(truth[i], img[i])
  }

  @Test
  fun aNoisyPhotoBackgroundIsReportedAsTooBusy() {
    val (w, h) = 80 to 60
    val rnd = Random(7)
    val img = IntArray(w * h) { argb(rnd.nextInt(256), rnd.nextInt(256), rnd.nextInt(256)) }
    val report = Inpaint.fill(img, w, h, box(w, h, 20, 20, 60, 40))
    assertTrue("粗糙度 ${report.ringRoughness}", report.ringRoughness > Inpaint.ROUGH)
    assertFalse(report.clean)
  }

  @Test
  fun everythingMarkedLeavesThePictureAlone() {
    val img = gradient(10, 10)
    val before = img.copyOf()
    assertEquals(0, Inpaint.fill(img, 10, 10, BooleanArray(100) { true }).pixels)
    assertArrayEquals(before, img)
  }

  @Test
  fun aBigPictureIsFilledOnAScaledCopyAndStillMatchesTheGradient() {
    val (w, h) = 600 to 300
    val truth = gradient(w, h)
    val img = truth.copyOf()
    val mask = box(w, h, 100, 50, 500, 120)
    for (i in img.indices) if (mask[i]) img[i] = argb(0, 0, 0)
    val report = Inpaint.fillScaled(img, w, h, mask, maxSide = 150)
    assertTrue(report.clean)
    val err = meanError(img, truth, mask)
    assertTrue("每色平均差 $err 應小於 3", err < 3.0)
    val grown = Inpaint.grow(mask, w, h, Inpaint.growBy(w, h))
    for (i in img.indices) if (!grown[i]) assertEquals(truth[i], img[i])
  }

  @Test
  fun aStrokeMarksPixelsWithinItsRadiusAndARectItsBox() {
    val (w, h) = 100 to 50
    val m = Inpaint.rasterize(EraseMask(strokes = listOf(Stroke(0.1f, listOf(Pt(0.2f, 0.5f), Pt(0.8f, 0.5f))))), w, h)
    assertTrue(m[25 * w + 50])
    assertTrue("半徑 5 px 內", m[29 * w + 50])
    assertFalse(m[33 * w + 50])
    assertTrue("圓頭", m[25 * w + 16])
    assertFalse(m[25 * w + 10])
    val r = Inpaint.rasterize(EraseMask(rects = listOf(NRect(0.1f, 0.2f, 0.3f, 0.4f))), w, h)
    assertEquals(30 * 20, r.count { it })
    assertTrue(r[10 * w + 10])
    assertFalse(r[30 * w + 10])
  }
}
