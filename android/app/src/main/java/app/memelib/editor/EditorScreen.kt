package app.memelib.editor

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateRotation
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.scale
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke as DrawStroke
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.memelib.R
import app.memelib.model.Meme
import app.memelib.model.MemeId
import app.memelib.model.TagId
import app.memelib.ui.MemeImage
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** What the screen draws besides the state: bitmaps rendered in the background and facts the state does not hold. */
data class EditorView(
  /** The base with the pixel ops applied, at working resolution (text is drawn live on top). */
  val preview: Bitmap? = null,
  /** In crop mode: the canvas before this crop's frame (earlier ops, then this draft's flips, turns and angle). */
  val cropSource: Bitmap? = null,
  /** The untouched base, shown while the canvas is held down. */
  val original: Bitmap? = null,
  /** A long job (removing text) with what it says while it runs. */
  val busy: String? = null,
  /** The last text removal had a busy background (the desktop's "背景太複雜"). */
  val roughErase: Boolean = false,
  /** Recognised lines of text, as canvas fractions, that erase mode can select whole. */
  val ocrBoxes: List<NRect> = emptyList(),
  /** Pictures the collage tray offers. */
  val library: List<Meme> = emptyList(),
  /** The base is an animated GIF: the phone saves its first frame. */
  val gif: Boolean = false,
  /** A picture's width and height, for turning a drag inside a collage cell into its pan. */
  val pictureSize: (MemeId) -> Pair<Int, Int>? = { null },
)

data class SaveSheetUi(
  val tags: List<TagId> = emptyList(),
  val chosen: Set<TagId> = emptySet(),
  val sizeLabel: String? = null,
  val shareAfter: Boolean = true,
  val saving: Boolean = false,
)

class EditorActions(
  val onState: (EditorState) -> Unit = {},
  val onClose: () -> Unit = {},
  val onDiscard: () -> Unit = {},
  val onKeepEditing: () -> Unit = {},
  val onCopy: () -> Unit = {},
  val onOpenSave: () -> Unit = {},
  val onSave: () -> Unit = {},
  val onToggleShare: (Boolean) -> Unit = {},
  val onToggleTag: (TagId) -> Unit = {},
  val onNewTag: () -> Unit = {},
  val onPick: (Meme) -> Unit = {},
  val onDismissRough: () -> Unit = {},
)

/**
 * The phone editor, laid out like a story editor: dark, picture in the middle, round tools on top, "複製" and "另存新圖"
 * always at the bottom of the main and collage screens. Stateless: everything comes in through [state] and [view].
 */
@Composable
fun EditorScreen(
  state: EditorState,
  view: EditorView,
  fonts: FontBook,
  actions: EditorActions,
  saveSheet: SaveSheetUi? = null,
  confirmDiscard: Boolean = false,
) {
  EditorTheme {
    Box(Modifier.fillMaxSize().background(Ed.bg).statusBarsPadding().navigationBarsPadding()) {
      when (val mode = state.mode) {
        Mode.Main -> MainMode(state, view, fonts, actions, sheetOpen = saveSheet != null)
        is Mode.Typing -> TypingMode(state, mode, view, fonts, actions)
        is Mode.Cropping -> CropMode(state, mode, view, actions)
        is Mode.Collaging -> CollageMode(state, mode, view, fonts, actions)
        is Mode.Erasing -> EraseMode(state, mode, view, fonts, actions)
      }
      view.busy?.let { Busy(it) }
      saveSheet?.let { SaveSheet(it, view, actions) }
    }
    if (confirmDiscard) DiscardDialog(state, actions)
  }
}

@Composable
private fun TopBar(content: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit) {
  Row(Modifier.fillMaxWidth().height(64.dp).padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp), content = content)
}

@Composable
private fun UndoRedo(state: EditorState, actions: EditorActions) {
  RoundTool(R.drawable.ic_undo, "復原", { actions.onState(state.undo()) }, size = 40.dp, enabled = state.session.canUndo)
  RoundTool(R.drawable.ic_redo, "重做", { actions.onState(state.redo()) }, size = 40.dp, enabled = state.session.canRedo)
}

@Composable
private fun BottomButtons(actions: EditorActions, enabled: Boolean) {
  Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
    EdPill("複製", PillKind.LIGHT, actions.onCopy, Modifier.weight(1f), leading = R.drawable.ic_copy, enabled = enabled, height = 52.dp)
    EdPill("另存新圖", PillKind.PRIMARY, actions.onOpenSave, Modifier.weight(1.4f), trailing = R.drawable.ic_chevron, enabled = enabled, height = 52.dp)
  }
}

@Composable
private fun AaGlyph(size: Int = 15) = Text("Aa", color = Color.White, fontWeight = FontWeight.Bold, fontSize = size.sp)

/** The picture fitted into the stage; [overlay] draws on top in the picture's own box (its size is the displayed picture). */
@Composable
private fun Stage(
  bitmap: Bitmap?,
  modifier: Modifier = Modifier,
  aspect: Float? = null,
  dim: Boolean = false,
  overlay: @Composable (w: Float, h: Float) -> Unit = { _, _ -> },
) {
  BoxWithConstraints(modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp), contentAlignment = Alignment.Center) {
    val ratio = aspect ?: bitmap?.let { it.width.toFloat() / it.height } ?: 1f
    val boxRatio = maxWidth / maxHeight
    val (w, h) = if (ratio > boxRatio) maxWidth to maxWidth / ratio else maxHeight * ratio to maxHeight
    Box(Modifier.size(w, h)) {
      val image = remember(bitmap) { bitmap?.asImageBitmap() }
      if (image != null) Image(image, null, Modifier.fillMaxSize(), contentScale = ContentScale.FillBounds)
      if (dim) Box(Modifier.fillMaxSize().background(Ed.dim))
      val density = LocalDensity.current
      with(density) { overlay(w.toPx(), h.toPx()) }
    }
  }
}

@Composable
private fun TextLayers(layers: List<TextLayer>, fonts: FontBook, modifier: Modifier = Modifier) {
  Canvas(modifier.fillMaxSize()) {
    drawIntoCanvas { c -> layers.forEach { TextPainter.draw(c.nativeCanvas, fonts, it, size.width, size.height) } }
  }
}

// Main

