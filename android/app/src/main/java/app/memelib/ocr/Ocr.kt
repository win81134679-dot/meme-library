package app.memelib.ocr

import android.graphics.BitmapFactory
import app.memelib.data.Blobs
import app.memelib.data.MemeStore
import app.memelib.model.Meme
import app.memelib.model.OcrLine
import app.memelib.model.OcrRect
import app.memelib.model.OcrText
import com.google.android.gms.tasks.Task
import com.google.mlkit.vision.common.InputImage
import com.google.mlkit.vision.text.TextRecognition
import com.google.mlkit.vision.text.chinese.ChineseTextRecognizerOptions
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import java.io.File
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

/** Text lines found in one image file, positions in the original image's pixels. */
fun interface OcrEngine {
  suspend fun recognize(file: File): List<OcrLine>
}

/** ML Kit Text Recognition v2, Chinese model bundled in the APK (works offline, no Play services model download). */
class MlKitOcrEngine : OcrEngine {
  private val recognizer by lazy { TextRecognition.getClient(ChineseTextRecognizerOptions.Builder().build()) }

  override suspend fun recognize(file: File): List<OcrLine> = withContext(Dispatchers.Default) {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(file.path, bounds)
    var sample = 1
    while (maxOf(bounds.outWidth, bounds.outHeight) / (sample * 2) >= MAX_EDGE) sample *= 2
    val bitmap = BitmapFactory.decodeFile(file.path, BitmapFactory.Options().apply { inSampleSize = sample })
      ?: return@withContext emptyList()
    try {
      val result = recognizer.process(InputImage.fromBitmap(bitmap, 0)).await()
      result.textBlocks.flatMap { it.lines }.mapNotNull { line ->
        val box = line.boundingBox ?: return@mapNotNull null
        val text = line.text.trim()
        if (text.isEmpty()) null else OcrLine(text, scaleRect(box.left, box.top, box.width(), box.height(), sample))
      }
    } finally {
      bitmap.recycle()
    }
  }

  companion object {
    private const val MAX_EDGE = 2048

    /** Boxes come back in the sampled bitmap's pixels; the library stores original-image pixels. */
    fun scaleRect(x: Int, y: Int, w: Int, h: Int, sample: Int) =
      OcrRect(x.toFloat() * sample, y.toFloat() * sample, w.toFloat() * sample, h.toFloat() * sample)
  }
}

private suspend fun <T> Task<T>.await(): T = suspendCancellableCoroutine { cont ->
  addOnSuccessListener { cont.resume(it) }
  addOnFailureListener { cont.resumeWithException(it) }
  addOnCanceledListener { cont.cancel() }
}

/** Runs the engine over pictures whose OCR has not run yet, one at a time, and stores each result locally. */
class OcrRunner(private val store: MemeStore, private val blobs: Blobs, private val engine: OcrEngine) {
  suspend fun runPending(): Int {
    var done = 0
    for (m in store.memes.value.filter { it.ocr == OcrText.NotRun && !it.trashed && it.facts.kind.mime.startsWith("image/") }) {
      if (runOne(m)) done++
    }
    return done
  }

  suspend fun runOne(m: Meme): Boolean {
    val file = blobs.original(m)
    if (!file.isFile) return false
    return try {
      store.setOcr(m.id, OcrText.fromLines(engine.recognize(file)))
      true
    } catch (e: CancellationException) {
      throw e
    } catch (_: Exception) {
      // Left as NotRun so the next pass retries; one unreadable image must not stop the queue.
      false
    }
  }
}
