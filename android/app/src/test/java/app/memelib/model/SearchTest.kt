package app.memelib.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SearchTest {
  private fun meme(
    n: Int,
    ocr: List<String> = emptyList(),
    note: String = "",
    tags: List<String> = emptyList(),
    favorite: Boolean = false,
    kind: MediaKind = MediaKind.PNG,
    trashed: Boolean = false,
    addedAt: Long = 1_765_000_000_000L + n,
  ) = Meme(
    facts = facts(mid(n), kind = kind, addedAt = addedAt),
    note = note, tags = tags.map(::tag), favorite = favorite, useCount = 0, lastUsedAt = null,
    deletedAt = if (trashed) Time(1) else null,
    ocr = if (ocr.isEmpty()) OcrText.NotRun else OcrText.Text(ocr.map { OcrLine(it, OcrRect(0f, 0f, 1f, 1f)) }),
  )

  private val library = listOf(
    meme(1, ocr = listOf("老闆說下班前", "再開個短會"), tags = listOf("上班", "開會")),
    meme(2, ocr = listOf("我先下班了", "明天見"), favorite = true),
    meme(3, ocr = listOf("準時下班", "是一種態度"), note = "週五傍晚專用", kind = MediaKind.GIF),
    meme(4, ocr = listOf("不接電話"), tags = listOf("下班")),
    meme(5, ocr = listOf("下班了"), trashed = true),
  )

  private fun ids(hits: List<SearchHit>) = hits.map { it.meme.id }

  @Test
  fun findsTextInOcrNoteAndTagsAndNeverInTheRecycleBin() {
    val hits = MemeSearch.search(library, "下班")
    assertEquals("OCR 兩張、標籤一張，回收區那張不算", setOf(mid(1), mid(2), mid(3), mid(4)), ids(hits).toSet())
    assertEquals(setOf(mid(3)), ids(MemeSearch.search(library, "傍晚")).toSet())
  }

  @Test
  fun everyTermMustMatchSomewhere() {
    assertEquals(listOf(mid(1)), ids(MemeSearch.search(library, "老闆 開會")))
    assertTrue(MemeSearch.search(library, "老闆 態度").isEmpty())
  }

  @Test
  fun emptyQueryKeepsEverythingVisibleNewestFirst() {
    val hits = MemeSearch.search(library, "  ")
    assertEquals(listOf(mid(4), mid(3), mid(2), mid(1)), ids(hits))
    assertTrue(hits.all { it.snippet == null })
  }

  @Test
  fun filtersNarrowTheTypedSearch() {
    assertEquals(listOf(mid(2)), ids(MemeSearch.search(library, "下班", Filter.Favorites)))
    assertEquals(listOf(mid(3)), ids(MemeSearch.search(library, "下班", Filter.Gifs)))
    assertEquals(listOf(mid(1)), ids(MemeSearch.search(library, "", Filter.Tag(tag("上班")))))
  }

  @Test
  fun caseAndFullWidthAreIgnored() {
    val m = listOf(meme(1, ocr = listOf("Monday 好煩")))
    assertEquals(1, MemeSearch.search(m, "ＭＯＮＤＡＹ").size)
    assertEquals(1, MemeSearch.search(m, "monday").size)
  }

  @Test
  fun snippetPointsAtTheLineThatMatchedAndMarksTheTerm() {
    val hit = MemeSearch.search(library, "短會").single()
    assertEquals("再開個短會", hit.snippet!!.text)
    assertEquals(listOf(3..4), hit.snippet!!.highlights)
    val twice = MemeSearch.search(listOf(meme(1, ocr = listOf("下班下班了"))), "下班").single().snippet!!
    assertEquals("相鄰的命中合成一段", listOf(0..3), twice.highlights)
  }

  @Test
  fun snippetFallsBackToNoteThenTag() {
    assertEquals("週五傍晚專用", MemeSearch.search(library, "傍晚").single().snippet!!.text)
    assertEquals("開會", MemeSearch.search(library, "開會").single().snippet!!.text)
  }

  @Test
  fun tagCountsListTheMostUsedFirstAndSkipTheBin() {
    val m = library + meme(6, tags = listOf("下班", "上班"))
    val counts = MemeSearch.tagCounts(m)
    assertEquals(listOf("上班" to 2, "下班" to 2, "開會" to 1), counts.map { it.first.name to it.second })
    assertNull(MemeSearch.tagCounts(listOf(meme(7, tags = listOf("丟掉"), trashed = true))).firstOrNull())
  }
}
