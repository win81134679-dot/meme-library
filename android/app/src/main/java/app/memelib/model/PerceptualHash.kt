package app.memelib.model

import kotlin.math.PI
import kotlin.math.cos

/** DCT perceptual hash: 32×32 luminance, low-frequency 8×8 block without the DC term, each bit is "above the median". */
object PerceptualHash {
  const val SIDE = 32

  fun of(gray: DoubleArray): PHash {
    require(gray.size == SIDE * SIDE)
    val low = DoubleArray(64)
    for (v in 0 until 8) for (u in 0 until 8) {
      var sum = 0.0
      for (y in 0 until SIDE) for (x in 0 until SIDE) {
        sum += gray[y * SIDE + x] * cos((2 * x + 1) * u * PI / (2 * SIDE)) * cos((2 * y + 1) * v * PI / (2 * SIDE))
      }
      low[v * 8 + u] = sum
    }
    val sortedAc = low.drop(1).sorted()
    val median = (sortedAc[sortedAc.size / 2 - 1] + sortedAc[sortedAc.size / 2]) / 2
    var bits = 0L
    for (i in 0 until 64) if (low[i] > median) bits = bits or (1L shl (63 - i))
    return PHash(bits)
  }
}
