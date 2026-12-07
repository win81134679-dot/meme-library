package app.memelib.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.IconButton
import androidx.compose.material3.InputChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.dp
import app.memelib.R
import app.memelib.model.Meme
import app.memelib.model.MemeId
import app.memelib.model.OcrText
import app.memelib.model.TagId
import kotlinx.coroutines.delay

class DetailActions(
  val onBack: () -> Unit = {},
  val onFavorite: (Meme, Boolean) -> Unit = { _, _ -> },
  val onShare: (Meme) -> Unit = {},
  val onEdit: (Meme) -> Unit = {},
  val onCopy: (Meme) -> Unit = {},
  val onShareLink: (Meme) -> Unit = {},
  val onDelete: (Meme) -> Unit = {},
  val onRestore: (Meme) -> Unit = {},
  val onAddTag: (Meme) -> Unit = {},
  val onRemoveTag: (Meme, TagId) -> Unit = { _, _ -> },
  val onNote: (Meme, String) -> Unit = { _, _ -> },
  val onPage: (MemeId) -> Unit = {},
)

/** Swiping left and right moves to the previous or next picture of the list the user came from. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun DetailScreen(
  memes: List<Meme>,
  startId: MemeId,
  ocrEnabled: Boolean,
  actions: DetailActions,
  nowMs: Long,
  modifier: Modifier = Modifier,
  /** The share-link button only exists when the cloud is set up and switched on. */
  cloudAvailable: Boolean = false,
) {
  val start = memes.indexOfFirst { it.id == startId }.coerceAtLeast(0)
  val pager = rememberPagerState(initialPage = start) { memes.size }
  LaunchedEffect(pager) { snapshotFlow { pager.currentPage }.collect { memes.getOrNull(it)?.let { m -> actions.onPage(m.id) } } }
  HorizontalPager(pager, modifier.fillMaxSize(), key = { memes[it].id.value }) { page ->
    DetailPage(memes[page], ocrEnabled, actions, nowMs, cloudAvailable)
  }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun DetailPage(m: Meme, ocrEnabled: Boolean, actions: DetailActions, nowMs: Long, cloudAvailable: Boolean = false) {
  var menu by remember { mutableStateOf(false) }
  Column(Modifier.fillMaxSize()) {
    Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
      IconButton(actions.onBack) { Ico(R.drawable.ic_back, "返回") }
      Box(Modifier.weight(1f))
      if (!m.trashed) {
        IconButton({ actions.onFavorite(m, !m.favorite) }) {
          if (m.favorite) Ico(R.drawable.ic_star_filled, "取消收藏", tint = MaterialTheme.colorScheme.primary) else Ico(R.drawable.ic_star, "收藏")
        }
        Box {
          IconButton({ menu = true }) { Ico(R.drawable.ic_more, "更多") }
          DropdownMenu(menu, { menu = false }) {
            DropdownMenuItem(
              text = { Text("刪除（放進回收區）", color = MaterialTheme.colorScheme.error) },
              leadingIcon = { Ico(R.drawable.ic_trash, null, tint = MaterialTheme.colorScheme.error) },
              onClick = { menu = false; actions.onDelete(m) },
            )
          }
        }
      }
    }
    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
      Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        MemeImage(
          m,
          // Sized to the picture itself so the rounded corners hug it instead of a letterboxed frame.
          Modifier.heightIn(max = 420.dp).aspectRatio(m.facts.width.toFloat() / m.facts.height.toFloat()).clip(MaterialTheme.shapes.large),
          full = true,
          scale = ContentScale.Fit,
        )
      }
      if (m.trashed) TrashBanner(m, nowMs, actions) else ActionRow(m, actions, cloudAvailable)
      SectionLabel("標籤")
      TagRow(m, actions)
      SectionLabel("圖裡的字")
      OcrBox(m.ocr, ocrEnabled)
      SectionLabel("備註")
      NoteField(m, actions)
      Meta(m)
    }
  }
}

