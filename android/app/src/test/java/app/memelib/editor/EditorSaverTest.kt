package app.memelib.editor

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Shader
import androidx.room.Room
import androidx.test.core.app.ApplicationProvider
import app.memelib.data.Blobs
import app.memelib.data.MemeDatabase
import app.memelib.data.MemeStore
import app.memelib.model.Meme
import app.memelib.model.Op
import app.memelib.model.Sha256
import app.memelib.model.Source
import app.memelib.model.tag
import app.memelib.share.ImportResult
import app.memelib.share.Importer
import app.memelib.sync.DirectClient
import app.memelib.sync.DirectSync
import app.memelib.sync.FakePc
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/** "另存新圖" end to end: the library gains one picture that points back at its source, and the next sync carries it. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35])
class EditorSaverTest {
  private val context = ApplicationProvider.getApplicationContext<android.content.Context>()
  private val root = File(context.cacheDir, "saver-${System.nanoTime()}").also { it.mkdirs() }
  private val db = Room.inMemoryDatabaseBuilder(context, MemeDatabase::class.java).allowMainThreadQueries().build()
  private val blobs = Blobs(root)
  private val store = runBlocking { MemeStore.open(db) }
  private val importer = Importer(store, blobs)
  private val renderer = Renderer(FontBook(context.assets)) { id -> store.find(id)?.let { blobs.original(it) }?.takeIf { it.isFile }?.readBytes() }
  private val saver = EditorSaver(store, importer, renderer)

  @After
  fun cleanup() {
    db.close()
    root.deleteRecursively()
  }

  /** A gradient "meme" with a white caption bar, drawn by code. */
  private fun picture(top: Int, bottom: Int): ByteArray {
    val bmp = Bitmap.createBitmap(320, 200, Bitmap.Config.ARGB_8888)
    val c = Canvas(bmp)
    c.drawRect(0f, 0f, 320f, 200f, Paint().apply { shader = LinearGradient(0f, 0f, 0f, 200f, top, bottom, Shader.TileMode.CLAMP) })
    c.drawRect(60f, 20f, 260f, 50f, Paint().apply { color = Color.WHITE })
    return Renderer.png(bmp)
  }

  private fun add(bytes: ByteArray): Meme = runBlocking { (importer.importBytes(bytes, Source.ShareSheet("LINE")) as ImportResult.Added).meme }

  @Test
  fun savingAddsOneNewPictureThatPointsBackAtItsSourceAndLeavesTheOriginalAlone() = runBlocking {
    val original = add(picture(Color.rgb(255, 143, 163), Color.rgb(200, 59, 94)))
    val originalBytes = blobs.original(original).readBytes()
    val doc = EditorState.open(Base.Single(original.id))
      .startText().updateDraft { it.copy(text = "我已經下班了", color = Rgba.parse("#FFD60A"), pos = Pt(0.5f, 0.85f)) }.finishTyping()
      .startCrop().setAspect(Aspect.SQUARE, 320, 200).finishCrop()
      .startErase().toggleRect(NRect(0.18f, 0.1f, 0.64f, 0.15f)).finishErase()
      .session.doc()

    val saved = saver.save(doc, listOf(tag("上班")))

    val visible = store.memes.value.filter { !it.trashed }
    assertEquals(2, visible.size)
    assertEquals("新圖排在最前面", saved.id, visible.first().id)
    assertEquals(Source.Editor, saved.facts.source)
    val derived = saved.facts.derivedFrom!!
    assertEquals(original.id, derived.from)
    assertEquals(doc, EditDoc.parse(derived.editDoc.json))
    assertEquals("1:1 裁切後是正方形", saved.facts.width, saved.facts.height)
    assertEquals(200, saved.facts.width)
    assertArrayEquals("原圖一個位元組都沒變", originalBytes, blobs.original(original).readBytes())
    assertEquals(Sha256.of(blobs.original(saved).readBytes()), saved.sha256)
    assertTrue("有縮圖", blobs.thumb(saved).isFile)
    assertEquals(listOf(tag("上班")), saved.tags)
    val add = store.changes().map { it.op }.filterIsInstance<Op.AddMeme>().single { it.id == saved.id }
    assertEquals(derived, add.derivedFrom)
  }

  @Test
  fun savingTheSameResultTwiceKeepsOnePicture() = runBlocking {
    val original = add(picture(Color.BLUE, Color.CYAN))
    val doc = EditorState.open(Base.Single(original.id)).startText().updateDraft { it.copy(text = "好喔") }.finishTyping().session.doc()
    val first = saver.save(doc)
    val second = saver.save(doc)
    assertEquals(first.id, second.id)
    assertEquals(2, store.memes.value.size)
  }

  @Test
  fun aCollageSavesWithItsFirstCellAsTheSource() = runBlocking {
    val a = add(picture(Color.RED, Color.YELLOW))
    val b = add(picture(Color.GREEN, Color.BLUE))
    val doc = EditorState.open(Base.Single(a.id)).startCollage().putInCell(b.id).finishCollage().session.doc()
    val saved = saver.save(doc)
    assertEquals(a.id, saved.facts.derivedFrom!!.from)
    assertEquals(1080, saved.facts.width)
    assertEquals(listOf(a.id, b.id), EditDoc.parse(saved.facts.derivedFrom!!.editDoc.json).base.memes)
  }

  @Test
  fun reopeningASavedVersionResumesItsHistoryWhenTheSourceIsHere() = runBlocking {
    val original = add(picture(Color.MAGENTA, Color.BLACK))
    val doc = EditorState.open(Base.Single(original.id)).startText().updateDraft { it.copy(text = "下班") }.finishTyping().session.doc()
    val saved = saver.save(doc)

    val resumed = EditorSaver.start(saved, store::find) { blobs.original(it).isFile }
    assertEquals(doc, resumed.session.doc())
    assertEquals(false, resumed.dirty)

    blobs.original(original).delete()
    val fresh = EditorSaver.start(saved, store::find) { blobs.original(it).isFile }
    assertEquals("來源原圖不在：從這張本身開始", Base.Single(saved.id), fresh.session.base)
    assertTrue(fresh.session.all.isEmpty())
  }

  @Test
  fun theNextDirectSyncCarriesTheNewPictureAndItsFileToTheComputer() = runBlocking {
    val original = add(picture(Color.rgb(127, 214, 164), Color.rgb(46, 155, 107)))
    val doc = EditorState.open(Base.Single(original.id)).startText().updateDraft { it.copy(text = "準時下班") }.finishTyping().session.doc()
    val saved = saver.save(doc)
    FakePc(phone = store.deviceId).use { pc ->
      DirectSync(store, blobs).run(DirectClient(pc.addr).peer(pc.token))
      val got = pc.journal.map { it.op }.filterIsInstance<Op.AddMeme>().single { it.id == saved.id }
      assertEquals(saved.facts.derivedFrom, got.derivedFrom)
      assertArrayEquals("電腦收到新圖的原檔", blobs.original(saved).readBytes(), pc.blobs[saved.sha256])
      assertNotEquals(original.sha256, saved.sha256)
    }
  }
}
