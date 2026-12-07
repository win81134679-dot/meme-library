package app.memelib.editor

import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * "Remove the original text" without a model: harmonic fill (Laplace with the colours around the mask as boundary), sped up
 * with an image pyramid. A port of the desktop's `render\inpaint.rs`; see that file for the reasoning. Pixels are ARGB ints.
 */
object Inpaint {
  /** Above this roughness of the ring around the mask the fill is a visible smear (gradient ≈ 0, noise > 20). */
  const val ROUGH = 4f

  data class Report(val pixels: Int, val ringRoughness: Float) {
    val clean get() = ringRoughness < ROUGH
  }

  /** Pixel centres inside a rect, or within a stroke's radius (plus half a pixel, like an anti-aliased mask's coverage > 0). */
  fun rasterize(mask: EraseMask, w: Int, h: Int): BooleanArray {
    val out = BooleanArray(w * h)
    for (r in mask.rects) {
      val x0 = (r.x * w).roundToInt().coerceIn(0, w)
      val y0 = (r.y * h).roundToInt().coerceIn(0, h)
      val x1 = ((r.x + r.w) * w).roundToInt().coerceIn(0, w)
      val y1 = ((r.y + r.h) * h).roundToInt().coerceIn(0, h)
      for (y in y0 until y1) for (x in x0 until x1) out[y * w + x] = true
    }
    val short = min(w, h).toFloat()
    for (s in mask.strokes) {
      val radius = max(s.radius * short, 0.5f) + 0.5f
      val pts = s.points.map { it.x * w to it.y * h }
      val segments = if (pts.size == 1) listOf(pts[0] to pts[0]) else pts.zipWithNext()
      for ((a, b) in segments) {
        val minX = floor(min(a.first, b.first) - radius).toInt().coerceAtLeast(0)
        val maxX = ceil(max(a.first, b.first) + radius).toInt().coerceAtMost(w - 1)
        val minY = floor(min(a.second, b.second) - radius).toInt().coerceAtLeast(0)
        val maxY = ceil(max(a.second, b.second) + radius).toInt().coerceAtMost(h - 1)
        for (y in minY..maxY) for (x in minX..maxX) {
          if (distanceToSegment(x + 0.5f, y + 0.5f, a, b) <= radius) out[y * w + x] = true
        }
      }
    }
    return out
  }

  private fun distanceToSegment(px: Float, py: Float, a: Pair<Float, Float>, b: Pair<Float, Float>): Float {
    val dx = b.first - a.first
    val dy = b.second - a.second
    val len2 = dx * dx + dy * dy
    val t = if (len2 == 0f) 0f else (((px - a.first) * dx + (py - a.second) * dy) / len2).coerceIn(0f, 1f)
    return hypot(px - (a.first + t * dx), py - (a.second + t * dy))
  }

  /** Square dilation by [g] pixels (Chebyshev), two passes with prefix sums. */
  fun grow(mask: BooleanArray, w: Int, h: Int, g: Int): BooleanArray {
    fun pass(src: BooleanArray, horizontal: Boolean): BooleanArray {
      val outer = if (horizontal) h else w
      val inner = if (horizontal) w else h
      val out = BooleanArray(src.size)
      val prefix = IntArray(inner + 1)
      for (o in 0 until outer) {
        for (i in 0 until inner) prefix[i + 1] = prefix[i] + if (src[if (horizontal) o * w + i else i * w + o]) 1 else 0
        for (i in 0 until inner) {
          val lo = max(i - g, 0)
          val hi = min(i + g + 1, inner)
          out[if (horizontal) o * w + i else i * w + o] = prefix[hi] > prefix[lo]
        }
      }
      return out
    }
    return pass(pass(mask, true), false)
  }

  /** 0.4% of the short side, at least 2: takes in the anti-aliased edge and outline of the text being removed. */
  fun growBy(w: Int, h: Int): Int = max((min(w, h) * 0.004f).roundToInt(), 2)

