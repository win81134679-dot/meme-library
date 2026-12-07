package app.memelib.data

import androidx.room.Room
import androidx.test.core.app.ApplicationProvider
import app.memelib.model.Applied
import app.memelib.model.Library
import app.memelib.model.Lamport
import app.memelib.model.OcrLine
import app.memelib.model.OcrRect
import app.memelib.model.OcrText
import app.memelib.model.Op
import app.memelib.model.Seq
import app.memelib.model.Time
import app.memelib.model.change
import app.memelib.model.facts
import app.memelib.model.mid
import app.memelib.model.tag
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class MemeStoreTest {
  private val context = ApplicationProvider.getApplicationContext<android.content.Context>()
  private val dbFile: File = File(context.cacheDir, "store-test.db")
  private var db: MemeDatabase = open()

  private fun open() = Room.databaseBuilder(context, MemeDatabase::class.java, dbFile.path).allowMainThreadQueries().build()

  @After
  fun close() {
    db.close()
    context.deleteDatabase(dbFile.path)
  }

  private fun store() = runBlocking { MemeStore.open(db) }

  @Test
  fun storeAgreesWithTheInMemoryModelAndSurvivesReopen() = runBlocking {
    val s = MemeStore.open(db)
    val ref = Library()
    val a = mid(1)
    val b = mid(2)
    val changes = listOf(
      change("pc", 1, 1, facts(a, sha = "11".repeat(32))),
      change("pc", 2, 2, facts(b, sha = "22".repeat(32), addedAt = 1_765_000_000_500)),
      change("phone-1", 1, 3, Op.TagAdd(a, tag("加班"))),
      change("pc", 3, 4, Op.SetNote(a, "電腦寫的")),
      change("phone-1", 2, 4, Op.SetNote(a, "手機寫的")),
      change("pc", 4, 5, Op.Used(a, Time(100))),
      change("pc", 5, 6, Op.Delete(b)),
      change("phone-1", 3, 7, Op.TagAdd(b, tag("墳碑裡"))),
      change("phone-1", 4, 8, Op.SetFavorite(a, true)),
    )
    changes.forEach { assertEquals(Applied.New, s.apply(it)); ref.apply(it) }
    changes.forEach { assertEquals("重放不再套用", Applied.Duplicate, s.apply(it)) }
    assertEquals(setOf(a, b), s.memes.value.map { it.id }.toSet())
    for (id in listOf(a, b)) assertEquals(ref.meme(id), s.find(id))
    assertEquals("手機寫的", s.find(a)!!.note)
    assertEquals(1, s.find(a)!!.useCount)

    db.close()
    db = open()
    val again = MemeStore.open(db)
    for (id in listOf(a, b)) assertEquals("重開後還在", ref.meme(id), again.find(id))
    assertEquals(changes.size, again.changes().size)
  }

  @Test
  fun recordUsesTheNextSeqAndALamportAboveEverythingSeen() = runBlocking {
    val s = MemeStore.open(db)
    val remote = change("pc", 1, 41, facts(mid(1)))
    s.apply(remote)
    val first = s.record(Op.SetNote(mid(1), "a"))
    val second = s.record(Op.SetNote(mid(1), "b"))
    assertEquals(Seq(1), first.seq)
    assertEquals(Seq(2), second.seq)
    assertEquals(Lamport(42), first.lamport)
    assertEquals(Lamport(43), second.lamport)
    assertEquals(s.deviceId, first.device)
    db.close()
    db = open()
    val again = MemeStore.open(db)
    assertEquals("重開後 seq 接著用，不重號", Seq(3), again.record(Op.SetNote(mid(1), "c")).seq)
    assertEquals("c", again.find(mid(1))!!.note)
  }

  @Test
  fun deviceIdIsStableAcrossOpens() = runBlocking {
    val first = MemeStore.open(db).deviceId
    db.close()
    db = open()
    assertEquals(first, MemeStore.open(db).deviceId)
  }

  @Test
  fun ocrIsStoredLocallyAndNotJournaled() = runBlocking {
    val s = MemeStore.open(db)
    s.apply(change("pc", 1, 1, facts(mid(1))))
    assertEquals(OcrText.NotRun, s.find(mid(1))!!.ocr)
    val text = OcrText.Text(listOf(OcrLine("準時下班", OcrRect(1f, 2f, 30f, 10f))))
    s.setOcr(mid(1), text)
    assertEquals(1, s.changes().size)
    db.close()
    db = open()
    assertEquals(text, MemeStore.open(db).find(mid(1))!!.ocr)
  }

  @Test
  fun findBySha() = runBlocking {
    val s = MemeStore.open(db)
    s.apply(change("pc", 1, 1, facts(mid(1), sha = "11".repeat(32))))
    assertEquals(mid(1), s.findBySha(app.memelib.model.Sha256.parse("11".repeat(32)))!!.id)
    assertNull(s.findBySha(app.memelib.model.Sha256.parse("22".repeat(32))))
  }

  @Test
  fun aPulledPageAndItsCursorAreStoredTogetherAndSurviveAReopen() = runBlocking {
    val s = MemeStore.open(db)
    assertEquals(0L, s.cursor("pc"))
    val page = listOf(change("pc", 1, 1, facts(mid(1))), change("pc", 1, 1, facts(mid(1))), change("pc", 2, 2, Op.SetNote(mid(1), "下班")))
    assertEquals(listOf(Applied.New, Applied.Duplicate, Applied.New), s.applyPage(page, "pc", 17))
    assertEquals(17L, s.cursor("pc"))
    assertEquals(0L, s.cursor("other"))
    assertEquals("下班", s.find(mid(1))!!.note)

    db.close()
    db = open()
    val again = MemeStore.open(db)
    assertEquals(17L, again.cursor("pc"))
    assertEquals("下班", again.find(mid(1))!!.note)
  }

  @Test
  fun aPageThatFailsHalfwayLeavesNeitherItsChangesNorItsCursor() = runBlocking {
    val s = MemeStore.open(db)
    s.applyPage(listOf(change("pc", 1, 1, facts(mid(1)))), "pc", 1)
    db.close()
    var failed = false
    try {
      s.applyPage(listOf(change("pc", 2, 2, Op.SetNote(mid(1), "不該留下"))), "pc", 2)
    } catch (_: Exception) {
      failed = true
    }
    assertTrue(failed)
    assertNull("沒寫進去的不出現在畫面上", s.find(mid(1))!!.note.takeIf { it.isNotEmpty() })
    db = open()
    val again = MemeStore.open(db)
    assertEquals(1L, again.cursor("pc"))
    assertEquals("", again.find(mid(1))!!.note)
  }
}
