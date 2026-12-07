package app.memelib.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The conflict rules from docs/資料形狀.md, the same cases the desktop's model tests pin. */
class ApplyRulesTest {
  @Test
  fun replayingTheSameChangeChangesNothing() {
    val (lib, id) = libWithMeme()
    val used = change("phone-1", 1, 5, Op.Used(id, Time(100)))
    val tagged = change("phone-1", 2, 6, Op.TagAdd(id, tag("加班")))
    lib.apply(used)
    lib.apply(tagged)
    val before = lib.meme(id)!!
    assertEquals(1, before.useCount)
    assertEquals(Applied.Duplicate, lib.apply(used))
    assertEquals(Applied.Duplicate, lib.apply(tagged))
    assertEquals("重放不能讓使用次數或任何欄位再變", before, lib.meme(id))
  }

  @Test
  fun smallerLamportNeverOverwritesLarger() {
    val (lib, id) = libWithMeme()
    lib.apply(change("pc", 2, 9, Op.SetNote(id, "新的")))
    lib.apply(change("phone-1", 1, 3, Op.SetNote(id, "舊的")))
    assertEquals("新的", lib.meme(id)!!.note)

    lib.apply(change("pc", 3, 10, Op.TagRemove(id, tag("加班"))))
    lib.apply(change("phone-1", 2, 4, Op.TagAdd(id, tag("加班"))))
    assertTrue("晚到的舊 TagAdd 不能讓移除過的標籤回來", lib.meme(id)!!.tags.isEmpty())

    lib.apply(change("pc", 4, 11, Op.SetFavorite(id, true)))
    lib.apply(change("phone-1", 3, 5, Op.SetFavorite(id, false)))
    assertTrue(lib.meme(id)!!.favorite)
  }

  @Test
  fun equalLamportIsDecidedByDeviceId() {
    val id = mid(7)
    val add = change("aaa", 1, 1, facts(id))
    val fromA = change("aaa", 2, 5, Op.SetNote(id, "aaa 寫的"))
    val fromB = change("bbb", 1, 5, Op.SetNote(id, "bbb 寫的"))
    for (order in listOf(listOf(fromA, fromB), listOf(fromB, fromA))) {
      val lib = Library()
      lib.apply(add)
      order.forEach(lib::apply)
      assertEquals("字串大的裝置贏，與到達順序無關", "bbb 寫的", lib.meme(id)!!.note)
    }
  }

  @Test
  fun tagAddedAfterDeleteIsHiddenUntilRestore() {
    val (lib, id) = libWithMeme()
    lib.apply(change("pc", 2, 2, Op.Delete(id)))
    lib.apply(change("phone-1", 1, 3, Op.TagAdd(id, tag("加班"))))
    assertTrue(lib.visible().isEmpty())
    assertEquals(1, lib.trash().size)
    assertNotNull(lib.meme(id)!!.deletedAt)

    lib.apply(change("pc", 3, 4, Op.Restore(id)))
    val back = lib.visible()
    assertEquals("還原後回到圖牆", 1, back.size)
    assertTrue("墳碑期間存下的標籤還原後看得到", tag("加班") in back[0].tags)
    assertTrue(lib.trash().isEmpty())
  }

  @Test
  fun deleteRecordsTheTimeOfTheChange() {
    val (lib, id) = libWithMeme()
    val del = change("pc", 2, 2, Op.Delete(id))
    lib.apply(del)
    assertEquals(del.at, lib.meme(id)!!.deletedAt)
  }

  @Test
  fun restoreOlderThanDeleteDoesNotUndelete() {
    val (lib, id) = libWithMeme()
    lib.apply(change("pc", 2, 8, Op.Delete(id)))
    lib.apply(change("phone-1", 1, 3, Op.Restore(id)))
    assertTrue(lib.visible().isEmpty())
  }

