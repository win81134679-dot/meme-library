package app.memelib.editor

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** The editor's fixed dark palette (DESIGN.md〈Editor〉); it never follows the system's light or dark setting. */
object Ed {
  val bg = Color(0xFF0E0F13)
  val bar = Color(0xFF16181D)
  val sheet = Color(0xFF1E2026)
  val float = Color(0xFF2A2C32)
  val muted = Color(0xFF9A9DA6)
  val tool = Color(0x1FFFFFFF)
  val dim = Color(0x9E08090C)
  val primary = Color(0xFF3B6FD8)
  val text = Color(0xFFE2E2E9)
  val textVariant = Color(0xFFC4C6D0)
  val surfaceDark = Color(0xFF111318)
  val dialog = Color(0xFF282A2F)
  val error = Color(0xFFFFB4AB)
  val trash = Color(0xFFBA1A1A)
  val inversePrimary = Color(0xFFB1C5FF)

  /** Material roles for the few M3 components inside the editor (dialog, slider, switch), mapped to the palette above. */
  val scheme = darkColorScheme(
    primary = primary, onPrimary = Color.White, primaryContainer = Color(0xFF1E4396), onPrimaryContainer = Color(0xFFDAE2FF),
    secondaryContainer = Color(0xFF3F4759), surface = bg, onSurface = text, onSurfaceVariant = textVariant,
    surfaceContainerHigh = dialog, surfaceContainerHighest = Color(0xFF33353A), background = bg, onBackground = text,
    error = error, outline = Color(0xFF8E9099), outlineVariant = Color(0xFF44474F),
  )

  /** The colour dots under the font row, the mockup's order; the last dot is the eyedropper. */
  val swatches = listOf(0xFFFFFFFF, 0xFF111111, 0xFFFFD60A, 0xFFFF453A, 0xFF32D74B, 0xFF3B6FD8, 0xFFFF6FB5).map { Rgba(it.toInt()) }
}

@Composable
fun EditorTheme(content: @Composable () -> Unit) = MaterialTheme(colorScheme = Ed.scheme, shapes = MaterialTheme.shapes, content = content)

/** White-on-translucent round tool button; [on] turns it solid white with dark ink. */
@Composable
fun RoundTool(
  icon: Int?,
  desc: String,
  onClick: () -> Unit,
  modifier: Modifier = Modifier,
  size: Dp = 44.dp,
  on: Boolean = false,
  enabled: Boolean = true,
  content: (@Composable () -> Unit)? = null,
) {
  Box(
    modifier.size(size).clip(CircleShape).background(if (on) Color.White else Ed.tool)
      .clickable(enabled = enabled, role = Role.Button, onClickLabel = desc, onClick = onClick).alpha(if (enabled) 1f else 0.38f),
    contentAlignment = Alignment.Center,
  ) {
    if (content != null) content()
    else if (icon != null) Icon(painterResource(icon), desc, Modifier.size(22.dp), tint = if (on) Ed.surfaceDark else Color.White)
  }
}

/** A tool with its label under it (加字, 裁切, 拼圖, 去掉原字). */
@Composable
fun LabeledTool(label: String, onClick: () -> Unit, content: @Composable () -> Unit) {
  Column(Modifier.clip(RoundedCornerShape(12.dp)).clickable(role = Role.Button, onClick = onClick).padding(4.dp), horizontalAlignment = Alignment.CenterHorizontally) {
    Box(Modifier.size(44.dp).clip(CircleShape).background(Ed.tool), contentAlignment = Alignment.Center) { content() }
    Text(label, color = Ed.textVariant, fontSize = 12.sp, modifier = Modifier.padding(top = 6.dp))
  }
}

enum class PillKind { LIGHT, PRIMARY, WHITE }

@Composable
fun EdPill(
  text: String,
  kind: PillKind,
  onClick: () -> Unit,
  modifier: Modifier = Modifier,
  leading: Int? = null,
  trailing: Int? = null,
  enabled: Boolean = true,
  height: Dp = 44.dp,
) {
  val (bg, fg) = when (kind) {
    PillKind.LIGHT -> Ed.tool to Color.White
    PillKind.PRIMARY -> Ed.primary to Color.White
    PillKind.WHITE -> Color.White to Ed.surfaceDark
  }
  Row(
    modifier.height(height).clip(RoundedCornerShape(height / 2)).background(bg)
      .clickable(enabled = enabled, role = Role.Button, onClick = onClick).alpha(if (enabled) 1f else 0.5f).padding(horizontal = 20.dp),
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.Center,
  ) {
    leading?.let { Icon(painterResource(it), null, Modifier.size(20.dp).padding(end = 0.dp), tint = fg) }
    Text(text, color = fg, fontWeight = FontWeight.Bold, fontSize = 16.sp, modifier = Modifier.padding(horizontal = if (leading != null || trailing != null) 8.dp else 0.dp))
    trailing?.let { Icon(painterResource(it), null, Modifier.size(20.dp), tint = fg) }
  }
}

/** Font, ratio and similar choices: translucent pill, solid white when chosen. */
@Composable
fun OptionPill(text: String, selected: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier, family: androidx.compose.ui.text.font.FontFamily? = null) {
  Box(
    modifier.height(36.dp).clip(RoundedCornerShape(18.dp)).background(if (selected) Color.White else Ed.tool)
      .clickable(role = Role.RadioButton, onClick = onClick).padding(horizontal = 16.dp),
    contentAlignment = Alignment.Center,
  ) {
    Text(text, color = if (selected) Ed.surfaceDark else Color.White, fontSize = 15.sp, fontFamily = family, maxLines = 1)
  }
}

@Composable
fun Swatch(color: Color, selected: Boolean, onClick: () -> Unit, desc: String) {
  Box(
    Modifier.size(36.dp).clip(CircleShape).then(if (selected) Modifier.border(2.dp, Color.White, CircleShape) else Modifier)
      .padding(if (selected) 4.dp else 2.dp).clip(CircleShape).background(color)
      .border(1.5.dp, Color.White.copy(alpha = 0.85f), CircleShape)
      .clickable(role = Role.RadioButton, onClickLabel = desc, onClick = onClick),
  )
}

/** The hint chip above the bottom buttons ("長按圖可以看原圖"). */
@Composable
fun Hint(text: String, modifier: Modifier = Modifier, action: String? = null, onAction: () -> Unit = {}) {
  Row(
    modifier.clip(RoundedCornerShape(16.dp)).background(Ed.float.copy(alpha = 0.92f)).padding(horizontal = 14.dp, vertical = 8.dp),
    verticalAlignment = Alignment.CenterVertically,
  ) {
    Text(text, color = Ed.textVariant, fontSize = 13.sp)
    if (action != null) {
      Text(action, color = Ed.inversePrimary, fontSize = 13.sp, fontWeight = FontWeight.Bold, modifier = Modifier.padding(start = 12.dp).clickable(onClick = onAction))
    }
  }
}