@Composable
private fun MainMode(state: EditorState, view: EditorView, fonts: FontBook, actions: EditorActions, sheetOpen: Boolean) {
  var dragging by remember { mutableStateOf<TextLayer?>(null) }
  var guides by remember { mutableStateOf(Guides()) }
  var trashHot by remember { mutableStateOf(false) }
  var showOriginal by remember { mutableStateOf(false) }
  var stageOrigin by remember { mutableStateOf(Offset.Zero) }
  var trashCentre by remember { mutableStateOf(Offset(-1e6f, -1e6f)) }
  val trashRadius = with(LocalDensity.current) { 64.dp.toPx() }
  val current by rememberUpdatedState(state)

  Column(Modifier.fillMaxSize()) {
    TopBar {
      RoundTool(R.drawable.ic_close, "關閉", actions.onClose)
      Spacer(Modifier.weight(1f))
      if (dragging == null) UndoRedo(state, actions)
    }
    Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp).alpha(if (dragging == null) 1f else 0f), horizontalArrangement = Arrangement.SpaceAround) {
      LabeledTool("加字", { actions.onState(state.startText()) }) { AaGlyph() }
      LabeledTool("裁切", { actions.onState(state.startCrop()) }) { Icon(painterResource(R.drawable.ic_crop), null, Modifier.size(22.dp), tint = Color.White) }
      LabeledTool("拼圖", { actions.onState(state.startCollage()) }) { Icon(painterResource(R.drawable.ic_collage), null, Modifier.size(22.dp), tint = Color.White) }
      LabeledTool("去掉原字", { actions.onState(state.startErase()) }) { Icon(painterResource(R.drawable.ic_wand), null, Modifier.size(22.dp), tint = Color.White) }
    }
    Box(Modifier.weight(1f).fillMaxWidth()) {
      Stage(if (showOriginal) view.original else view.preview, Modifier.fillMaxSize(), dim = sheetOpen) { w, h ->
        val layers = if (showOriginal) emptyList() else state.scene.layers.map { if (it.id == dragging?.id) dragging!! else it }
        TextLayers(layers, fonts)
        Canvas(Modifier.fillMaxSize()) {
          val blue = Ed.primary
          if (guides.vertical) drawLine(blue, Offset(size.width / 2, 0f), Offset(size.width / 2, size.height), 2.dp.toPx())
          if (guides.horizontal) drawLine(blue, Offset(0f, size.height / 2), Offset(size.width, size.height / 2), 2.dp.toPx())
        }
        val slop = with(LocalDensity.current) { 12.dp.toPx() }
        val longPress = LocalViewConfiguration.current.longPressTimeoutMillis
        Box(
          Modifier.fillMaxSize().onGloballyPositioned { stageOrigin = it.positionInRoot() }.pointerInput(w, h) {
            awaitEachGesture {
              val down = awaitFirstDown()
              val s = current
              val hitLayer = s.scene.layers.lastOrNull { TextPainter.hit(fonts, it, w, h, down.position.x, down.position.y, slop) }
              if (hitLayer != null) {
                var live: TextLayer = hitLayer
                var moved = false
                var last = down.position
                while (true) {
                  val event = awaitPointerEvent()
                  if (event.changes.none { it.pressed }) break
                  val pan = event.calculatePan()
                  val zoom = event.calculateZoom()
                  val rot = event.calculateRotation()
                  if (!moved && (hypot(pan.x, pan.y) > 0f || zoom != 1f || rot != 0f)) moved = true
                  val raw = Pt(live.pos.x + pan.x / w, live.pos.y + pan.y / h)
                  val (snapped, g) = EditorState.snap(raw)
                  live = live.copy(pos = if (event.changes.size == 1) snapped else raw, scale = live.scale * zoom, rotation = live.rotation + rot).clamped()
                  guides = if (event.changes.size == 1) g else Guides()
                  last = event.changes.first().position
                  trashHot = (stageOrigin + last - trashCentre).getDistance() < trashRadius
                  if (moved) dragging = live
                  event.changes.forEach { if (it.positionChange() != Offset.Zero) it.consume() }
                }
                val overTrash = trashHot
                dragging = null
                guides = Guides()
                trashHot = false
                when {
                  !moved -> actions.onState(s.editText(hitLayer.id))
                  overTrash -> actions.onState(s.removeText(hitLayer.id))
                  else -> actions.onState(s.moveText(live))
                }
              } else {
                val up = withTimeoutOrNull(longPress) { waitForUpOrCancellation() }
                if (up != null) {
                  actions.onState(s.startText(Pt((up.position.x / w).coerceIn(0.05f, 0.95f), (up.position.y / h).coerceIn(0.05f, 0.95f))))
                } else {
                  showOriginal = true
                  waitForUpOrCancellation()
                  showOriginal = false
                }
              }
            }
          }.semantics { contentDescription = "編輯中的圖：點一下加字，按住看原圖" },
        )
      }
      if (dragging != null) {
        // Over the stage rather than in the bottom bar, so the picture does not move when a drag starts.
        Box(
          Modifier.align(Alignment.BottomCenter).padding(bottom = 12.dp).size(64.dp).scale(if (trashHot) 1.2f else 1f).clip(CircleShape)
            .background(if (trashHot) Ed.trash else Ed.float)
            .onGloballyPositioned { trashCentre = it.positionInRoot() + Offset(it.size.width / 2f, it.size.height / 2f) },
          contentAlignment = Alignment.Center,
        ) { Icon(painterResource(R.drawable.ic_trash), "垃圾桶", Modifier.size(26.dp), tint = Color.White) }
      }
      Column(Modifier.align(Alignment.BottomCenter).padding(bottom = 8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        when {
          dragging != null -> Unit
          showOriginal -> Hint("原圖")
          view.roughErase -> Hint("背景太複雜，補起來會糊；可以改用底框字蓋住", action = "知道了", onAction = actions.onDismissRough)
          view.gif -> Hint("動圖在手機上另存會變成靜態的第一格")
          state.session.all.isEmpty() && state.session.base == state.initial -> Hint("長按圖可以看原圖")
        }
      }
    }
    Box(Modifier.fillMaxWidth().height(76.dp), contentAlignment = Alignment.Center) {
      if (dragging != null) {
        Text(if (trashHot) "放開就刪除這段字" else "拖到垃圾桶刪除", color = Ed.textVariant, fontSize = 13.sp)
      } else {
        BottomButtons(actions, enabled = view.busy == null && view.preview != null)
      }
    }
  }
}

