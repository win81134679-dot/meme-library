package app.memelib.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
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
import app.memelib.model.OcrText
import app.memelib.model.TagId

/** What the share Activity knows after reading everything that was shared in. */
data class Received(val added: List<Meme>, val alreadyThere: Int = 0, val restored: Int = 0, val failed: Int = 0)

/** Dim backdrop plus a card pinned to the bottom; tapping outside the card closes it. */
@Composable
fun BottomSheetFrame(onDismiss: () -> Unit, content: @Composable () -> Unit) {
  Box(
    Modifier.fillMaxSize().background(MaterialTheme.colorScheme.scrim.copy(alpha = 0.32f)).clickable(onClick = onDismiss),
    contentAlignment = Alignment.BottomCenter,
  ) {
    Surface(
      Modifier.fillMaxWidth().clickable(enabled = false) {},
      shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp),
      color = MaterialTheme.colorScheme.surfaceContainerLow,
    ) {
      Column(Modifier.navigationBarsPadding().padding(horizontal = 24.dp).padding(bottom = 20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.padding(vertical = 12.dp).size(width = 36.dp, height = 4.dp).clip(CircleShape).background(MaterialTheme.colorScheme.outlineVariant))
        content()
      }
    }
  }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ReceivedSheet(
  received: Received,
  ocrEnabled: Boolean,
  suggestions: List<TagId>,
  onToggleTag: (TagId, Boolean) -> Unit,
  onNewTag: () -> Unit,
  onDone: () -> Unit,
  onView: () -> Unit,
  onEdit: () -> Unit = {},
) {
  val added = received.added
  BottomSheetFrame(onDone) {
    Column(Modifier.fillMaxWidth()) {
      Row(verticalAlignment = Alignment.Top) {
        Row(horizontalArrangement = Arrangement.spacedBy((-24).dp)) {
          added.take(3).forEach { m -> MemeImage(m, Modifier.size(72.dp).clip(RoundedCornerShape(12.dp))) }
        }
        Column(Modifier.padding(start = 16.dp)) {
          Row(verticalAlignment = Alignment.CenterVertically) {
            Ico(R.drawable.ic_check_circle, null, Modifier.size(24.dp), tint = MaterialTheme.colorScheme.tertiary)
            Text(
              if (added.size > 1) "已收進 ${added.size} 張" else "已收進梗圖庫",
              Modifier.padding(start = 8.dp), style = MaterialTheme.typography.titleLarge,
            )
          }
          Text(
            summary(received, ocrEnabled), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 3, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 4.dp),
          )
        }
      }
      if (added.isNotEmpty()) {
        Text("加個標籤（可略過）", Modifier.padding(top = 16.dp, bottom = 8.dp), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
          suggestions.take(5).forEach { t ->
            val on = added.all { t in it.tags }
            FilterChip(on, { onToggleTag(t, !on) }, { Text(t.name) }, shape = MaterialTheme.shapes.small)
          }
          AssistChip(onNewTag, { Text("加標籤") }, shape = MaterialTheme.shapes.small, leadingIcon = { Ico(R.drawable.ic_add, null, Modifier.size(18.dp)) })
        }
      }
      Row(Modifier.fillMaxWidth().padding(top = 16.dp), horizontalArrangement = Arrangement.End, verticalAlignment = Alignment.CenterVertically) {
        if (added.size == 1) {
          TextButton(onView) { Text("看這張") }
          TextButton(onEdit) { Text("編輯") }
        }
        Button(onDone, Modifier.padding(start = 8.dp)) { Text("完成") }
      }
    }
  }
}

private fun summary(r: Received, ocrEnabled: Boolean): String {
  val extra = buildList {
    if (r.alreadyThere > 0) add("${r.alreadyThere} 張原本就在")
    if (r.restored > 0) add("${r.restored} 張從回收區救回")
    if (r.failed > 0) add("${r.failed} 張讀不了")
  }.joinToString("，")
  val first = r.added.firstOrNull()
  val ocrPart = when {
    first == null -> ""
    first.ocr is OcrText.Text -> "已認出圖裡的字「${first.ocr.plain().replace('\n', ' ')}」"
    first.ocr is OcrText.Empty -> "圖裡沒有辨識到字"
    ocrEnabled -> "正在辨識圖裡的字…"
    else -> ""
  }
  return listOf(ocrPart, extra).filter { it.isNotEmpty() }.joinToString("\n").ifEmpty { "收進來了" }
}

@Composable
fun DuplicateSheet(existing: Meme, onView: () -> Unit, onOk: () -> Unit, nowMs: Long = System.currentTimeMillis()) {
  BottomSheetFrame(onOk) {
    Column(Modifier.fillMaxWidth()) {
      Text("這張已經在梗圖庫裡", style = MaterialTheme.typography.titleLarge)
      Row(Modifier.padding(top = 16.dp), verticalAlignment = Alignment.CenterVertically) {
        MemeImage(existing, Modifier.size(96.dp).clip(RoundedCornerShape(12.dp)))
        Column(Modifier.padding(start = 16.dp)) {
          Text(
            "${dayLabel(existing.facts.addedAt.ms, nowMs)}收的 · 用過 ${existing.useCount} 次",
            style = MaterialTheme.typography.bodyMedium,
          )
          if (existing.tags.isNotEmpty()) {
            Text(
              "標籤：" + existing.tags.joinToString("、") { it.name },
              style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
          }
        }
      }
      Text("一模一樣的檔案不會再存一份。", Modifier.padding(top = 16.dp), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
      Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.End, verticalAlignment = Alignment.CenterVertically) {
        TextButton(onView) { Text("看那張") }
        Button(onOk, Modifier.padding(start = 8.dp)) { Text("好") }
      }
    }
  }
}