  @Test
  fun usedAccumulatesAcrossDevicesAndKeepsTheLatestTime() {
    val (lib, id) = libWithMeme()
    lib.apply(change("pc", 2, 2, Op.Used(id, Time(300))))
    lib.apply(change("phone-1", 1, 2, Op.Used(id, Time(200))))
    val m = lib.meme(id)!!
    assertEquals(2, m.useCount)
    assertEquals(Time(300), m.lastUsedAt)
  }

  @Test
  fun opsThatArriveBeforeAddMemeAreKept() {
    val id = mid(9)
    val lib = Library()
    lib.apply(change("phone-1", 1, 2, Op.TagAdd(id, tag("早到"))))
    assertNull("還沒收到 AddMeme 的圖不顯示", lib.meme(id))
    lib.apply(change("pc", 1, 1, facts(id)))
    assertTrue(tag("早到") in lib.meme(id)!!.tags)
  }

  @Test
  fun twoAddMemesForOneIdKeepTheSmallerStampOnEveryDevice() {
    val id = mid(5)
    val first = change("aaa", 1, 1, facts(id, sha = "11".repeat(32)))
    val second = change("bbb", 1, 1, facts(id, sha = "22".repeat(32)))
    for (order in listOf(listOf(first, second), listOf(second, first))) {
      val lib = Library()
      order.forEach(lib::apply)
      assertEquals("11".repeat(32), lib.meme(id)!!.sha256.hex)
    }
  }

  @Test
  fun anyArrivalOrderGivesTheSameLibrary() {
    val id = mid(3)
    val changes = listOf(
      change("pc", 1, 1, facts(id)),
      change("pc", 2, 4, Op.SetNote(id, "pc 的備註")),
      change("phone-1", 1, 4, Op.SetNote(id, "手機的備註")),
      change("phone-1", 2, 5, Op.TagAdd(id, tag("上班"))),
      change("pc", 3, 6, Op.TagRemove(id, tag("上班"))),
      change("pc", 4, 7, Op.TagAdd(id, tag("週五"))),
      change("phone-1", 3, 8, Op.SetFavorite(id, true)),
      change("pc", 5, 9, Op.Used(id, Time(50))),
      change("phone-1", 4, 9, Op.Used(id, Time(60))),
      change("pc", 6, 10, Op.Delete(id)),
      change("phone-1", 5, 11, Op.Restore(id)),
    )
    val expected = Library().also { l -> changes.forEach(l::apply) }.meme(id)
    val rng = java.util.Random(7)
    repeat(40) {
      val shuffled = changes.shuffled(rng)
      val lib = Library().also { l -> shuffled.forEach(l::apply) }
      assertEquals("順序 ${shuffled.map { "${it.device}${it.seq.value}" }}", expected, lib.meme(id))
    }
    assertEquals("手機的備註", expected!!.note)
    assertEquals(listOf(tag("週五")), expected.tags)
    assertEquals(2, expected.useCount)
    assertNull(expected.deletedAt)
  }

  @Test
  fun ocrIsLocalAndThreeState() {
    val (lib, id) = libWithMeme()
    assertEquals(OcrText.NotRun, lib.meme(id)!!.ocr)
    lib.setOcr(id, OcrText.fromLines(emptyList()))
    assertEquals("跑了沒字跟還沒跑分得出來", OcrText.Empty, lib.meme(id)!!.ocr)
    lib.setOcr(id, OcrText.fromLines(listOf(OcrLine("準時下班", OcrRect(1f, 2f, 30f, 10f)))))
    assertEquals("準時下班", lib.meme(id)!!.ocr.plain())
  }

  @Test
  fun lamportClockIsTheLargestSeen() {
    val (lib, id) = libWithMeme()
    lib.apply(change("phone-1", 1, 40, Op.Used(id, Time(1))))
    lib.apply(change("phone-1", 2, 12, Op.Used(id, Time(2))))
    assertEquals(Lamport(40), lib.clock)
  }
}
