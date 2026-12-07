package app.memelib.share

import android.provider.MediaStore
import androidx.test.core.app.ApplicationProvider
import app.memelib.data.Blobs
import app.memelib.model.MediaKind
import app.memelib.model.Meme
import app.memelib.model.OcrText
import app.memelib.model.Sha256
import app.memelib.model.facts
import app.memelib.model.mid
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.File

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class ShareOutTest {
  private val context = ApplicationProvider.getApplicationContext<android.content.Context>()
  private val root = File(context.cacheDir, "shareout-${System.nanoTime()}").also { it.mkdirs() }
  private val blobs = Blobs(root)

  @After
  fun cleanup() {
    root.deleteRecursively()
  }

  private fun meme(n: Int, bytes: ByteArray, kind: MediaKind, onPhone: Boolean): Meme {
    val sha = Sha256.of(bytes)
    if (onPhone) blobs.original(sha, kind).also { it.parentFile!!.mkdirs() }.writeBytes(bytes)
    return Meme(facts(mid(n), sha = sha.hex, kind = kind), "", emptyList(), false, 0, null, null, OcrText.NotRun)
  }

  @Test
  fun savingToTheGalleryWritesEachOriginalUnderTheAppsAlbumAndSkipsWhatIsNotOnThePhone() {
    val png = meme(1, "png bytes".toByteArray(), MediaKind.PNG, onPhone = true)
    val video = meme(2, "mp4 bytes".toByteArray(), MediaKind.MP4, onPhone = true)
    val missing = meme(3, "still on the pc".toByteArray(), MediaKind.GIF, onPhone = false)

    assertEquals(2, ShareOut(context, blobs).saveToGallery(listOf(png, video, missing)))

    val resolver = shadowOf(context.contentResolver)
    val inserts = resolver.insertStatements
    assertEquals(2, inserts.size)
    assertEquals(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, inserts[0].uri)
    assertEquals("Pictures/梗圖庫", inserts[0].contentValues.getAsString(MediaStore.MediaColumns.RELATIVE_PATH))
    assertEquals("image/png", inserts[0].contentValues.getAsString(MediaStore.MediaColumns.MIME_TYPE))
    assertEquals(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, inserts[1].uri)
    assertEquals("Movies/梗圖庫", inserts[1].contentValues.getAsString(MediaStore.MediaColumns.RELATIVE_PATH))
    assertEquals("寫完才讓相簿看到", listOf(1, 1), inserts.map { it.contentValues.getAsInteger(MediaStore.MediaColumns.IS_PENDING) })
    assertEquals(listOf(0, 0), resolver.updateStatements.map { it.contentValues.getAsInteger(MediaStore.MediaColumns.IS_PENDING) })
  }
}