// Typing

@Composable
private fun TypingMode(state: EditorState, mode: Mode.Typing, view: EditorView, fonts: FontBook, actions: EditorActions) {
  val focus = remember { FocusRequester() }
  var value by remember(mode.draft.id) { mutableStateOf(TextFieldValue(mode.draft.text, TextRange(mode.draft.text.length))) }
  LaunchedEffect(mode.draft.id) { runCatching { focus.requestFocus() } }
  val draft = mode.draft
  Column(Modifier.fillMaxSize().imePadding()) {
    TopBar {
      RoundTool(null, "字的樣式：${styleLabel(draft.style)}", { actions.onState(state.updateDraft { it.copy(style = it.style.next()) }) }, size = 40.dp, on = draft.style != TextStyle.PLAIN) {
        StyleGlyph(draft.style)
      }
      RoundTool(alignIcon(draft.align), "對齊", { actions.onState(state.updateDraft { it.copy(align = it.align.next()) }) }, size = 40.dp)
      Box(
        Modifier.padding(start = 4.dp).size(30.dp).clip(CircleShape)
          .background(Brush.sweepGradient(listOf(Color(0xFFFF453A), Color(0xFFFFD60A), Color(0xFF32D74B), Color(0xFF3B6FD8), Color(0xFFBF5AF2), Color(0xFFFF453A))))
          .border(if (mode.moreColours) 2.dp else 0.dp, Color.White, CircleShape)
          .clickable { actions.onState(state.typingPanel(moreColours = !mode.moreColours)) }
          .semantics { contentDescription = "更多顏色" },
      )
      Spacer(Modifier.weight(1f))
      EdPill("完成", PillKind.WHITE, { actions.onState(state.finishTyping()) }, height = 40.dp)
    }
    Box(Modifier.weight(1f).fillMaxWidth()) {
      Stage(view.preview, Modifier.fillMaxSize()) { w, h ->
        TextLayers(state.layersUnderDraft, fonts)
        Box(Modifier.fillMaxSize().background(Ed.dim))
        Canvas(Modifier.fillMaxSize()) {
          drawIntoCanvas { c -> TextPainter.draw(c.nativeCanvas, fonts, draft, size.width, size.height) }
          val (top, bottom) = TextPainter.caret(fonts, draft.copy(text = draft.text.ifEmpty { " " }), size.width, size.height)
          drawLine(Ed.primary, Offset(top[0], top[1]), Offset(bottom[0], bottom[1]), 2.5.dp.toPx(), StrokeCap.Round)
        }
        if (mode.eyedropper) {
          Box(
            Modifier.fillMaxSize().pointerInput(view.preview) {
              detectTapGestures { p ->
                val bmp = view.preview ?: return@detectTapGestures
                val px = bmp.getPixel((p.x / w * bmp.width).toInt().coerceIn(0, bmp.width - 1), (p.y / h * bmp.height).toInt().coerceIn(0, bmp.height - 1))
                actions.onState(state.updateDraft { it.copy(color = Rgba(px or (0xFF shl 24))) }.typingPanel())
              }
            },
          )
        }
      }
      SizeSlider(draft.size, { s -> actions.onState(state.updateDraft { it.copy(size = s) }) }, Modifier.align(Alignment.CenterStart).padding(start = 10.dp))
      if (mode.eyedropper) Hint("點圖上的顏色", Modifier.align(Alignment.TopCenter).padding(top = 8.dp))
    }
    BasicTextField(
      value = value,
      onValueChange = { v -> value = v; actions.onState(state.updateDraft { it.copy(text = v.text) }) },
      modifier = Modifier.size(1.dp).alpha(0f).focusRequester(focus),
    )
    FontRow(draft.font, fonts) { f -> actions.onState(state.updateDraft { it.copy(font = f) }) }
    if (mode.moreColours) {
      HueStrip { c -> actions.onState(state.updateDraft { it.copy(color = c) }) }
    } else {
      Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
        Ed.swatches.forEach { c -> Swatch(Color(c.argb), draft.color == c, { actions.onState(state.updateDraft { it.copy(color = c) }) }, c.toString()) }
        Box(
          Modifier.size(36.dp).clip(CircleShape).background(if (mode.eyedropper) Color.White else Color.Transparent)
            .border(1.5.dp, Color.White, CircleShape).clickable { actions.onState(state.typingPanel(eyedropper = !mode.eyedropper)) },
          contentAlignment = Alignment.Center,
        ) { Icon(painterResource(R.drawable.ic_drop), "從圖上取色", Modifier.size(18.dp), tint = if (mode.eyedropper) Ed.surfaceDark else Color.White) }
      }
    }
  }
}

private fun styleLabel(s: TextStyle) = when (s) {
  TextStyle.OUTLINE -> "描邊"
  TextStyle.BOX -> "底框"
  TextStyle.PLAIN -> "純字"
}

private fun alignIcon(a: Align) = when (a) {
  Align.LEFT -> R.drawable.ic_align_left
  Align.CENTER -> R.drawable.ic_align_center
  Align.RIGHT -> R.drawable.ic_align_right
}

@Composable
private fun StyleGlyph(style: TextStyle) {
  when (style) {
    TextStyle.OUTLINE -> Box(contentAlignment = Alignment.Center) {
      Text("A", color = Ed.surfaceDark, fontWeight = FontWeight.Black, fontSize = 18.sp, style = androidx.compose.ui.text.TextStyle(drawStyle = androidx.compose.ui.graphics.drawscope.Stroke(width = 5f)))
      Text("A", color = Color.White, fontWeight = FontWeight.Black, fontSize = 18.sp)
    }
    TextStyle.BOX -> Box(Modifier.clip(RoundedCornerShape(5.dp)).background(Ed.surfaceDark).padding(horizontal = 5.dp)) {
      Text("A", color = Color.White, fontWeight = FontWeight.Black, fontSize = 16.sp)
    }
    TextStyle.PLAIN -> Text("A", color = Color.White, fontWeight = FontWeight.Black, fontSize = 18.sp)
  }
}

