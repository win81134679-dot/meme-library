package app.memelib.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import app.memelib.CachePolicy
import app.memelib.R
import app.memelib.SettingsData
import app.memelib.ThemeMode
import app.memelib.pair.DirectState
import app.memelib.pair.LastSync
import app.memelib.pair.PairedPc
import app.memelib.pair.PcKey
import app.memelib.pair.Route
import app.memelib.update.UpdatePhase
import java.time.ZoneId

/** Numbers the settings page shows about what is stored on this phone. */
data class StorageInfo(val thumbsBytes: Long, val originalsBytes: Long, val originalsIfAll: Long, val count: Int)

class SettingsActions(
  val onCachePolicy: (CachePolicy) -> Unit = {},
  val onOcr: (Boolean) -> Unit = {},
  val onTheme: (ThemeMode) -> Unit = {},
  val onPair: () -> Unit = {},
  /** Opens pairing on the six-digit code: the way to add a direct link to a computer paired over the cloud. */
  val onPairCode: () -> Unit = {},
  val onSync: (PcKey) -> Unit = {},
  val onCloudEnabled: (PcKey, Boolean) -> Unit = { _, _ -> },
  val onUnpair: (PcKey) -> Unit = {},
)

/** What 關於 shows: this build's version and where the update flow stands. */
data class AboutInfo(val version: String, val update: UpdatePhase = UpdatePhase.Idle)

class UpdateActions(
  val onCheck: () -> Unit = {},
  val onDownload: () -> Unit = {},
  val onInstall: () -> Unit = {},
)

/** One paired computer as the settings page shows it. */
data class PairInfo(
  val key: PcKey,
  val name: String,
  val addr: String?,
  /** 已直連配對 / 等待兌換 QR… / 需要 6 碼補直連 / 只走雲端. */
  val direct: String,
  /** The direct link is missing and the six-digit code would add it. */
  val needsCode: Boolean,
  /** When the last round went through and which way. */
  val syncLabel: String,
  /** Why the latest round did not go through; null when it did. */
  val error: String?,
  /** Bucket name when the QR code carried cloud settings; null when there are none. */
  val cloudBucket: String?,
  val cloudEnabled: Boolean,
)

fun PairedPc.toPairInfo(nowMs: Long, zone: ZoneId = ZoneId.systemDefault()): PairInfo {
  val state = directState(nowMs)
  val direct = when (state) {
    DirectState.Paired -> "已直連配對"
    is DirectState.AwaitingQr -> "等待兌換 QR：${clockLabel(state.expiresAt.ms, zone)} 前連上電腦就會直連"
    DirectState.NeedsCode -> if (cloudUsable) "需要 6 碼補直連（目前走雲端）" else "需要 6 碼補直連"
    DirectState.CloudOnly -> "只走雲端"
  }
  val sync = when (val s = lastSync) {
    null -> "還沒同步過"
    is LastSync.Ok -> okLabel(s, nowMs, zone)
    is LastSync.Failed -> s.lastOk?.let { "上次成功：${okLabel(it, nowMs, zone)}" } ?: "還沒同步成功過"
  }
  return PairInfo(
    key = key, name = name, addr = addrs.firstOrNull()?.substringBeforeLast(':'), direct = direct,
    needsCode = state == DirectState.NeedsCode, syncLabel = sync, error = (lastSync as? LastSync.Failed)?.message,
    cloudBucket = cloud?.bucket, cloudEnabled = cloudEnabled,
  )
}

private fun okLabel(s: LastSync.Ok, nowMs: Long, zone: ZoneId) =
  syncLabel(s.atMs, nowMs, zone) + if (s.via == Route.DIRECT) "（直連）" else "（雲端）"

