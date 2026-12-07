package app.memelib.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import app.memelib.R
import app.memelib.data.Blobs
import app.memelib.model.MediaKind
import app.memelib.model.Meme
import app.memelib.model.Snippet
import coil3.compose.AsyncImage
import java.io.File

val LocalBlobs = staticCompositionLocalOf<Blobs> { error("LocalBlobs not provided") }

/**
 * How an image file is drawn. The app uses Coil; screenshot tests swap in a synchronous decoder, because Coil loads
 * asynchronously and a screenshot taken before it finishes would show empty cells.
 */
interface ImageRenderer {
  @Composable
  fun Render(file: File, description: String, modifier: Modifier, scale: ContentScale)
}

val CoilRenderer: ImageRenderer = object : ImageRenderer {
  @Composable
  override fun Render(file: File, description: String, modifier: Modifier, scale: ContentScale) {
    AsyncImage(model = file, contentDescription = description, modifier = modifier, contentScale = scale)
  }
}

val LocalImageRenderer = staticCompositionLocalOf { CoilRenderer }

/** The file to draw: the thumbnail when it exists, else the original; null when neither is on this phone yet. */
@Composable
fun rememberImageFile(m: Meme, full: Boolean = false): File? {
  val blobs = LocalBlobs.current
  return remember(m.sha256, full) {
    val original = blobs.original(m)
    val thumb = blobs.thumb(m)
    when {
      full && original.isFile -> original
      thumb.isFile -> thumb
      original.isFile -> original
      else -> null
    }
  }
}