@Composable
private fun FontRow(current: FontId, fonts: FontBook, onPick: (FontId) -> Unit) {
  val offered = if (current in FontBook.ON_PHONE) FontBook.ON_PHONE else listOf(current) + FontBook.ON_PHONE
  Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
    offered.forEach { f ->
      val family = remember(f) { FontFamily(fonts.typeface(f)) }
      val label = if (f in FontBook.ON_PHONE) f.label else "${f.label}（電腦字型）"
      OptionPill(label, f == current, { onPick(f) }, family = family)
    }
  }
}

@Composable
private fun HueStrip(onPick: (Rgba) -> Unit) {
  val stops = listOf(0xFFFFFFFF, 0xFFFF453A, 0xFFFF9F0A, 0xFFFFD60A, 0xFF32D74B, 0xFF64D2FF, 0xFF3B6FD8, 0xFFBF5AF2, 0xFFFF6FB5, 0xFF111111)
  Box(
    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp).height(28.dp).clip(RoundedCornerShape(14.dp))
      .background(Brush.horizontalGradient(stops.map { Color(it) }))
      .pointerInput(Unit) {
        fun pick(x: Float) {
          val t = (x / size.width).coerceIn(0f, 1f) * (stops.size - 1)
          val i = t.toInt().coerceAtMost(stops.size - 2)
          val f = t - i
          val a = stops[i].toInt()
          val b = stops[i + 1].toInt()
          fun mix(s: Int) = ((((a shr s) and 0xFF) * (1 - f) + ((b shr s) and 0xFF) * f).roundToInt() shl s)
          onPick(Rgba((0xFF shl 24) or mix(16) or mix(8) or mix(0)))
        }
        detectTapGestures { pick(it.x) }
      }
      .semantics { contentDescription = "顏色條" },
  )
}

/** The left-side vertical size slider: a tapering track, bigger at the top. */
@Composable
private fun SizeSlider(value: Float, onChange: (Float) -> Unit, modifier: Modifier = Modifier) {
  val lo = 0.02f
  val hi = 0.25f
  Box(
    modifier.width(32.dp).height(240.dp).pointerInput(Unit) {
      fun set(y: Float) = onChange(hi - (y / size.height).coerceIn(0f, 1f) * (hi - lo))
      awaitEachGesture {
        val down = awaitFirstDown()
        set(down.position.y)
        while (true) {
          val e = awaitPointerEvent()
          val c = e.changes.firstOrNull() ?: break
          if (!c.pressed) break
          set(c.position.y)
          c.consume()
        }
      }
    }.semantics { contentDescription = "字的大小" },
  ) {
    Canvas(Modifier.fillMaxSize()) {
      val cx = size.width / 2
      val track = Path().apply {
        moveTo(cx - 6.dp.toPx(), 0f); lineTo(cx + 6.dp.toPx(), 0f)
        lineTo(cx + 1.5.dp.toPx(), size.height); lineTo(cx - 1.5.dp.toPx(), size.height); close()
      }
      drawPath(track, Brush.verticalGradient(listOf(Color.White.copy(alpha = 0.55f), Color.White.copy(alpha = 0.25f))))
      val y = (hi - value.coerceIn(lo, hi)) / (hi - lo) * size.height
      drawCircle(Color.White, 11.dp.toPx(), Offset(cx, y))
    }
  }
}

// Crop

@Composable
private fun CropMode(state: EditorState, mode: Mode.Cropping, view: EditorView, actions: EditorActions) {
  val src = view.cropSource
  val sw = src?.width ?: 1
  val sh = src?.height ?: 1
  val c = mode.draft
  val current by rememberUpdatedState(state)
  Column(Modifier.fillMaxSize()) {
    TopBar {
      EdPill("取消", PillKind.LIGHT, { actions.onState(state.back()) }, height = 40.dp)
      Spacer(Modifier.weight(1f))
      val canvasW = view.preview?.width ?: sw
      val canvasH = view.preview?.height ?: sh
      RoundTool(R.drawable.ic_rotate_left, "向左轉 90°", { actions.onState(state.rotateLeft(canvasW, canvasH)) }, size = 40.dp)
      RoundTool(R.drawable.ic_flip_h, "左右翻", { actions.onState(state.flipHorizontal()) }, size = 40.dp)
      RoundTool(R.drawable.ic_flip_v, "上下翻", { actions.onState(state.flipVertical()) }, size = 40.dp)
      EdPill("完成", PillKind.WHITE, { actions.onState(state.finishCrop()) }, height = 40.dp)
    }
    Box(Modifier.weight(1f).fillMaxWidth()) {
      Stage(src, Modifier.fillMaxSize()) { w, h ->
        val r = c.rect
        val handle = with(LocalDensity.current) { 28.dp.toPx() }
        Canvas(Modifier.fillMaxSize()) {
          val box = Rect(r.x * w, r.y * h, (r.x + r.w) * w, (r.y + r.h) * h)
          drawRect(Ed.dim, Offset.Zero, Size(w, box.top))
          drawRect(Ed.dim, Offset(0f, box.bottom), Size(w, h - box.bottom))
          drawRect(Ed.dim, Offset(0f, box.top), Size(box.left, box.height))
          drawRect(Ed.dim, Offset(box.right, box.top), Size(w - box.right, box.height))
          val grid = Color.White.copy(alpha = 0.5f)
          for (k in 1..2) {
            drawLine(grid, Offset(box.left + box.width * k / 3, box.top), Offset(box.left + box.width * k / 3, box.bottom), 1.dp.toPx())
            drawLine(grid, Offset(box.left, box.top + box.height * k / 3), Offset(box.right, box.top + box.height * k / 3), 1.dp.toPx())
          }
          drawRect(Color.White, box.topLeft, box.size, style = DrawStroke(2.dp.toPx()))
          corners(box, 18.dp.toPx(), 4.dp.toPx())
        }
        Box(
          Modifier.fillMaxSize().pointerInput(w, h) {
            awaitEachGesture {
              val down = awaitFirstDown()
              val start = (current.mode as? Mode.Cropping)?.draft ?: return@awaitEachGesture
              val r0 = start.rect
              val corner = listOf(0 to 0, 1 to 0, 0 to 1, 1 to 1).firstOrNull { (cx, cy) ->
                hypot(down.position.x - (r0.x + cx * r0.w) * w, down.position.y - (r0.y + cy * r0.h) * h) < handle
              }
              val inside = down.position.x / w in r0.x..(r0.x + r0.w) && down.position.y / h in r0.y..(r0.y + r0.h)
              if (corner == null && !inside) return@awaitEachGesture
              var total = Offset.Zero
              while (true) {
                val e = awaitPointerEvent()
                val ch = e.changes.firstOrNull() ?: break
                if (!ch.pressed) break
                total += ch.positionChange()
                ch.consume()
                val next = if (corner != null) {
                  resizeCorner(r0, corner, total.x / w, total.y / h, cropRatio(start.aspect, sw, sh))
                } else {
                  r0.copy(x = (r0.x + total.x / w).coerceIn(0f, 1f - r0.w), y = (r0.y + total.y / h).coerceIn(0f, 1f - r0.h))
                }
                val s = current
                actions.onState(if (corner != null && start.aspect == Aspect.ORIGINAL) s.setAspect(Aspect.FREE, sw, sh).setCropRect(next) else s.setCropRect(next))
              }
            }
          },
        )
      }
    }
    AngleDial(c.angle) { a -> actions.onState(current.setAngle(a)) }
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
      val canvasW = view.preview?.width ?: sw
      val canvasH = view.preview?.height ?: sh
      Aspect.entries.forEach { a -> OptionPill(a.label, c.aspect == a, { actions.onState(state.setAspect(a, canvasW, canvasH)) }) }
    }
    Box(Modifier.fillMaxWidth().padding(bottom = 14.dp, top = 2.dp), contentAlignment = Alignment.Center) {
      EdPill("重設", PillKind.LIGHT, { actions.onState(state.resetCrop()) }, height = 34.dp)
    }
  }
}