@Composable
private fun ActionRow(m: Meme, a: DetailActions, cloudAvailable: Boolean) {
  Row(Modifier.fillMaxWidth().padding(top = 16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
    Button({ a.onShare(m) }, Modifier.weight(1f), contentPadding = ButtonDefaults.ContentPadding) {
      Ico(R.drawable.ic_share, null, Modifier.size(20.dp))
      Text("分享", Modifier.padding(start = 8.dp))
    }
    FilledTonalButton({ a.onEdit(m) }, Modifier.weight(1f)) {
      Ico(R.drawable.ic_edit, null, Modifier.size(20.dp))
      Text("編輯", Modifier.padding(start = 8.dp))
    }
    FilledTonalIconButton({ a.onCopy(m) }, Modifier.size(48.dp)) { Ico(R.drawable.ic_copy, "複製") }
    if (cloudAvailable) FilledTonalIconButton({ a.onShareLink(m) }, Modifier.size(48.dp)) { Ico(R.drawable.ic_link, "複製分享連結") }
  }
}

@Composable
private fun TrashBanner(m: Meme, nowMs: Long, a: DetailActions) {
  Row(
    Modifier.fillMaxWidth().padding(top = 16.dp).clip(MaterialTheme.shapes.large)
      .background(MaterialTheme.colorScheme.surfaceContainerHigh).padding(start = 16.dp, top = 8.dp, bottom = 8.dp, end = 8.dp),
    verticalAlignment = Alignment.CenterVertically,
  ) {
    Text(
      "在回收區 · ${dayLabel(m.deletedAt!!.ms, nowMs)}刪除", Modifier.weight(1f),
      style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    Button({ a.onRestore(m) }) { Ico(R.drawable.ic_restore, null, Modifier.size(18.dp)); Text("還原", Modifier.padding(start = 6.dp)) }
  }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun TagRow(m: Meme, a: DetailActions) {
  FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
    m.tags.forEach { t ->
      InputChip(
        selected = false, onClick = { if (!m.trashed) a.onRemoveTag(m, t) }, label = { Text(t.name) },
        shape = MaterialTheme.shapes.small,
        trailingIcon = if (m.trashed) null else ({ Ico(R.drawable.ic_close, "移除標籤 ${t.name}", Modifier.size(16.dp)) }),
      )
    }
    if (!m.trashed) {
      AssistChip(
        onClick = { a.onAddTag(m) }, label = { Text("加標籤") }, shape = MaterialTheme.shapes.small,
        leadingIcon = { Ico(R.drawable.ic_add, null, Modifier.size(18.dp)) },
      )
    }
  }
}

@Composable
private fun OcrBox(ocr: OcrText, enabled: Boolean) {
  val text = when {
    ocr is OcrText.Text -> ocr.plain().replace('\n', ' ')
    ocr is OcrText.Empty -> "圖裡沒有辨識到字"
    enabled -> "還在辨識…"
    else -> "手機上的文字辨識關著（到設定打開）"
  }
  val muted = ocr !is OcrText.Text
  Box(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.medium).background(MaterialTheme.colorScheme.surfaceContainerLow).padding(16.dp)) {
    Text(
      text, style = MaterialTheme.typography.bodyMedium,
      color = if (muted) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
    )
  }
}

/** Saves a moment after the last keystroke, and once more if the page is left with an unsaved edit. */
@Composable
private fun NoteField(m: Meme, a: DetailActions) {
  var text by remember(m.id) { mutableStateOf(m.note) }
  val latest = rememberUpdatedState(text)
  val saved = rememberUpdatedState(m.note)
  val onNote = rememberUpdatedState(a.onNote)
  LaunchedEffect(m.id, text) {
    if (text != saved.value) {
      delay(700)
      onNote.value(m, text)
    }
  }
  DisposableEffect(m.id) { onDispose { if (latest.value != saved.value) onNote.value(m, latest.value) } }
  OutlinedTextField(
    value = text, onValueChange = { text = it }, modifier = Modifier.fillMaxWidth(), enabled = !m.trashed,
    placeholder = { Text("寫幾個字，之後也搜得到") }, shape = MaterialTheme.shapes.large,
  )
}

@Composable
private fun Meta(m: Meme) {
  val f = m.facts
  Column(Modifier.padding(top = 16.dp, bottom = 32.dp)) {
    Text(
      "${kindLabel(f.kind)} · ${f.width} × ${f.height} · ${formatSize(f.bytes)}",
      style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    Text(
      "用過 ${m.useCount} 次 · ${sourceText(f.source)}",
      style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
  }
}
