package app.memelib.share

import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
import androidx.room.Room
import androidx.test.core.app.ApplicationProvider
import app.memelib.data.Blobs
import app.memelib.data.MemeDatabase
import app.memelib.data.MemeStore
import app.memelib.model.MediaKind
import app.memelib.model.Op
import app.memelib.model.Sha256
import app.memelib.model.Source
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35])
class ImporterTest {
  private val context = ApplicationProvider.getApplicationContext<android.content.Context>()
  private val root = File(context.cacheDir, "importer-${System.nanoTime()}").also { it.mkdirs() }
  private val db = Room.inMemoryDatabaseBuilder(context, MemeDatabase::class.java).allowMainThreadQueries().build()
  private val blobs = Blobs(root)

  @After
  fun cleanup() {
    db.close()
    root.deleteRecursively()
  }

  private fun png(color: Int, w: Int = 64, h: Int = 48): ByteArray {
    val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).apply { eraseColor(color) }
    return ByteArrayOutputStream().also { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
  }

  private fun setup() = runBlocking { MemeStore.open(db).let { it to Importer(it, blobs) } }

  @Test
  fun aNewPictureIsStoredUnderItsHashWithAThumbnailAndOneAddMeme() = runBlocking {
    val (store, importer) = setup()
    val bytes = png(Color.RED)
    val result = importer.importBytes(bytes, Source.ShareSheet("Chrome")) as ImportResult.Added
    val m = result.meme
    val sha = Sha256.of(bytes)
    assertEquals(sha, m.sha256)
    assertEquals(MediaKind.PNG, m.facts.kind)
    assertEquals(64 to 48, m.facts.width to m.facts.height)
    assertEquals(bytes.size.toLong(), m.facts.bytes)
    assertEquals(Source.ShareSheet("Chrome"), m.facts.source)
    assertTrue("原檔內容就是收進來的位元組", blobs.original(m).readBytes().contentEquals(bytes))
    assertEquals("blobs/${sha.shard}/${sha.hex}.png", blobs.original(m).relativeTo(root).invariantSeparatorsPath)
    assertTrue(blobs.thumb(m).length() > 0)
    assertEquals(listOf(m.id), store.changes().map { it.op.memeId })
    assertTrue(store.changes().single().op is Op.AddMeme)
    assertEquals("寫到一半的 .part 不會留下", 0, root.walkTopDown().count { it.name.endsWith(".part") })
  }

  @Test
  fun theSameBytesAreNeverStoredTwice() = runBlocking {
    val (store, importer) = setup()
    val bytes = png(Color.BLUE)
    val first = (importer.importBytes(bytes, Source.ShareSheet("A")) as ImportResult.Added).meme
    val second = importer.importBytes(bytes.copyOf(), Source.ShareSheet("B"))
    assertTrue(second is ImportResult.Duplicate)
    assertEquals("回的是已存在的那張", first.id, (second as ImportResult.Duplicate).existing.id)
    assertEquals(1, store.changes().size)
    assertEquals(1, root.walkTopDown().count { it.isFile && it.path.contains("blobs") })
    assertEquals(1, store.memes.value.size)
  }

  @Test
  fun differentBytesOfTheSameLookAreDifferentPictures() = runBlocking {
    val (store, importer) = setup()
    importer.importBytes(png(Color.GREEN, 64, 48), Source.Clipboard)
    importer.importBytes(png(Color.GREEN, 65, 48), Source.Clipboard)
    assertEquals(2, store.memes.value.size)
  }

  @Test
  fun aPictureInTheRecycleBinComesBackInsteadOfBeingStoredAgain() = runBlocking {
    val (store, importer) = setup()
    val bytes = png(Color.YELLOW)
    val m = (importer.importBytes(bytes, Source.Clipboard) as ImportResult.Added).meme
    store.record(Op.Delete(m.id))
    assertTrue(store.find(m.id)!!.trashed)
    val again = importer.importBytes(bytes, Source.Clipboard)
    assertTrue(again is ImportResult.Restored)
    assertFalse(store.find(m.id)!!.trashed)
    assertEquals(1, store.memes.value.size)
  }

  @Test
  fun thingsThatAreNotPicturesAreRefusedAndLeaveNothingBehind() = runBlocking {
    val (store, importer) = setup()
    val text = importer.importBytes("hello".toByteArray(), Source.Clipboard)
    assertEquals(ImportResult.Rejected(ImportResult.Reason.NotAnImage), text)
    val truncated = png(Color.RED).copyOf(12)
    assertEquals(ImportResult.Rejected(ImportResult.Reason.Unreadable), importer.importBytes(truncated, Source.Clipboard))
    assertTrue(store.memes.value.isEmpty())
    assertTrue(store.changes().isEmpty())
    assertEquals(0, root.walkTopDown().count { it.isFile })
  }

  @Test
  fun aContentUriIsReadWhileItIsOpenAndCopiedIn() = runBlocking {
    val (store, importer) = setup()
    val uri = Uri.parse("content://media/external/images/1")
    val bytes = png(Color.MAGENTA)
    shadowOf(context.contentResolver).registerInputStream(uri, ByteArrayInputStream(bytes))
    val r = importer.importUri(context.contentResolver, uri, Source.ShareSheet(""))
    assertTrue(r is ImportResult.Added)
    assertTrue(blobs.original((r as ImportResult.Added).meme).readBytes().contentEquals(bytes))
    assertEquals(1, store.memes.value.size)
  }

  @Test
  fun aUriThatCannotBeOpenedIsReportedNotCrashed() = runBlocking {
    val (_, importer) = setup()
    val r = importer.importUri(context.contentResolver, Uri.parse("content://nobody/none"), Source.Clipboard)
    assertEquals(ImportResult.Rejected(ImportResult.Reason.Unreadable), r)
  }
}