/** Width over height in canvas fractions that keeps the aspect's pixel ratio, or null when free. */
private fun cropRatio(aspect: Aspect, w: Int, h: Int): Float? = when (aspect) {
  Aspect.FREE -> null
  Aspect.ORIGINAL -> null
  else -> aspect.ratio!!.let { (a, b) -> (a.toFloat() / b) * h / w }
}

/** Drags one corner; the opposite corner stays put. A fixed ratio follows the horizontal movement. */
private fun resizeCorner(r: NRect, corner: Pair<Int, Int>, dx: Float, dy: Float, ratio: Float?): NRect {
  val min = 0.06f
  val ax = if (corner.first == 0) r.x + r.w else r.x
  val ay = if (corner.second == 0) r.y + r.h else r.y
  var nx = (if (corner.first == 0) r.x else r.x + r.w) + dx
  var ny = (if (corner.second == 0) r.y else r.y + r.h) + dy
  nx = nx.coerceIn(0f, 1f)
  ny = ny.coerceIn(0f, 1f)
  var w = max(abs(nx - ax), min)
  var h = max(abs(ny - ay), min)
  if (ratio != null) {
    h = w / ratio
    val roomX = if (corner.first == 0) ax else 1f - ax
    val roomY = if (corner.second == 0) ay else 1f - ay
    if (h > roomY) { h = roomY; w = h * ratio }
    if (w > roomX) { w = roomX; h = w / ratio }
  }
  val x = if (corner.first == 0) ax - w else ax
  val y = if (corner.second == 0) ay - h else ay
  return NRect(x.coerceIn(0f, 1f), y.coerceIn(0f, 1f), w.coerceAtMost(1f - x.coerceIn(0f, 1f)), h.coerceAtMost(1f - y.coerceIn(0f, 1f)))
}

private fun DrawScope.corners(box: Rect, len: Float, stroke: Float) {
  val pts = listOf(box.topLeft to Offset(1f, 1f), box.topRight to Offset(-1f, 1f), box.bottomLeft to Offset(1f, -1f), box.bottomRight to Offset(-1f, -1f))
  for ((p, d) in pts) {
    drawLine(Color.White, p, Offset(p.x + d.x * len, p.y), stroke, StrokeCap.Square)
    drawLine(Color.White, p, Offset(p.x, p.y + d.y * len), stroke, StrokeCap.Square)
  }
}

/** Tick-mark dial for the fine angle: dragging left turns the picture clockwise, like the mockup's ruler. */
@Composable
private fun AngleDial(angle: Float, onChange: (Float) -> Unit) {
  val perDegree = with(LocalDensity.current) { 6.dp.toPx() }
  val latest by rememberUpdatedState(angle)
  Column(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
    Canvas(
      Modifier.fillMaxWidth().height(36.dp).padding(horizontal = 48.dp).pointerInput(Unit) {
        detectHorizontalDragGestures { change, dx ->
          change.consume()
          onChange((latest - dx / perDegree).coerceIn(-45f, 45f))
        }
      }.semantics { contentDescription = "微調角度" },
    ) {
      val cx = size.width / 2
      val first = ((-cx / perDegree) + angle).toInt() - 1
      val last = ((cx / perDegree) + angle).toInt() + 1
      for (d in first..last) {
        if (d < -45 || d > 45) continue
        val x = cx + (d - angle) * perDegree
        val major = d % 5 == 0
        drawLine(Color.White.copy(alpha = if (major) 0.7f else 0.35f), Offset(x, size.height * if (major) 0.15f else 0.3f), Offset(x, size.height * 0.85f), 1.5.dp.toPx())
      }
      drawLine(Ed.primary, Offset(cx, 0f), Offset(cx, size.height), 3.dp.toPx(), StrokeCap.Round)
    }
    Text("${angle.roundToInt()}°", color = Color.White, fontSize = 13.sp)
  }
}

// Collage

