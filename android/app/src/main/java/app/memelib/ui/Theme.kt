package app.memelib.ui

import android.os.Build
import android.provider.Settings
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp

/** Tonal scheme around the seed #3B6FD8 (blue) with a teal tertiary taken from the launcher icon's gradient end. */
private val Light = lightColorScheme(
  primary = Color(0xFF2F5FC9),
  onPrimary = Color(0xFFFFFFFF),
  primaryContainer = Color(0xFFDAE2FF),
  onPrimaryContainer = Color(0xFF0E2C6B),
  inversePrimary = Color(0xFFB2C5FF),
  secondary = Color(0xFF575E71),
  onSecondary = Color(0xFFFFFFFF),
  secondaryContainer = Color(0xFFDCE2F9),
  onSecondaryContainer = Color(0xFF3F4759),
  tertiary = Color(0xFF006878),
  onTertiary = Color(0xFFFFFFFF),
  tertiaryContainer = Color(0xFFA9EDFF),
  onTertiaryContainer = Color(0xFF004E5B),
  error = Color(0xFFBA1A1A),
  onError = Color(0xFFFFFFFF),
  errorContainer = Color(0xFFFFDAD6),
  onErrorContainer = Color(0xFF93000A),
  background = Color(0xFFF8F9FF),
  onBackground = Color(0xFF1A1B21),
  surface = Color(0xFFF8F9FF),
  onSurface = Color(0xFF1A1B21),
  surfaceVariant = Color(0xFFE1E2EC),
  onSurfaceVariant = Color(0xFF44464F),
  surfaceTint = Color(0xFF2F5FC9),
  inverseSurface = Color(0xFF2F3036),
  inverseOnSurface = Color(0xFFF1F0F7),
  outline = Color(0xFF757780),
  outlineVariant = Color(0xFFC5C6D0),
  scrim = Color(0xFF000000),
  surfaceBright = Color(0xFFF8F9FF),
  surfaceDim = Color(0xFFD9D9E0),
  surfaceContainerLowest = Color(0xFFFFFFFF),
  surfaceContainerLow = Color(0xFFF2F3FA),
  surfaceContainer = Color(0xFFECEDF5),
  surfaceContainerHigh = Color(0xFFE6E8F0),
  surfaceContainerHighest = Color(0xFFE0E2EA),
)

private val Dark = darkColorScheme(
  primary = Color(0xFFB2C5FF),
  onPrimary = Color(0xFF002B73),
  primaryContainer = Color(0xFF1D47A8),
  onPrimaryContainer = Color(0xFFDAE2FF),
  inversePrimary = Color(0xFF2F5FC9),
  secondary = Color(0xFFC0C6DC),
  onSecondary = Color(0xFF2A3042),
  secondaryContainer = Color(0xFF404659),
  onSecondaryContainer = Color(0xFFDCE2F9),
  tertiary = Color(0xFF80D3E8),
  onTertiary = Color(0xFF00363F),
  tertiaryContainer = Color(0xFF004E5A),
  onTertiaryContainer = Color(0xFFA9EDFF),
  error = Color(0xFFFFB4AB),
  onError = Color(0xFF690005),
  errorContainer = Color(0xFF93000A),
  onErrorContainer = Color(0xFFFFDAD6),
  background = Color(0xFF111318),
  onBackground = Color(0xFFE2E2E9),
  surface = Color(0xFF111318),
  onSurface = Color(0xFFE2E2E9),
  surfaceVariant = Color(0xFF44464F),
  onSurfaceVariant = Color(0xFFC5C6D0),
  surfaceTint = Color(0xFFB2C5FF),
  inverseSurface = Color(0xFFE2E2E9),
  inverseOnSurface = Color(0xFF2F3036),
  outline = Color(0xFF8F9099),
  outlineVariant = Color(0xFF44464F),
  scrim = Color(0xFF000000),
  surfaceBright = Color(0xFF37393E),
  surfaceDim = Color(0xFF111318),
  surfaceContainerLowest = Color(0xFF0C0E13),
  surfaceContainerLow = Color(0xFF1A1B21),
  surfaceContainer = Color(0xFF1E1F25),
  surfaceContainerHigh = Color(0xFF282A2F),
  surfaceContainerHighest = Color(0xFF33353A),
)

private val MemeShapes = Shapes(
  extraSmall = RoundedCornerShape(8.dp),
  small = RoundedCornerShape(12.dp),
  medium = RoundedCornerShape(16.dp),
  large = RoundedCornerShape(24.dp),
  extraLarge = RoundedCornerShape(28.dp),
)

/** True when the system's "Remove animations" is on: motion then becomes a plain fade or an instant change. */
val LocalReduceMotion = staticCompositionLocalOf { false }

@Composable
fun MemeTheme(
  darkTheme: Boolean = isSystemInDarkTheme(),
  dynamicColor: Boolean = true,
  content: @Composable () -> Unit,
) {
  val context = LocalContext.current
  val scheme = when {
    dynamicColor && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S ->
      if (darkTheme) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
    darkTheme -> Dark
    else -> Light
  }
  val reduceMotion = remember(context) {
    Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
  }
  CompositionLocalProvider(LocalReduceMotion provides reduceMotion) {
    MaterialTheme(colorScheme = scheme, shapes = MemeShapes, content = content)
  }
}