@Composable
fun MemeImage(m: Meme, modifier: Modifier = Modifier, full: Boolean = false, scale: ContentScale = ContentScale.Crop) {
  val file = rememberImageFile(m, full)
  if (file == null) {
    Box(modifier.background(MaterialTheme.colorScheme.surfaceContainerHigh), contentAlignment = Alignment.Center) {
      Icon(painterResource(R.drawable.ic_cloud), null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
  } else {
    LocalImageRenderer.current.Render(file, titleOf(m), modifier, scale)
  }
}

@Composable
fun SectionLabel(text: String, modifier: Modifier = Modifier) {
  Text(
    text, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary,
    modifier = modifier.padding(top = 20.dp, bottom = 8.dp),
  )
}

@Composable
fun Pill(label: String, selected: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier, icon: Int? = null) {
  FilterChip(
    selected = selected,
    onClick = onClick,
    modifier = modifier,
    label = { Text(label, maxLines = 1) },
    leadingIcon = icon?.let { { Icon(painterResource(it), null, Modifier.size(18.dp)) } },
    shape = MaterialTheme.shapes.small,
    border = FilterChipDefaultsBorder(selected),
  )
}

@Composable
private fun FilterChipDefaultsBorder(selected: Boolean): BorderStroke? =
  if (selected) null else BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant)

/** Text with the matching parts marked: the container colours of the tertiary role, no fixed yellow. */
@Composable
fun HighlightedText(s: Snippet, modifier: Modifier = Modifier, color: Color = MaterialTheme.colorScheme.onSurface) {
  val mark = SpanStyle(
    background = MaterialTheme.colorScheme.tertiaryContainer,
    color = MaterialTheme.colorScheme.onTertiaryContainer,
  )
  val text = remember(s, mark) {
    buildAnnotatedString {
      var at = 0
      for (r in s.highlights) {
        append(s.text.substring(at, r.first))
        withStyle(mark) { append(s.text.substring(r.first, r.last + 1)) }
        at = r.last + 1
      }
      append(s.text.substring(at))
    }
  }
  Text(text, modifier, style = MaterialTheme.typography.labelMedium, color = color, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

/**
 * One picture in a grid. The aspect ratio comes from the stored size, so cells keep their place while images load. The
 * picture is fitted, never cropped: a meme's caption sits at its edges, so a square search cell or a ratio outside the
 * wall's range shows bands of the cell colour instead of cutting the text off.
 */
@Composable
fun MemeTile(
  m: Meme,
  modifier: Modifier = Modifier,
  selected: Boolean? = null,
  square: Boolean = false,
  snippet: Snippet? = null,
  /** The original is still on the computer: a cloud badge in the corner. */
  remote: Boolean = false,
  /** Out of reach right now (offline and only on the computer): drawn faded. */
  faded: Boolean = false,
) {
  val ratio = if (square) 1f else (m.facts.width.toFloat() / m.facts.height.toFloat()).coerceIn(0.62f, 1.6f)
  val shape = MaterialTheme.shapes.small
  Box(modifier.clip(shape).background(MaterialTheme.colorScheme.surfaceContainerHigh)) {
    Column {
      // Badges sit on the picture, not on the search snippet under it.
      Box {
        MemeImage(m, Modifier.fillMaxWidth().aspectRatioOf(ratio), scale = ContentScale.Fit)
        if (faded) Box(Modifier.matchParentSize().background(MaterialTheme.colorScheme.surface.copy(alpha = 0.55f)))
        if (remote) {
          Box(
            Modifier.align(Alignment.TopStart).padding(8.dp).size(28.dp).clip(CircleShape)
              .background(MaterialTheme.colorScheme.surface.copy(alpha = 0.85f)),
            contentAlignment = Alignment.Center,
          ) {
            Icon(painterResource(R.drawable.ic_cloud), "原圖還在電腦上", Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
          }
        }
        if (m.facts.kind == MediaKind.GIF) {
          Text(
            "GIF", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSecondaryContainer,
            modifier = Modifier.align(Alignment.BottomStart).padding(8.dp).clip(RoundedCornerShape(6.dp))
              .background(MaterialTheme.colorScheme.secondaryContainer).padding(horizontal = 6.dp, vertical = 2.dp),
          )
        }
      }
      if (snippet != null) {
        Box(
          Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainerHighest).padding(horizontal = 8.dp, vertical = 5.dp),
        ) { HighlightedText(snippet) }
      }
    }
    if (m.favorite) {
      Icon(
        painterResource(R.drawable.ic_star_filled), null, tint = MaterialTheme.colorScheme.primary,
        modifier = Modifier.align(Alignment.TopEnd).padding(8.dp).size(16.dp),
      )
    }
    if (selected != null) {
      if (selected) Box(Modifier.matchParentSize().background(MaterialTheme.colorScheme.primary.copy(alpha = 0.18f)))
      Box(
        Modifier.align(Alignment.TopStart).padding(8.dp).size(24.dp).clip(CircleShape)
          .background(if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surface.copy(alpha = 0.7f)),
        contentAlignment = Alignment.Center,
      ) {
        if (selected) Icon(painterResource(R.drawable.ic_check), null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onPrimary)
      }
    }
  }
}

private fun Modifier.aspectRatioOf(r: Float): Modifier = this.then(Modifier.aspectRatio(r))

@Composable
fun EmptyState(title: String, hint: String? = null, action: String? = null, onAction: () -> Unit = {}, modifier: Modifier = Modifier) {
  Column(modifier.fillMaxSize().padding(32.dp), verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally) {
    Icon(painterResource(R.drawable.ic_image), null, Modifier.size(48.dp), tint = MaterialTheme.colorScheme.outline)
    Text(title, style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(top = 16.dp), textAlign = TextAlign.Center)
    if (hint != null) {
      Text(
        hint, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(top = 8.dp), textAlign = TextAlign.Center,
      )
    }
    if (action != null) TextButton(onAction, Modifier.padding(top = 8.dp)) { Text(action) }
  }
}

@Composable
fun Dot(color: Color, modifier: Modifier = Modifier) {
  Box(modifier.size(8.dp).clip(CircleShape).background(color))
}

@Composable
fun TitleRow(title: String, modifier: Modifier = Modifier, leading: @Composable () -> Unit = {}, trailing: @Composable () -> Unit = {}) {
  Row(modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
    leading()
    Text(title, style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f).padding(horizontal = 8.dp), maxLines = 1)
    trailing()
  }
}

@Composable
fun Ico(@androidx.annotation.DrawableRes id: Int, desc: String?, modifier: Modifier = Modifier, tint: Color = androidx.compose.material3.LocalContentColor.current) {
  Icon(painterResource(id), desc, modifier, tint)
}
