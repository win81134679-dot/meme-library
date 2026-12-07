package app.memelib.share

import android.content.ContentResolver
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Build
import app.memelib.data.Blobs
import app.memelib.data.MemeStore
import app.memelib.model.Derived
import app.memelib.model.Meme
import app.memelib.model.MemeId
import app.memelib.model.Op
import app.memelib.model.PHash
import app.memelib.model.PerceptualHash
import app.memelib.model.Sha256
import app.memelib.model.Source
import app.memelib.model.Time
import app.memelib.model.sniffKind
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream

sealed interface ImportResult {
  data class Added(val meme: Meme) : ImportResult
  /** Same bytes already in the library; nothing was stored. */
  data class Duplicate(val existing: Meme) : ImportResult
  /** Same bytes were in the recycle bin; they are back on the wall. */
  data class Restored(val meme: Meme) : ImportResult
  data class Rejected(val reason: Reason) : ImportResult

  enum class Reason { NotAnImage, TooLarge, Unreadable }
}

/**
 * Brings one picture into the library. The bytes must already be in memory: a content URI from a share sheet is only
 * readable while the receiving Activity is alive, so callers read first and hand the bytes over.
 */
class Importer(private val store: MemeStore, private val blobs: Blobs) {

  /** [derivedFrom] is set by the editor's "save as new": the same path as a shared picture, plus where it came from. */
  suspend fun importBytes(bytes: ByteArray, source: Source, derivedFrom: Derived? = null): ImportResult = withContext(Dispatchers.Default) {
    val kind = sniffKind(bytes) ?: return@withContext ImportResult.Rejected(ImportResult.Reason.NotAnImage)
    val sha = Sha256.of(bytes)
    store.findBySha(sha)?.let { existing ->
      if (!existing.trashed) return@withContext ImportResult.Duplicate(existing)
      store.record(Op.Restore(existing.id))
      return@withContext ImportResult.Restored(store.find(existing.id)!!)
    }
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) {
      return@withContext ImportResult.Rejected(ImportResult.Reason.Unreadable)
    }
    val preview = decodeSampled(bytes, 320) ?: return@withContext ImportResult.Rejected(ImportResult.Reason.Unreadable)
    blobs.writeAtomically(blobs.original(sha, kind), bytes)
    blobs.writeAtomically(blobs.thumb(sha), encodeThumb(preview, 320))
    val phash = hash(preview)
    preview.recycle()
    val id = MemeId.generate()
    store.record(
      Op.AddMeme(
        id = id, sha256 = sha, phash = phash, kind = kind, width = bounds.outWidth, height = bounds.outHeight,
        bytes = bytes.size.toLong(), addedAt = Time(System.currentTimeMillis()), source = source, derivedFrom = derivedFrom,
      ),
    )
    ImportResult.Added(store.find(id)!!)
  }

  suspend fun importUri(resolver: ContentResolver, uri: Uri, source: Source): ImportResult = withContext(Dispatchers.IO) {
    val bytes = try {
      resolver.openInputStream(uri)?.use { readLimited(it, MAX_BYTES) }
    } catch (e: kotlinx.coroutines.CancellationException) {
      throw e
    } catch (_: Exception) {
      // A provider may fail with IOException, SecurityException, IllegalArgumentException...; all mean "cannot read it".
      null
    } ?: return@withContext ImportResult.Rejected(ImportResult.Reason.Unreadable)
    if (bytes.size > MAX_BYTES) return@withContext ImportResult.Rejected(ImportResult.Reason.TooLarge)
    importBytes(bytes, source)
  }

  private fun readLimited(input: java.io.InputStream, limit: Int): ByteArray {
    val out = ByteArrayOutputStream()
    val buf = ByteArray(64 * 1024)
    while (true) {
      val n = input.read(buf)
      if (n < 0) break
      out.write(buf, 0, n)
      if (out.size() > limit) return ByteArray(limit + 1)
    }
    return out.toByteArray()
  }

  companion object {
    const val MAX_BYTES = 64 * 1024 * 1024

    fun decodeSampled(bytes: ByteArray, longEdge: Int): Bitmap? {
      val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
      BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
      var sample = 1
      while (maxOf(bounds.outWidth, bounds.outHeight) / (sample * 2) >= longEdge) sample *= 2
      return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = sample })
    }

    fun encodeThumb(source: Bitmap, longEdge: Int): ByteArray {
      val scale = longEdge.toFloat() / maxOf(source.width, source.height)
      val bmp = if (scale < 1f) {
        Bitmap.createScaledBitmap(source, (source.width * scale).toInt().coerceAtLeast(1), (source.height * scale).toInt().coerceAtLeast(1), true)
      } else {
        source
      }
      val out = ByteArrayOutputStream()
      @Suppress("DEPRECATION")
      val format = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) Bitmap.CompressFormat.WEBP_LOSSY else Bitmap.CompressFormat.WEBP
      bmp.compress(format, 80, out)
      if (bmp !== source) bmp.recycle()
      return out.toByteArray()
    }

    fun hash(bitmap: Bitmap): PHash {
      val small = Bitmap.createScaledBitmap(bitmap, PerceptualHash.SIDE, PerceptualHash.SIDE, true)
      val gray = DoubleArray(PerceptualHash.SIDE * PerceptualHash.SIDE)
      for (y in 0 until PerceptualHash.SIDE) for (x in 0 until PerceptualHash.SIDE) {
        val p = small.getPixel(x, y)
        val a = (p ushr 24) / 255.0
        // Transparent pixels count as white, so a sticker and the same sticker on white hash alike.
        fun mix(c: Int) = c * a + 255 * (1 - a)
        gray[y * PerceptualHash.SIDE + x] =
          0.299 * mix((p shr 16) and 0xFF) + 0.587 * mix((p shr 8) and 0xFF) + 0.114 * mix(p and 0xFF)
      }
      if (small !== bitmap) small.recycle()
      return PerceptualHash.of(gray)
    }
  }
}
