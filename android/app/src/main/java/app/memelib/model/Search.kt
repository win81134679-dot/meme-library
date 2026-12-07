package app.memelib.model

import java.text.Normalizer

/** Where a search term matched; the results grid highlights this part under the picture. */
data class Snippet(val text: String, val highlights: List<IntRange>)

data class SearchHit(val meme: Meme, val snippet: Snippet?)

/** A chip under the search bar narrows what the typed text searches in. */
sealed interface Filter {
  data object Favorites : Filter
  data object Gifs : Filter
  data class Tag(val tag: TagId) : Filter

  fun accepts(m: Meme): Boolean = when (this) {
    Favorites -> m.favorite
    Gifs -> m.facts.kind == MediaKind.GIF
    is Tag -> tag in m.tags
  }
}

object MemeSearch {
  /** Case, width (full/half) and compatibility forms are ignored, so "ＡＢＣ" finds "abc". */
  fun fold(s: String): String = Normalizer.normalize(s, Normalizer.Form.NFKC).lowercase()

  fun terms(query: String): List<String> = fold(query).split(' ', '\t', '\n', '\u3000').filter { it.isNotEmpty() }

  /** Every term must appear in the note, the OCR text or a tag; an empty query keeps everything. Newest first. */
  fun search(memes: List<Meme>, query: String, filter: Filter? = null): List<SearchHit> {
    val terms = terms(query)
    return memes
      .asSequence()
      .filter { !it.trashed && (filter?.accepts(it) ?: true) }
      .mapNotNull { m -> match(m, terms)?.let { SearchHit(m, it.snippet) } }
      .sortedByDescending { it.meme.facts.addedAt.ms }
      .toList()
  }

  private class Match(val snippet: Snippet?)

  private fun match(m: Meme, terms: List<String>): Match? {
    if (terms.isEmpty()) return Match(null)
    val ocrLines = (m.ocr as? OcrText.Text)?.lines?.map { it.text }.orEmpty()
    val haystacks = ocrLines + listOf(m.note) + m.tags.map { it.name }
    val folded = haystacks.map(::fold)
    if (!terms.all { t -> folded.any { it.contains(t) } }) return null
    val shownIndex = folded.indexOfFirst { h -> terms.any { h.contains(it) } }
    val shown = haystacks[shownIndex]
    return Match(Snippet(shown, highlightsIn(shown, terms)))
  }

  private fun highlightsIn(text: String, terms: List<String>): List<IntRange> {
    val folded = fold(text)
    // Folding can change length (e.g. ligatures); only trust offsets when the lengths still agree.
    if (folded.length != text.length) return emptyList()
    val ranges = terms.flatMap { t ->
      generateSequence(folded.indexOf(t).takeIf { it >= 0 }) { prev -> folded.indexOf(t, prev + t.length).takeIf { it >= 0 } }
        .map { it until it + t.length }.toList()
    }.sortedBy { it.first }
    val merged = ArrayList<IntRange>()
    for (r in ranges) {
      val last = merged.lastOrNull()
      if (last != null && r.first <= last.last + 1) merged[merged.size - 1] = last.first..maxOf(last.last, r.last) else merged += r
    }
    return merged
  }

  /** Tags used by visible pictures, most used first, then by name; feeds the chips under the search bar. */
  fun tagCounts(memes: List<Meme>): List<Pair<TagId, Int>> =
    memes.filter { !it.trashed }.flatMap { it.tags }.groupingBy { it }.eachCount().entries
      .sortedWith(compareByDescending<Map.Entry<TagId, Int>> { it.value }.thenBy { it.key })
      .map { it.key to it.value }
}