@Composable
fun SettingsScreen(
  data: SettingsData,
  storage: StorageInfo,
  actions: SettingsActions,
  modifier: Modifier = Modifier,
  pcs: List<PairInfo> = emptyList(),
  syncing: Boolean = false,
  /** Opens with the unpair question already showing for this computer (screenshots). */
  confirmUnpair: PcKey? = null,
  about: AboutInfo = AboutInfo("0.0.0"),
  updateActions: UpdateActions = UpdateActions(),
) {
  var themeDialog by remember { mutableStateOf(false) }
  var unpairing by remember { mutableStateOf(confirmUnpair) }
  Column(modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
    TitleRow("設定")
    if (pcs.isEmpty()) PairCard(actions.onPair)
    pcs.forEach { pc -> PairedCard(pc, syncing, actions, onUnpair = { unpairing = pc.key }) }
    Column(Modifier.padding(horizontal = 16.dp)) {
      SectionLabel("手機上的圖")
      CacheOption(
        "縮圖全部、原圖用到才下載", "目前 ${formatSize(storage.thumbsBytes + storage.originalsBytes)}",
        data.cachePolicy == CachePolicy.THUMBS_ONLY,
      ) { actions.onCachePolicy(CachePolicy.THUMBS_ONLY) }
      CacheOption(
        "全部下載到手機", "約 ${formatSize(storage.originalsIfAll)}，離線也能分享每一張",
        data.cachePolicy == CachePolicy.ALL,
      ) { actions.onCachePolicy(CachePolicy.ALL) }
      SectionLabel("其他")
      Row(
        Modifier.fillMaxWidth().toggleable(data.ocrEnabled, role = Role.Switch, onValueChange = actions.onOcr).padding(vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
      ) {
        Column(Modifier.weight(1f).padding(end = 16.dp)) {
          Text("在手機上辨識圖裡的字", style = MaterialTheme.typography.titleMedium)
          Text("離線辨識，電腦同步後會用電腦的結果", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Switch(data.ocrEnabled, null)
      }
      NavRow("配對其他電腦", null, actions.onPair)
      NavRow("主題", themeName(data.theme)) { themeDialog = true }
      SectionLabel("關於")
      AboutSection(about, updateActions)
    }
  }
  unpairing?.let { key ->
    val pc = pcs.firstOrNull { it.key == key }
    if (pc == null) unpairing = null else UnpairDialog(pc.name, onConfirm = { unpairing = null; actions.onUnpair(key) }, onDismiss = { unpairing = null })
  }
  if (themeDialog) {
    AlertDialog(
      onDismissRequest = { themeDialog = false },
      confirmButton = { TextButton({ themeDialog = false }) { Text("完成") } },
      title = { Text("主題") },
      text = {
        Column {
          ThemeMode.entries.forEach { t ->
            Row(
              Modifier.fillMaxWidth().selectable(data.theme == t, role = Role.RadioButton) { actions.onTheme(t) }.padding(vertical = 8.dp),
              verticalAlignment = Alignment.CenterVertically,
            ) {
              RadioButton(data.theme == t, null)
              Text(themeName(t), Modifier.padding(start = 16.dp))
            }
          }
        }
      },
    )
  }
}

@Composable
private fun AboutSection(about: AboutInfo, actions: UpdateActions) {
  val sub = MaterialTheme.colorScheme.onSurfaceVariant
  @Composable
  fun Row2(title: String, caption: String?, button: @Composable () -> Unit = {}) {
    Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
      Column(Modifier.weight(1f).padding(end = 16.dp)) {
        Text(title, style = MaterialTheme.typography.titleMedium)
        if (caption != null) Text(caption, style = MaterialTheme.typography.bodyMedium, color = sub)
      }
      button()
    }
  }
  val check: @Composable () -> Unit = { FilledTonalButton(actions.onCheck) { Text("檢查更新") } }
  val daily = "每天自動檢查一次，有新版會通知你；要不要裝由你決定"
  Text("梗圖庫 ${about.version}", style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(vertical = 4.dp))
  when (val u = about.update) {
    UpdatePhase.Idle -> Row2("更新", daily, check)
    UpdatePhase.Checking -> Row2("更新", "正在向 GitHub 查最新版…") { FilledTonalButton({}, enabled = false) { Text("檢查中…") } }
    UpdatePhase.Latest -> Row2("已是最新版", daily, check)
    is UpdatePhase.Available -> {
      Row2("有新版 ${u.offer.version}", "${u.offer.published} 發佈 · ${formatSize(u.offer.asset.size)}") {
        Button(actions.onDownload) { Text("下載並安裝") }
      }
      Text(u.offer.notes, style = MaterialTheme.typography.bodyMedium, color = sub)
    }
    is UpdatePhase.ManualOnly -> {
      Text(
        "有新版 ${u.version}，但這一版太舊，不能直接更新；請到 github.com/win81134679-dot/meme-library/releases 下載 APK 重新安裝",
        style = MaterialTheme.typography.bodyMedium, color = sub, modifier = Modifier.padding(vertical = 8.dp),
      )
      check()
    }
    is UpdatePhase.Downloading -> {
      Row2("新版 ${u.offer.version}", "下載中… ${formatSize(u.received)} / ${formatSize(u.offer.asset.size)}")
      LinearProgressIndicator(
        progress = { (u.received.toFloat() / u.offer.asset.size.coerceAtLeast(1)).coerceIn(0f, 1f) },
        modifier = Modifier.fillMaxWidth(),
      )
    }
    is UpdatePhase.Ready -> {
      Row2("新版 ${u.offer.version} 已下載並核對過", "按「安裝」交給系統安裝；圖、標籤與配對都會留著") {
        Button(actions.onInstall) { Text("安裝") }
      }
    }
    is UpdatePhase.Failed -> {
      Text(u.message, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error, modifier = Modifier.padding(vertical = 8.dp))
      if (u.offer != null) FilledTonalButton(actions.onDownload) { Text("重新下載") } else check()
    }
  }
  Spacer(Modifier.height(24.dp))
}

private fun themeName(t: ThemeMode) = when (t) {
  ThemeMode.SYSTEM -> "跟隨系統"
  ThemeMode.LIGHT -> "淺色"
  ThemeMode.DARK -> "深色"
}

@Composable
private fun PairCard(onPair: () -> Unit) {
  Row(
    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).clip(MaterialTheme.shapes.large)
      .background(MaterialTheme.colorScheme.surfaceContainerHigh).padding(start = 16.dp, top = 14.dp, bottom = 14.dp, end = 12.dp),
    verticalAlignment = Alignment.CenterVertically,
  ) {
    Ico(R.drawable.ic_desktop, null, Modifier.size(28.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
    Column(Modifier.weight(1f).padding(horizontal = 16.dp)) {
      Text("還沒配對電腦", style = MaterialTheme.typography.titleMedium)
      Text("圖先存在這支手機，搜尋與分享照常用", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    Button(onPair) { Text("配對") }
  }
}

@Composable
private fun PairedCard(pair: PairInfo, syncing: Boolean, actions: SettingsActions, onUnpair: () -> Unit) {
  val on = MaterialTheme.colorScheme.onPrimaryContainer
  Column(
    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).clip(MaterialTheme.shapes.large)
      .background(MaterialTheme.colorScheme.primaryContainer).padding(start = 16.dp, top = 14.dp, bottom = 6.dp, end = 12.dp),
  ) {
    Row(verticalAlignment = Alignment.CenterVertically) {
      Ico(R.drawable.ic_desktop, null, Modifier.size(28.dp), tint = on)
      Column(Modifier.weight(1f).padding(horizontal = 16.dp)) {
        Text(pair.name, style = MaterialTheme.typography.titleMedium, color = on, maxLines = 1)
        if (pair.addr != null) Text(pair.addr, style = MaterialTheme.typography.bodySmall, color = on)
      }
      FilledTonalButton(
        { actions.onSync(pair.key) }, enabled = !syncing,
        colors = ButtonDefaults.filledTonalButtonColors(containerColor = MaterialTheme.colorScheme.surface, contentColor = MaterialTheme.colorScheme.primary),
      ) { Text(if (syncing) "同步中…" else "立即同步") }
    }
    Text(pair.direct, style = MaterialTheme.typography.bodyMedium, color = on, modifier = Modifier.padding(start = 44.dp, top = 6.dp))
    Text(pair.syncLabel, style = MaterialTheme.typography.bodySmall, color = on, modifier = Modifier.padding(start = 44.dp, top = 2.dp))
    if (pair.error != null) {
      Text(
        pair.error, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error,
        modifier = Modifier.padding(start = 44.dp, top = 4.dp),
      )
    }
    if (pair.cloudBucket != null) {
      Row(
        Modifier.fillMaxWidth().toggleable(pair.cloudEnabled, role = Role.Switch) { actions.onCloudEnabled(pair.key, it) }
          .padding(start = 44.dp, top = 8.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
      ) {
        Column(Modifier.weight(1f).padding(end = 12.dp)) {
          Text("連不到電腦時用雲端", style = MaterialTheme.typography.titleSmall, color = on)
          Text(
            if (pair.cloudEnabled) "雲端儲存桶 ${pair.cloudBucket}" else "已關閉：只有連得到電腦時才同步",
            style = MaterialTheme.typography.bodySmall, color = on,
          )
        }
        Switch(pair.cloudEnabled, null)
      }
    }
    Row(Modifier.fillMaxWidth().padding(start = 32.dp), horizontalArrangement = Arrangement.End) {
      if (pair.needsCode) TextButton(actions.onPairCode) { Text("輸入 6 碼") }
      TextButton(onUnpair) { Text("解除配對", color = MaterialTheme.colorScheme.error) }
    }
  }
}

@Composable
fun UnpairDialog(name: String, onConfirm: () -> Unit, onDismiss: () -> Unit) {
  AlertDialog(
    onDismissRequest = onDismiss,
    title = { Text("解除和「$name」的配對？") },
    text = {
      Text(
        "這支手機會忘掉跟它直連的權杖、還沒兌換的 QR 碼與它的雲端儲存桶設定，之後不再跟它同步。\n\n" +
          "手機上的圖、標籤與備註都留著，電腦上的也不會被刪。電腦那邊的配對紀錄請在電腦的「設定 › 手機同步」移除。",
      )
    },
    confirmButton = { TextButton(onConfirm) { Text("解除配對", color = MaterialTheme.colorScheme.error) } },
    dismissButton = { TextButton(onDismiss) { Text("取消") } },
  )
}

@Composable
private fun CacheOption(title: String, sub: String, selected: Boolean, onSelect: () -> Unit) {
  Row(
    Modifier.fillMaxWidth().selectable(selected, role = Role.RadioButton, onClick = onSelect).padding(vertical = 10.dp),
    verticalAlignment = Alignment.CenterVertically,
  ) {
    RadioButton(selected, null)
    Column(Modifier.padding(start = 16.dp)) {
      Text(title, style = MaterialTheme.typography.titleMedium)
      Text(sub, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
  }
}

@Composable
private fun NavRow(title: String, sub: String?, onClick: () -> Unit) {
  Row(Modifier.fillMaxWidth().clickable(onClick = onClick).padding(vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
    Column(Modifier.weight(1f)) {
      Text(title, style = MaterialTheme.typography.titleMedium)
      if (sub != null) Text(sub, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    Ico(R.drawable.ic_chevron, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
  }
}

/** "2 分鐘前同步" for the paired-computer card. */
fun syncLabel(lastMs: Long?, nowMs: Long, zone: ZoneId = ZoneId.systemDefault()): String {
  if (lastMs == null) return "還沒同步過"
  val minutes = ((nowMs - lastMs) / 60_000).coerceAtLeast(0)
  return when {
    minutes < 1 -> "剛剛同步"
    minutes < 60 -> "$minutes 分鐘前同步"
    minutes < 24 * 60 -> "${minutes / 60} 小時前同步"
    else -> "${dayLabel(lastMs, nowMs, zone)}同步"
  }
}