@Composable
private fun CollageMode(state: EditorState, mode: Mode.Collaging, view: EditorView, fonts: FontBook, actions: EditorActions) {
  val collage = state.session.base as? Base.Collage ?: return
  val current by rememberUpdatedState(state)
  // Zoom and drag (stage pixels) of the gesture going on in the selected cell; drawn from the preview until the finger lifts.
  var live by remember { mutableStateOf<Pair<Float, Offset>?>(null) }
  val image = remember(view.preview) { view.preview?.asImageBitmap() }
  val slop = LocalViewConfiguration.current.touchSlop
  val longPress = LocalViewConfiguration.current.longPressTimeoutMillis
  Column(Modifier.fillMaxSize()) {
    TopBar {
      RoundTool(R.drawable.ic_close, "回到編輯", { actions.onState(state.finishCollage()) })
      Spacer(Modifier.weight(1f))
      UndoRedo(state, actions)
      RoundTool(null, "加字", { actions.onState(state.finishCollage().startText()) }) { AaGlyph(16) }
    }
    Box(Modifier.weight(1f).fillMaxWidth()) {
      Stage(view.preview, Modifier.fillMaxSize(), aspect = collage.width.toFloat() / collage.height) { w, h ->
        TextLayers(state.scene.layers, fonts)
        val rects = remember(collage) { Renderer.cellRects(collage) }
        val sx = w / collage.width
        val sy = h / collage.height
        val density = LocalDensity.current
        CellSwapArea(rects, sx, sy, { a, b -> actions.onState(current.swapCells(a, b)) }) {
        rects.forEachIndexed { i, r ->
          val left = with(density) { (r.left * sx).toDp() }
          val top = with(density) { (r.top * sy).toDp() }
          val cw = with(density) { (r.width() * sx).toDp() }
          val ch = with(density) { (r.height() * sy).toDp() }
          val selected = mode.selected == i
          val cell = collage.cells[i]
          val empty = cell == null
          val adjust = if (selected && cell != null) {
            Modifier.pointerInput(i, cell, sx, sy) {
              awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                // A second finger or a move before the long-press time adjusts the picture; holding still leaves the
                // long-press to the swap on the parent, and a lift is a tap.
                val start: Offset? = withTimeoutOrNull(longPress) {
                  var moved: Offset? = null
                  while (moved == null) {
                    val e = awaitPointerEvent()
                    val first = e.changes.firstOrNull { it.id == down.id }
                    if (first == null || !first.pressed) break
                    val d = first.position - down.position
                    if (e.changes.count { it.pressed } > 1) {
                      moved = Offset.Zero
                    } else if (d.getDistance() > slop) {
                      moved = d
                      first.consume()
                    }
                  }
                  moved
                }
                if (start == null) return@awaitEachGesture
                var zoom = cell.zoom
                var drag: Offset = start
                live = zoom to drag
                while (true) {
                  val e = awaitPointerEvent()
                  if (e.changes.none { it.pressed }) break
                  zoom = (zoom * e.calculateZoom()).coerceIn(1f, 8f)
                  drag += e.calculatePan()
                  live = zoom to drag
                  e.changes.forEach { if (it.positionChange() != Offset.Zero) it.consume() }
                }
                live = null
                val size = view.pictureSize(cell.meme)
                val pan = if (size == null) cell.pan
                else cell.copy(zoom = zoom).dragged(r.width() * sx, r.height() * sy, size.first.toFloat(), size.second.toFloat(), drag.x, drag.y)
                actions.onState(current.adjustCell(i, zoom, pan))
              }
            }
          } else Modifier
          Box(
            Modifier.offset(left, top).size(cw, ch)
              .then(if (selected) Modifier.border(3.dp, Ed.primary, RoundedCornerShape(4.dp)) else Modifier)
              .then(if (empty) Modifier.border(1.5.dp, Color(0xFF9A9DA6), RoundedCornerShape(4.dp)) else Modifier)
              .clickable { actions.onState(current.selectCell(i)) }
              .then(adjust)
              .semantics { contentDescription = "拼圖第 ${i + 1} 格" },
            contentAlignment = Alignment.Center,
          ) {
            val moving = live
            if (selected && cell != null && moving != null && image != null) {
              LiveCell(image, r, collage, cell, moving.first, moving.second)
            }
            if (empty) {
              Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Box(Modifier.size(32.dp).clip(CircleShape).background(Ed.primary), contentAlignment = Alignment.Center) {
                  Icon(painterResource(R.drawable.ic_add), null, Modifier.size(18.dp), tint = Color.White)
                }
                val dark = collage.bg.luma() < 0.5f
                Text("從下面挑一張", color = if (dark) Ed.textVariant else Color(0xFF44474F), fontSize = 13.sp, modifier = Modifier.padding(top = 6.dp))
              }
            } else if (selected && collage.cells.count { it != null } > 1) {
              Box(Modifier.align(Alignment.TopEnd).padding(6.dp).size(28.dp).clip(CircleShape).background(Color(0xCC111318)).clickable { actions.onState(current.clearCell(i)) }, contentAlignment = Alignment.Center) {
                Icon(painterResource(R.drawable.ic_close), "清空這格", Modifier.size(16.dp), tint = Color.White)
              }
            }
          }
        }
        }
      }
    }
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
      collage.cells.getOrNull(mode.selected)?.let { cell ->
        EdPill(if (cell.fit == Fit.CONTAIN) "填滿格子" else "顯示整張", PillKind.LIGHT, { actions.onState(state.toggleFit()) })
      }
      Layout.entries.forEach { l -> LayoutButton(l, collage.layout == l) { actions.onState(state.setLayout(l)) } }
      RoundTool(R.drawable.ic_gap, "間距 ${collage.gap}", { actions.onState(state.cycleGap()) })
      RoundTool(null, "底色", { actions.onState(state.cycleBackground()) }) {
        Box(Modifier.size(18.dp).clip(CircleShape).background(Color(collage.bg.argb)).border(1.dp, Color.White, CircleShape))
      }
    }
    val used = collage.cells.mapIndexedNotNull { i, c -> c?.let { it.meme to i + 1 } }.toMap()
    LazyRow(Modifier.fillMaxWidth().background(Ed.bar).padding(vertical = 8.dp), contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
      items(view.library, key = { it.id.value }) { m -> TrayThumb(m, used[m.id]) { actions.onPick(m) } }
    }
    BottomButtons(actions, enabled = view.busy == null && view.preview != null)
  }
}

/**
 * The cell while a drag or pinch is going on: its pixels from the current preview, moved by [drag] and scaled by the zoom change,
 * on the collage's background, with the zoom in the middle. Lifting the finger re-renders the collage properly.
 */