  private class Level(val w: Int, val h: Int, val px: FloatArray, val known: BooleanArray) {
    fun down(): Level {
      val nw = (w + 1) / 2
      val nh = (h + 1) / 2
      val npx = FloatArray(nw * nh * 4)
      val nknown = BooleanArray(nw * nh)
      for (y in 0 until nh) for (x in 0 until nw) {
        var n = 0
        val sum = FloatArray(4)
        for ((dx, dy) in QUAD) {
          val sx = 2 * x + dx
          val sy = 2 * y + dy
          if (sx < w && sy < h && known[sy * w + sx]) {
            val j = (sy * w + sx) * 4
            for (c in 0 until 4) sum[c] += px[j + c]
            n++
          }
        }
        if (n > 0) {
          val j = (y * nw + x) * 4
          for (c in 0 until 4) npx[j + c] = sum[c] / n
          nknown[y * nw + x] = true
        }
      }
      return Level(nw, nh, npx, nknown)
    }

    /** SOR over the unknown pixels in a fixed order, so the result is reproducible. */
    fun relax(iterations: Int) {
      val unknown = (0 until w * h).filter { !known[it] }.toIntArray()
      repeat(iterations) {
        for (i in unknown) {
          val x = i % w
          val y = i / w
          var n = 0
          var s0 = 0f; var s1 = 0f; var s2 = 0f; var s3 = 0f
          fun add(j: Int) {
            val k = j * 4
            s0 += px[k]; s1 += px[k + 1]; s2 += px[k + 2]; s3 += px[k + 3]
            n++
          }
          if (x > 0) add(i - 1)
          if (x + 1 < w) add(i + 1)
          if (y > 0) add(i - w)
          if (y + 1 < h) add(i + w)
          val k = i * 4
          px[k] += OMEGA * (s0 / n - px[k])
          px[k + 1] += OMEGA * (s1 / n - px[k + 1])
          px[k + 2] += OMEGA * (s2 / n - px[k + 2])
          px[k + 3] += OMEGA * (s3 / n - px[k + 3])
        }
      }
    }
  }

  private val QUAD = listOf(0 to 0, 1 to 0, 0 to 1, 1 to 1)
  private const val OMEGA = 1.6f

  /** Fills the marked pixels of [argb] in place. Everything unknown means no boundary to take colours from: nothing happens. */
  fun fill(argb: IntArray, w: Int, h: Int, marked: BooleanArray): Report {
    val unknown = grow(marked, w, h, growBy(w, h))
    val count = unknown.count { it }
    val rough = roughness(argb, unknown, w, h)
    if (count == 0 || count == unknown.size) return Report(0, rough)
    val solved = solve(argb, w, h, unknown)
    for (i in unknown.indices) if (unknown[i]) argb[i] = pack(solved, i)
    return Report(count, rough)
  }

  /**
   * Large pictures are filled on a copy scaled down to [maxSide] and the result scaled back into the marked pixels only:
   * the fill is smooth by construction, so the full resolution adds time and no detail.
   */
  fun fillScaled(argb: IntArray, w: Int, h: Int, marked: BooleanArray, maxSide: Int = 2048): Report {
    val k = ceil(max(w, h).toFloat() / maxSide).toInt()
    if (k <= 1) return fill(argb, w, h, marked)
    val unknown = grow(marked, w, h, growBy(w, h))
    val count = unknown.count { it }
    if (count == 0 || count == unknown.size) return Report(0, roughness(argb, unknown, w, h))
    val sw = (w + k - 1) / k
    val sh = (h + k - 1) / k
    val small = IntArray(sw * sh)
    val smallUnknown = BooleanArray(sw * sh)
    for (y in 0 until sh) for (x in 0 until sw) {
      var n = 0
      var a = 0; var r = 0; var g = 0; var b = 0
      var anyUnknown = false
      for (yy in y * k until min((y + 1) * k, h)) for (xx in x * k until min((x + 1) * k, w)) {
        val i = yy * w + xx
        if (unknown[i]) { anyUnknown = true; continue }
        val p = argb[i]
        a += p ushr 24; r += (p shr 16) and 0xFF; g += (p shr 8) and 0xFF; b += p and 0xFF
        n++
      }
      smallUnknown[y * sw + x] = anyUnknown
      small[y * sw + x] = if (n == 0) 0 else ((a / n) shl 24) or ((r / n) shl 16) or ((g / n) shl 8) or (b / n)
    }
    val rough = roughness(small, smallUnknown, sw, sh)
    if (smallUnknown.all { it }) return Report(0, rough)
    val solved = solve(small, sw, sh, smallUnknown)
    for (y in 0 until h) for (x in 0 until w) {
      val i = y * w + x
      if (!unknown[i]) continue
      val fx = ((x + 0.5f) / k - 0.5f).coerceIn(0f, sw - 1f)
      val fy = ((y + 0.5f) / k - 0.5f).coerceIn(0f, sh - 1f)
      val x0 = fx.toInt(); val y0 = fy.toInt()
      val x1 = min(x0 + 1, sw - 1); val y1 = min(y0 + 1, sh - 1)
      val tx = fx - x0; val ty = fy - y0
      var out = 0
      for (c in 0 until 4) {
        val top = solved[(y0 * sw + x0) * 4 + c] * (1 - tx) + solved[(y0 * sw + x1) * 4 + c] * tx
        val bottom = solved[(y1 * sw + x0) * 4 + c] * (1 - tx) + solved[(y1 * sw + x1) * 4 + c] * tx
        out = out or (channel(top * (1 - ty) + bottom * ty) shl SHIFT[c])
      }
      argb[i] = out
    }
    return Report(count, rough)
  }

