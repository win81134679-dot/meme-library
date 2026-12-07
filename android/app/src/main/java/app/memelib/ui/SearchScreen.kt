package app.memelib.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.memelib.R
import app.memelib.model.Filter
import app.memelib.model.MediaKind
import app.memelib.model.Meme
import app.memelib.model.SearchHit
import app.memelib.model.TagId

class SearchActions(
  val onQuery: (String) -> Unit = {},
  val onFilter: (Filter?) -> Unit = {},
  val onBack: () -> Unit = {},
  val onOpen: (Meme) -> Unit = {},
  val onSubmit: (String) -> Unit = {},
  val onClearRecent: () -> Unit = {},
)

/**
 * Typing filters at once, no search button. The counts in the chips are for the typed text, so they show where the
 * matches are before the user narrows anything.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun SearchScreen(
  query: String,
  filter: Filter?,
  hits: List<SearchHit>,
  counts: SearchCounts,
  tags: List<Pair<TagId, Int>>,
  recent: List<String>,
  actions: SearchActions,
  modifier: Modifier = Modifier,
  autoFocus: Boolean = true,
) {
  val focus = FocusRequester()
  LaunchedEffect(Unit) { if (autoFocus) runCatching { focus.requestFocus() } }
  Column(modifier.fillMaxSize()) {
    Row(
      Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp).height(56.dp).clip(CircleShape)
        .background(MaterialTheme.colorScheme.surfaceContainerHigh).padding(horizontal = 4.dp),
      verticalAlignment = Alignment.CenterVertically,
    ) {
      IconButton(actions.onBack) { Ico(R.drawable.ic_back, "返回") }
      BasicTextField(
        value = query,
        onValueChange = actions.onQuery,
        modifier = Modifier.weight(1f).focusRequester(focus),
        singleLine = true,
        textStyle = MaterialTheme.typography.bodyLarge.copy(color = MaterialTheme.colorScheme.onSurface),
        cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { actions.onSubmit(query) }),
        decorationBox = { inner ->
          if (query.isEmpty()) Text("搜尋圖裡的字、備註、標籤", color = MaterialTheme.colorScheme.onSurfaceVariant)
          inner()
        },
      )
      if (query.isNotEmpty()) IconButton({ actions.onQuery("") }) { Ico(R.drawable.ic_close, "清除") }
    }
    LazyRow(contentPadding = PaddingValues(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
      item { Pill("全部 ${counts.all}", filter == null, { actions.onFilter(null) }) }
      item { Pill("收藏 ${counts.favorites}", filter == Filter.Favorites, { actions.onFilter(Filter.Favorites) }) }
      item { Pill("GIF ${counts.gifs}", filter == Filter.Gifs, { actions.onFilter(Filter.Gifs) }) }
      items(tags.take(8), key = { it.first.name }) { (t, _) ->
        Pill("#${t.name}", filter == Filter.Tag(t), { actions.onFilter(Filter.Tag(t)) })
      }
    }
    when {
      query.isBlank() && filter == null -> RecentSearches(recent, actions)
      hits.isEmpty() -> EmptyState("沒有符合的圖", "換個字試試，或清掉上面的篩選。", "清除篩選", { actions.onFilter(null); actions.onQuery("") })
      else -> LazyVerticalGrid(
        columns = GridCells.Fixed(3),
        contentPadding = PaddingValues(12.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
        modifier = Modifier.fillMaxSize(),
      ) {
        items(hits, key = { it.meme.id.value }) { h ->
          MemeTile(h.meme, Modifier.combinedClickable(onClick = { actions.onOpen(h.meme) }), square = true, snippet = h.snippet)
        }
        if (recent.any { it != query }) item(span = { GridItemSpan(maxLineSpan) }) { RecentLine(recent.filter { it != query }, actions) }
      }
    }
  }
}

data class SearchCounts(val all: Int, val favorites: Int, val gifs: Int) {
  companion object {
    fun of(hits: List<SearchHit>) = SearchCounts(
      all = hits.size,
      favorites = hits.count { it.meme.favorite },
      gifs = hits.count { it.meme.facts.kind == MediaKind.GIF },
    )
  }
}

/** Under the results: "最近搜過：開會 · 好喔 · 貓", each word one tap from searching it again. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun RecentLine(recent: List<String>, actions: SearchActions) {
  FlowRow(Modifier.fillMaxWidth().padding(top = 8.dp), verticalArrangement = Arrangement.Center) {
    val style = MaterialTheme.typography.bodyMedium
    Text("最近搜過：", Modifier.padding(vertical = 10.dp), style = style, color = MaterialTheme.colorScheme.onSurfaceVariant)
    recent.forEachIndexed { i, q ->
      if (i > 0) Text(" · ", Modifier.padding(vertical = 10.dp), style = style, color = MaterialTheme.colorScheme.onSurfaceVariant)
      Text(q, Modifier.clickable { actions.onQuery(q) }.padding(vertical = 10.dp), style = style, color = MaterialTheme.colorScheme.primary)
    }
  }
}

@Composable
private fun RecentSearches(recent: List<String>, actions: SearchActions) {
  if (recent.isEmpty()) {
    EmptyState("輸入想找的字", "搜得到圖裡的字、備註和標籤。")
    return
  }
  Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp)) {
    Row(verticalAlignment = Alignment.CenterVertically) {
      Text("最近搜過", Modifier.weight(1f), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
      TextButton(actions.onClearRecent) { Text("清除") }
    }
    recent.forEach { q ->
      Text(
        q, Modifier.fillMaxWidth().combinedClickable(onClick = { actions.onQuery(q) }).padding(vertical = 12.dp),
        style = MaterialTheme.typography.bodyLarge,
      )
    }
  }
}