@Composable
private fun LiveCell(image: ImageBitmap, r: android.graphics.Rect, collage: Base.Collage, cell: Cell, zoom: Float, drag: Offset) {
  Canvas(Modifier.fillMaxSize().clipToBounds()) {
    drawRect(Color(collage.bg.argb))
    val k = image.width.toFloat() / collage.width
    val src = IntOffset((r.left * k).roundToInt().coerceIn(0, image.width - 1), (r.top * k).roundToInt().coerceIn(0, image.height - 1))
    val srcSize = IntSize(
      (r.width() * k).roundToInt().coerceIn(1, image.width - src.x),
      (r.height() * k).roundToInt().coerceIn(1, image.height - src.y),
    )
    val s = zoom / cell.zoom
    val w = size.width * s
    val h = size.height * s
    val at = IntOffset(((size.width - w) / 2 + drag.x).roundToInt(), ((size.height - h) / 2 + drag.y).roundToInt())
    drawImage(image, src, srcSize, at, IntSize(w.roundToInt(), h.roundToInt()))
  }
  Text("%.1f×".format(zoom), color = Color.White, fontSize = 15.sp, fontWeight = FontWeight.Bold, modifier = Modifier.clip(RoundedCornerShape(8.dp)).background(Color(0x99000000)).padding(horizontal = 8.dp, vertical = 2.dp))
}

/** Long-press a cell and drop it on another to swap the two pictures; taps still reach the cells inside. */
@Composable
private fun CellSwapArea(rects: List<android.graphics.Rect>, sx: Float, sy: Float, onSwap: (Int, Int) -> Unit, cells: @Composable () -> Unit) {
  fun cellAt(p: Offset) = rects.indexOfFirst { p.x / sx in it.left.toFloat()..it.right.toFloat() && p.y / sy in it.top.toFloat()..it.bottom.toFloat() }
  var from by remember { mutableStateOf(-1) }
  var at by remember { mutableStateOf(Offset.Zero) }
  Box(
    Modifier.fillMaxSize().pointerInput(rects, sx, sy) {
      detectDragGesturesAfterLongPress(
        onDragStart = { p -> from = cellAt(p); at = p },
        onDrag = { change, d -> change.consume(); at += d },
        onDragEnd = { val to = cellAt(at); if (from >= 0 && to >= 0) onSwap(from, to); from = -1 },
        onDragCancel = { from = -1 },
      )
    },
  ) { cells() }
}

@Composable
private fun LayoutButton(layout: Layout, selected: Boolean, onClick: () -> Unit) {
  Box(
    Modifier.size(48.dp).clip(RoundedCornerShape(10.dp)).background(Ed.tool)
      .then(if (selected) Modifier.border(2.dp, Color.White, RoundedCornerShape(10.dp)) else Modifier)
      .clickable(onClick = onClick).padding(9.dp).semantics { contentDescription = "版型 ${layout.label}" },
  ) {
    Canvas(Modifier.fillMaxSize()) {
      val g = 2.dp.toPx()
      layout.slots.forEach { (x0, y0, x1, y1) ->
        drawRoundRect(
          if (selected) Color.White else Color.White.copy(alpha = 0.7f),
          Offset(x0 * size.width + g / 2, y0 * size.height + g / 2),
          Size((x1 - x0) * size.width - g, (y1 - y0) * size.height - g),
          CornerRadius(2.dp.toPx()),
        )
      }
    }
  }
}

@Composable
private fun TrayThumb(m: Meme, number: Int?, onClick: () -> Unit) {
  Box(Modifier.size(76.dp).clip(RoundedCornerShape(10.dp)).background(Color.White.copy(alpha = 0.08f)).clickable(onClick = onClick)) {
    MemeImage(m, Modifier.fillMaxSize(), scale = ContentScale.Fit)
    if (number != null) {
      Box(Modifier.fillMaxSize().border(2.dp, Ed.primary, RoundedCornerShape(10.dp)))
      Box(Modifier.align(Alignment.TopEnd).padding(4.dp).size(20.dp).clip(CircleShape).background(Ed.primary), contentAlignment = Alignment.Center) {
        Text("$number", color = Color.White, fontSize = 11.sp, fontWeight = FontWeight.Bold)
      }
    }
  }
}

// Erase

@Composable
private fun EraseMode(state: EditorState, mode: Mode.Erasing, view: EditorView, fonts: FontBook, actions: EditorActions) {
  var drawing by remember { mutableStateOf<List<Pt>>(emptyList()) }
  val current by rememberUpdatedState(state)
  Column(Modifier.fillMaxSize()) {
    TopBar {
      EdPill("取消", PillKind.LIGHT, { actions.onState(state.back()) }, height = 40.dp)
      Spacer(Modifier.weight(1f))
      RoundTool(R.drawable.ic_undo, "收回一筆", { actions.onState(state.undoStroke()) }, size = 40.dp, enabled = !mode.mask.isEmpty)
      EdPill("完成", PillKind.WHITE, { actions.onState(state.finishErase()) }, height = 40.dp)
    }
    Box(Modifier.weight(1f).fillMaxWidth()) {
      Stage(view.preview, Modifier.fillMaxSize()) { w, h ->
        TextLayers(state.scene.layers, fonts, Modifier.alpha(0.35f))
        Canvas(Modifier.fillMaxSize()) {
          val short = min(w, h)
          val paint = Ed.primary.copy(alpha = 0.5f)
          for (b in view.ocrBoxes) {
            val chosen = b in mode.mask.rects
            val tl = Offset(b.x * w, b.y * h)
            val sz = Size(b.w * w, b.h * h)
            if (chosen) drawRect(paint, tl, sz)
            drawRect(Color.White, tl, sz, style = DrawStroke(1.5.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(10f, 8f))))
          }
          for (r in mode.mask.rects) if (r !in view.ocrBoxes) drawRect(paint, Offset(r.x * w, r.y * h), Size(r.w * w, r.h * h))
          fun stroke(points: List<Pt>, radius: Float) {
            if (points.size == 1) drawCircle(paint, radius * short, Offset(points[0].x * w, points[0].y * h))
            else {
              val path = Path().apply { points.forEachIndexed { i, p -> if (i == 0) moveTo(p.x * w, p.y * h) else lineTo(p.x * w, p.y * h) } }
              drawPath(path, paint, style = DrawStroke(radius * 2 * short, cap = StrokeCap.Round, join = androidx.compose.ui.graphics.StrokeJoin.Round))
            }
          }
          mode.mask.strokes.forEach { stroke(it.points, it.radius) }
          if (drawing.isNotEmpty()) stroke(drawing, mode.brush)
        }
        Box(
          Modifier.fillMaxSize().pointerInput(w, h, view.ocrBoxes) {
            awaitEachGesture {
              val down = awaitFirstDown()
              val box = view.ocrBoxes.firstOrNull { b -> down.position.x / w in b.x..(b.x + b.w) && down.position.y / h in b.y..(b.y + b.h) }
              val pts = mutableListOf(Pt(down.position.x / w, down.position.y / h))
              drawing = pts.toList()
              var moved = false
              while (true) {
                val e = awaitPointerEvent()
                val c = e.changes.firstOrNull() ?: break
                if (!c.pressed) break
                if (c.positionChange() != Offset.Zero) {
                  moved = true
                  pts += Pt((c.position.x / w).coerceIn(-0.5f, 1.5f), (c.position.y / h).coerceIn(-0.5f, 1.5f))
                  drawing = pts.toList()
                  c.consume()
                }
              }
              drawing = emptyList()
              actions.onState(if (!moved && box != null) current.toggleRect(box) else current.addStroke(pts))
            }
          }.semantics { contentDescription = "用手指塗掉要去掉的字" },
        )
      }
    }
    Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp)) {
      Text(
        if (view.ocrBoxes.isEmpty()) "塗掉要去掉的字，用周圍的顏色補平" else "塗掉要去掉的字；點虛線框整行選取",
        color = Ed.textVariant, fontSize = 13.sp, textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth(),
      )
      Row(verticalAlignment = Alignment.CenterVertically) {
        Text("筆刷", color = Ed.muted, fontSize = 13.sp)
        Slider(mode.brush, { actions.onState(current.setBrush(it)) }, Modifier.weight(1f).padding(horizontal = 12.dp), valueRange = 0.01f..0.08f)
        Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) {
          Box(Modifier.size((8 + mode.brush * 300).dp.coerceAtMost(34.dp)).clip(CircleShape).background(Ed.primary.copy(alpha = 0.7f)))
        }
      }
    }
  }
}

