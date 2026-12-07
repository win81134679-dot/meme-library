package app.memelib.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.memelib.R

enum class PairMode { SCAN, CODE }

/** What the paired-computer screen shows after pairing. [direct] is whether this phone already holds a token for the computer. */
class PairedSummary(val name: String, val addr: String?, val direct: Boolean, val cloud: Boolean)

/**
 * Everything the screen draws. [scanError] is a scanned code that was refused (the camera keeps looking);
 * [codeError] turns the six boxes red; [notice] is neutral information under the boxes.
 */
data class PairUi(
  val mode: PairMode = PairMode.SCAN,
  val digits: String = "",
  val scanError: String? = null,
  val codeError: String? = null,
  val notice: String? = null,
  /** Talking to the computer: input waits until it answers. */
  val busy: Boolean = false,
  val paired: PairedSummary? = null,
)

class PairActions(
  val onBack: () -> Unit = {},
  val onMode: (PairMode) -> Unit = {},
  val onDigits: (String) -> Unit = {},
  val onClear: () -> Unit = {},
  val onDone: () -> Unit = {},
)

const val CODE_LENGTH = 6

@Composable
fun PairScreen(
  ui: PairUi,
  actions: PairActions,
  camera: @Composable (Modifier) -> Unit,
  modifier: Modifier = Modifier,
  autoFocus: Boolean = true,
) {
  Column(modifier.fillMaxSize()) {
    TitleRow("連到電腦", leading = { IconButton(actions.onBack) { Ico(R.drawable.ic_back, "返回") } })
    when {
      ui.paired != null -> PairedBody(ui.paired, actions)
      ui.mode == PairMode.SCAN -> ScanBody(ui, actions, camera)
      else -> CodeBody(ui, actions, autoFocus)
    }
  }
}

@Composable
private fun ScanBody(ui: PairUi, actions: PairActions, camera: @Composable (Modifier) -> Unit) {
  Column(Modifier.fillMaxSize().padding(horizontal = 24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
    Text(
      "在電腦的梗圖庫打開「設定 › 手機同步」，把鏡頭對準畫面上的 QR 碼。",
      style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant,
      modifier = Modifier.padding(top = 8.dp, bottom = 20.dp),
    )
    Box(Modifier.fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(28.dp)).background(Color(0xFF16181D))) {
      camera(Modifier.fillMaxSize())
      Viewfinder(Modifier.fillMaxSize().padding(36.dp))
    }
    if (ui.scanError != null) ErrorCard(ui.scanError, Modifier.padding(top = 16.dp))
    if (ui.notice != null) NoticeCard(ui.notice, Modifier.padding(top = 16.dp))
    TextButton(
      { actions.onMode(PairMode.CODE) }, Modifier.padding(top = 8.dp),
    ) { Text("改用 6 碼輸入") }
    Text(
      "只掃自己電腦上的碼：電腦開了雲端時，QR 碼裡含有雲端儲存桶的金鑰。",
      style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant,
      modifier = Modifier.padding(top = 8.dp),
    )
  }
}

/** Four corner brackets over the camera image: where to hold the code. */
@Composable
private fun Viewfinder(modifier: Modifier) {
  Canvas(modifier) {
    val arm = size.minDimension * 0.16f
    val w = 5.dp.toPx()
    val c = Color.White
    fun corner(x: Float, y: Float, dx: Float, dy: Float) {
      drawLine(c, Offset(x, y), Offset(x + dx * arm, y), w, StrokeCap.Round)
      drawLine(c, Offset(x, y), Offset(x, y + dy * arm), w, StrokeCap.Round)
    }
    corner(0f, 0f, 1f, 1f)
    corner(size.width, 0f, -1f, 1f)
    corner(0f, size.height, 1f, -1f)
    corner(size.width, size.height, -1f, -1f)
  }
}