  /** Channels in [px] are stored r, g, b, a (as on the desktop). */
  private val SHIFT = intArrayOf(16, 8, 0, 24)

  private fun channel(v: Float) = v.roundToInt().coerceIn(0, 255)

  private fun pack(px: FloatArray, i: Int): Int {
    val k = i * 4
    return (channel(px[k + 3]) shl 24) or (channel(px[k]) shl 16) or (channel(px[k + 1]) shl 8) or channel(px[k + 2])
  }

  private fun solve(argb: IntArray, w: Int, h: Int, unknown: BooleanArray): FloatArray {
    val px = FloatArray(w * h * 4)
    for (i in argb.indices) {
      val p = argb[i]
      px[i * 4] = ((p shr 16) and 0xFF).toFloat()
      px[i * 4 + 1] = ((p shr 8) and 0xFF).toFloat()
      px[i * 4 + 2] = (p and 0xFF).toFloat()
      px[i * 4 + 3] = (p ushr 24).toFloat()
    }
    val levels = mutableListOf(Level(w, h, px, BooleanArray(unknown.size) { !unknown[it] }))
    while (max(levels.last().w, levels.last().h) > 8) levels += levels.last().down()

    val coarsest = levels.last()
    val mean = FloatArray(4)
    var n = 0
    for (i in coarsest.known.indices) if (coarsest.known[i]) {
      for (c in 0 until 4) mean[c] += coarsest.px[i * 4 + c]
      n++
    }
    for (c in 0 until 4) mean[c] /= n
    for (i in coarsest.known.indices) if (!coarsest.known[i]) for (c in 0 until 4) coarsest.px[i * 4 + c] = mean[c]
    coarsest.relax(200)

    for (li in levels.size - 2 downTo 0) {
      val fine = levels[li]
      val coarse = levels[li + 1]
      for (y in 0 until fine.h) for (x in 0 until fine.w) {
        val j = y * fine.w + x
        if (!fine.known[j]) {
          val s = ((y / 2) * coarse.w + x / 2) * 4
          for (c in 0 until 4) fine.px[j * 4 + c] = coarse.px[s + c]
        }
      }
      fine.relax(40)
    }
    return levels[0].px
  }

  /** Known pixels within 3 px outside the mask: mean |luma − mean of known neighbours|. */
  fun roughness(argb: IntArray, unknown: BooleanArray, w: Int, h: Int): Float {
    val ring = grow(unknown, w, h, 3)
    val luma = FloatArray(argb.size) {
      val p = argb[it]
      0.299f * ((p shr 16) and 0xFF) + 0.587f * ((p shr 8) and 0xFF) + 0.114f * (p and 0xFF)
    }
    var total = 0.0
    var count = 0
    for (y in 0 until h) for (x in 0 until w) {
      val i = y * w + x
      if (!ring[i] || unknown[i]) continue
      var sum = 0f
      var n = 0
      if (x > 0 && !unknown[i - 1]) { sum += luma[i - 1]; n++ }
      if (x + 1 < w && !unknown[i + 1]) { sum += luma[i + 1]; n++ }
      if (y > 0 && !unknown[i - w]) { sum += luma[i - w]; n++ }
      if (y + 1 < h && !unknown[i + w]) { sum += luma[i + w]; n++ }
      if (n > 0) {
        total += abs(luma[i] - sum / n)
        count++
      }
    }
    return if (count == 0) 0f else (total / count).toFloat()
  }
}