@Composable
private fun Busy(text: String) {
  Box(Modifier.fillMaxSize().background(Color(0x66000000)).clickable(enabled = true, onClick = {}), contentAlignment = Alignment.Center) {
    Column(Modifier.clip(RoundedCornerShape(20.dp)).background(Ed.float).padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
      CircularProgressIndicator(color = Color.White, strokeWidth = 3.dp)
      Text(text, color = Ed.text, fontSize = 14.sp, modifier = Modifier.padding(top = 14.dp))
    }
  }
}

// Save

@Composable
private fun SaveSheet(ui: SaveSheetUi, view: EditorView, actions: EditorActions) {
  Box(Modifier.fillMaxSize().background(Color(0x66000000)).clickable(onClick = actions.onKeepEditing), contentAlignment = Alignment.BottomCenter) {
    Column(
      Modifier.fillMaxWidth().clip(RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp)).background(Ed.sheet).clickable(enabled = false, onClick = {})
        .padding(start = 24.dp, end = 24.dp, top = 10.dp, bottom = 20.dp),
      verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
      Box(Modifier.align(Alignment.CenterHorizontally).width(32.dp).height(4.dp).clip(RoundedCornerShape(2.dp)).background(Ed.muted))
      Column {
        Text("另存成新的一張", color = Color.White, fontSize = 20.sp, fontWeight = FontWeight.Bold)
        Text("原圖不會被改", color = Ed.muted, fontSize = 13.sp, modifier = Modifier.padding(top = 2.dp))
      }
      SheetRow("標籤") {
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
          ui.tags.forEach { t ->
            val on = t in ui.chosen
            Box(
              Modifier.height(32.dp).clip(RoundedCornerShape(10.dp)).background(if (on) Color(0xFF3F4759) else Color.Transparent)
                .border(1.dp, if (on) Color(0xFF3F4759) else Color(0xFF8E9099), RoundedCornerShape(10.dp)).clickable { actions.onToggleTag(t) }.padding(horizontal = 12.dp),
              contentAlignment = Alignment.Center,
            ) { Text(t.name, color = Ed.text, fontSize = 14.sp) }
          }
          Box(
            Modifier.height(32.dp).clip(RoundedCornerShape(10.dp)).border(1.dp, Ed.inversePrimary.copy(alpha = 0.6f), RoundedCornerShape(10.dp))
              .clickable(onClick = actions.onNewTag).padding(horizontal = 12.dp),
            contentAlignment = Alignment.Center,
          ) { Text("＋ 加標籤", color = Ed.inversePrimary, fontSize = 14.sp) }
        }
      }
      SheetRow("格式") {
        val kind = if (view.gif) "靜態 PNG（動圖的第一格）" else "自動（PNG）"
        Text(kind + (ui.sizeLabel?.let { " · 約 $it" } ?: " · 計算大小中…"), color = Ed.text, fontSize = 15.sp)
      }
      SheetRow("存好後") {
        Text("直接開分享", color = Ed.text, fontSize = 15.sp, modifier = Modifier.weight(1f))
        Switch(ui.shareAfter, actions.onToggleShare)
      }
      Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        EdPill("繼續改", PillKind.LIGHT, actions.onKeepEditing, Modifier.weight(1f), enabled = !ui.saving)
        EdPill(
          if (ui.saving) "存檔中…" else if (ui.shareAfter) "另存並分享" else "另存新圖",
          PillKind.PRIMARY, actions.onSave, Modifier.weight(1.6f), leading = if (ui.shareAfter) R.drawable.ic_share else null, enabled = !ui.saving,
        )
      }
    }
  }
}

@Composable
private fun SheetRow(label: String, content: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit) {
  Column {
    Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0xFF2E3138)))
    Row(Modifier.fillMaxWidth().padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
      Text(label, color = Ed.muted, fontSize = 15.sp, modifier = Modifier.width(72.dp))
      content()
    }
  }
}

@Composable
private fun DiscardDialog(state: EditorState, actions: EditorActions) {
  val what = state.session.summary(state.initial).describe().ifEmpty { "改過的地方" }
  AlertDialog(
    onDismissRequest = actions.onKeepEditing,
    containerColor = Ed.dialog,
    title = { Text("捨棄這次的修改？", color = Color.White) },
    text = { Text("$what，還沒另存。原圖不會被改。", color = Ed.textVariant) },
    confirmButton = {
      Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
        TextButton(actions.onDiscard) { Text("捨棄", color = Ed.error) }
        TextButton(actions.onKeepEditing) { Text("繼續改", color = Ed.inversePrimary) }
        Button(actions.onOpenSave) { Text("另存新圖") }
      }
    },
  )
}
