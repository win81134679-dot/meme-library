package app.memelib.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.memelib.R
import app.memelib.model.Meme

enum class RecentTab { USED, ADDED, TRASH }

class RecentActions(
  val onTab: (RecentTab) -> Unit = {},
  val onOpen: (Meme) -> Unit = {},
  val onShare: (Meme) -> Unit = {},
  val onRestore: (Meme) -> Unit = {},
)

/** The three lists behind the "最近" tab. [memes] is everything, trashed included; each tab picks and orders its own. */
@Composable
fun RecentScreen(memes: List<Meme>, tab: RecentTab, nowMs: Long, actions: RecentActions, modifier: Modifier = Modifier) {
  val used = memes.filter { !it.trashed && it.lastUsedAt != null }.sortedByDescending { it.lastUsedAt!!.ms }
  val added = memes.filter { !it.trashed }.sortedByDescending { it.facts.addedAt.ms }
  val trash = memes.filter { it.trashed }.sortedByDescending { it.deletedAt!!.ms }
  Column(modifier.fillMaxSize()) {
    TitleRow("最近")
    LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
      item { Pill("最近用過", tab == RecentTab.USED, { actions.onTab(RecentTab.USED) }) }
      item { Pill("最近加入", tab == RecentTab.ADDED, { actions.onTab(RecentTab.ADDED) }) }
      item { Pill("回收區 ${trash.size}", tab == RecentTab.TRASH, { actions.onTab(RecentTab.TRASH) }) }
    }
    val rows = when (tab) {
      RecentTab.USED -> used
      RecentTab.ADDED -> added
      RecentTab.TRASH -> trash
    }
    if (rows.isEmpty()) {
      when (tab) {
        RecentTab.USED -> EmptyState("還沒有用過的圖", "分享或複製一張圖之後，會出現在這裡。")
        RecentTab.ADDED -> EmptyState("還沒有圖", "收進來的圖會依時間排在這裡。")
        RecentTab.TRASH -> EmptyState("回收區是空的", "刪除的圖會先放在這裡，可以還原。")
      }
      return@Column
    }
    fun stamp(m: Meme): Long = when (tab) {
      RecentTab.USED -> m.lastUsedAt!!.ms
      RecentTab.ADDED -> m.facts.addedAt.ms
      RecentTab.TRASH -> m.deletedAt!!.ms
    }
    val groups = rows.groupBy { dayOf(stamp(it)) }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp)) {
      groups.forEach { (_, list) ->
        item(key = "h-${list.first().id}") { SectionLabel(dayLabel(stamp(list.first()), nowMs)) }
        items(list, key = { it.id.value }) { m -> RecentRow(m, tab, stamp(m), actions) }
      }
    }
  }
}

@Composable
private fun RecentRow(m: Meme, tab: RecentTab, stampMs: Long, a: RecentActions) {
  Row(
    Modifier.fillMaxWidth().clickable { a.onOpen(m) }.padding(vertical = 8.dp),
    verticalAlignment = Alignment.CenterVertically,
  ) {
    MemeImage(m, Modifier.size(72.dp).clip(RoundedCornerShape(12.dp)))
    Column(Modifier.weight(1f).padding(horizontal = 16.dp)) {
      Text(titleOf(m), style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
      val sub = when (tab) {
        RecentTab.USED -> "${clockLabel(stampMs)} · 用過 ${m.useCount} 次"
        RecentTab.ADDED -> "${clockLabel(stampMs)} · ${sourceText(m.facts.source)}"
        RecentTab.TRASH -> "${clockLabel(stampMs)} 刪除"
      }
      Text(sub, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    if (tab == RecentTab.TRASH) {
      TextButton({ a.onRestore(m) }) { Text("還原") }
    } else {
      IconButton({ a.onShare(m) }) { Ico(R.drawable.ic_share, "分享", tint = MaterialTheme.colorScheme.onSurfaceVariant) }
    }
  }
}