@Composable
private fun CodeBody(ui: PairUi, actions: PairActions, autoFocus: Boolean) {
  val focus = remember { FocusRequester() }
  LaunchedEffect(autoFocus) { if (autoFocus) focus.requestFocus() }
  val failed = ui.codeError != null
  Column(Modifier.fillMaxSize().padding(horizontal = 24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
    Text(
      "輸入電腦畫面上的 6 碼號碼",
      style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant,
      modifier = Modifier.padding(top = 8.dp, bottom = 24.dp),
    )
    BasicTextField(
      value = ui.digits,
      onValueChange = { actions.onDigits(it.filter { c -> c in '0'..'9' }.take(CODE_LENGTH)) },
      modifier = Modifier.focusRequester(focus),
      enabled = !ui.busy,
      keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
      cursorBrush = SolidColor(Color.Transparent),
      textStyle = TextStyle(color = Color.Transparent),
      decorationBox = {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
          repeat(CODE_LENGTH) { i ->
            DigitBox(ui.digits.getOrNull(i)?.toString().orEmpty(), current = i == ui.digits.length, failed = failed)
          }
        }
      },
    )
    if (ui.codeError != null && !ui.busy) {
      ErrorCard(ui.codeError, Modifier.padding(top = 20.dp))
      FilledTonalButton(actions.onClear, Modifier.padding(top = 16.dp)) { Text("清除重打") }
    }
    if (ui.notice != null) NoticeCard(ui.notice, Modifier.padding(top = 20.dp))
    TextButton({ actions.onMode(PairMode.SCAN) }, Modifier.padding(top = 8.dp)) { Text("改用掃 QR") }
  }
}

@Composable
private fun DigitBox(text: String, current: Boolean, failed: Boolean) {
  val color = when {
    failed -> MaterialTheme.colorScheme.error
    current -> MaterialTheme.colorScheme.primary
    else -> MaterialTheme.colorScheme.outline
  }
  Surface(
    Modifier.width(46.dp).height(58.dp), shape = RoundedCornerShape(14.dp), color = MaterialTheme.colorScheme.surface,
    border = BorderStroke(if (failed || current) 2.dp else 1.dp, color),
  ) {
    Box(contentAlignment = Alignment.Center) { Text(text, fontSize = 26.sp, color = MaterialTheme.colorScheme.onSurface) }
  }
}

@Composable
private fun ErrorCard(text: String, modifier: Modifier = Modifier) {
  Row(
    modifier.fillMaxWidth().clip(RoundedCornerShape(20.dp)).background(MaterialTheme.colorScheme.errorContainer).padding(16.dp),
    verticalAlignment = Alignment.Top,
  ) {
    Ico(R.drawable.ic_alert, null, Modifier.size(22.dp), tint = MaterialTheme.colorScheme.onErrorContainer)
    Text(
      text, Modifier.padding(start = 12.dp), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onErrorContainer,
    )
  }
}

@Composable
private fun NoticeCard(text: String, modifier: Modifier = Modifier) {
  Row(
    modifier.fillMaxWidth().clip(RoundedCornerShape(20.dp)).background(MaterialTheme.colorScheme.surfaceContainerHigh).padding(16.dp),
    verticalAlignment = Alignment.Top,
  ) {
    Ico(R.drawable.ic_desktop, null, Modifier.size(22.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
    Text(text, Modifier.padding(start = 12.dp), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
  }
}

@Composable
private fun PairedBody(p: PairedSummary, actions: PairActions) {
  Column(
    Modifier.fillMaxSize().padding(32.dp), verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally,
  ) {
    Ico(R.drawable.ic_check_circle, null, Modifier.size(64.dp), tint = MaterialTheme.colorScheme.primary)
    Text("已配對「${p.name}」", style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(top = 16.dp), textAlign = TextAlign.Center)
    val lines = buildList {
      p.addr?.let {
        add(
          if (p.direct) "已和電腦直連配對（$it），在同一個 VPN 或區網時直接同步"
          else "電腦現在連不到。10 分鐘內連上同一個 VPN 或區網會自動完成直連；超過的話，在同一個網路時輸入電腦上的 6 碼",
        )
      }
      add(if (p.cloud) "雲端儲存桶已設定，連不到電腦時改走雲端（金鑰加密存在手機裡）" else "沒有雲端設定，只有連得到電腦時才能同步")
    }
    lines.forEach {
      Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center, modifier = Modifier.padding(top = 8.dp))
    }
    Button(actions.onDone, Modifier.padding(top = 24.dp)) { Text("完成") }
  }
}
