package app.memelib.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.sin

class PerceptualHashTest {
  private fun image(f: (Int, Int) -> Double) = DoubleArray(1024) { f(it % 32, it / 32) }

  private val stripes = image { x, y -> 128 + 100 * sin(x / 3.0) * sin(y / 5.0) }

  @Test
  fun sameImageSameHash() = assertEquals(PerceptualHash.of(stripes), PerceptualHash.of(stripes.copyOf()))

  @Test
  fun brightnessAndContrastDoNotMoveTheHash() {
    val brighter = DoubleArray(1024) { stripes[it] * 0.8 + 30 }
    assertTrue(PerceptualHash.of(stripes).distance(PerceptualHash.of(brighter)) <= 2)
  }

  @Test
  fun differentPicturesAreFarApart() {
    val other = image { x, y -> 128 + 100 * sin(y / 2.0 + 1) * sin(x / 7.0 + 2) }
    assertTrue(PerceptualHash.of(stripes).distance(PerceptualHash.of(other)) >= 16)
  }
}
