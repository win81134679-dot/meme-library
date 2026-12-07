package app.memelib.ocr

import androidx.room.Room
import androidx.test.core.app.ApplicationProvider
import app.memelib.data.Blobs
import app.memelib.data.MemeDatabase
import app.memelib.data.MemeStore
import app.memelib.model.OcrLine
import app.memelib.model.OcrRect
import app.memelib.model.OcrText
import app.memelib.model.change
import app.memelib.model.facts
import app.memelib.model.mid
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class OcrTest {
  private val context = ApplicationProvider.getApplicationContext<android.content.Context>()
  private val root = File(context.cacheDir, "ocr-${System.nanoTime()}").also { it.mkdirs() }
  private val db = Room.inMemoryDatabaseBuilder(context, MemeDatabase::class.java).allowMainThreadQueries().build()
  private val blobs = Blobs(root)

  @After
  fun cleanup() {
    db.close()
    root.deleteRecursively()
  }

  private suspend fun storeWith(vararg ns: Int): MemeStore {
    val s = MemeStore.open(db)
    ns.forEachIndexed { i, n ->
      val f = facts(mid(n), sha = "%02x".format(n).repeat(32))
      s.apply(change("pc", i + 1L, i + 1L, f))
      val file = blobs.original(f.sha256, f.kind)
      file.parentFile!!.mkdirs()
      file.writeBytes(byteArrayOf(1))
    }
    return s
  }

  @Test
  fun everyPendingPictureGetsItsLinesStoredAndEmptyResultsAreKeptApart() = runBlocking {
    val store = storeWith(1, 2)
    val engine = OcrEngine { file ->
      if (file.name.startsWith("01")) listOf(OcrLine("準時下班", OcrRect(1f, 2f, 3f, 4f))) else emptyList()
    }
    assertEquals(2, OcrRunner(store, blobs, engine).runPending())
    assertEquals("準時下班", store.find(mid(1))!!.ocr.plain())
    assertEquals(OcrText.Empty, store.find(mid(2))!!.ocr)
    assertEquals("跑過的不再跑", 0, OcrRunner(store, blobs, engine).runPending())
  }

  @Test
  fun aFailureLeavesThatPictureForTheNextPassAndTheRestStillRun() = runBlocking {
    val store = storeWith(1, 2)
    var failFirst = true
    val engine = OcrEngine { file ->
      if (file.name.startsWith("01") && failFirst) error("引擎壞了")
      listOf(OcrLine(file.name.take(2), OcrRect(0f, 0f, 1f, 1f)))
    }
    assertEquals(1, OcrRunner(store, blobs, engine).runPending())
    assertEquals(OcrText.NotRun, store.find(mid(1))!!.ocr)
    assertEquals("02", store.find(mid(2))!!.ocr.plain())
    failFirst = false
    assertEquals(1, OcrRunner(store, blobs, engine).runPending())
    assertEquals("01", store.find(mid(1))!!.ocr.plain())
  }

  @Test
  fun aPictureWhoseFileIsNotOnThePhoneIsSkipped() = runBlocking {
    val store = storeWith(1)
    blobs.original(store.find(mid(1))!!).delete()
    assertEquals(0, OcrRunner(store, blobs) { error("不該被叫到") }.runPending())
    assertEquals(OcrText.NotRun, store.find(mid(1))!!.ocr)
  }

  @Test
  fun rectanglesFromADownsampledBitmapAreScaledBackToOriginalPixels() {
    assertEquals(OcrRect(40f, 80f, 120f, 20f), MlKitOcrEngine.scaleRect(10, 20, 30, 5, 4))
  }
}
