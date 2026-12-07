package app.memelib.editor

import android.graphics.Bitmap
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import app.memelib.model.MediaKind
import app.memelib.model.Meme
import app.memelib.model.MemeId
import app.memelib.model.OcrText
import app.memelib.model.TagId
import app.memelib.ui.TagDialog
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What the editor needs from the app; [EditorRoute] owns the editing state and the background rendering. */
class EditorDeps(
  val fonts: FontBook,
  val renderer: Renderer,
  val saver: EditorSaver,
  /** Pictures the collage tray offers, newest first. */
  val library: List<Meme>,
  val lookup: (MemeId) -> Meme?,
  /** Fetches the original from the computer or the cloud when it is not on the phone; false when that fails. */
  val ensureOriginal: suspend (Meme) -> Boolean,
  val copy: (ByteArray) -> Unit,
  val toast: (String) -> Unit,
  val allTags: List<TagId>,
)

/** The pixel ops already drawn, so undo, redo and a new op only redo the work after the longest prefix in the cache. */
private class RasterCache(private val renderer: Renderer) {
  private val entries = LinkedHashMap<List<RasterOp>, Pair<Bitmap, Inpaint.Report?>>()

  fun render(base: Bitmap, ops: List<RasterOp>): Pair<Bitmap, Inpaint.Report?> {
    entries[ops]?.let { return it }
    val n = (ops.size downTo 0).first { it == 0 || entries.containsKey(ops.take(it)) }
    var (img, report) = if (n == 0) base to null else entries.getValue(ops.take(n))
    for (i in n until ops.size) {
      var last: Inpaint.Report? = null
      img = renderer.raster(img, listOf(ops[i])) { last = it }
      report = last ?: report
      entries[ops.take(i + 1)] = img to report
    }
    while (entries.size > 12) entries.remove(entries.keys.first())
    return img to report
  }
}

private const val PREVIEW_SIDE = 1440

@Composable
fun EditorRoute(start: EditorState, deps: EditorDeps, onClose: () -> Unit, onSaved: (Meme, share: Boolean) -> Unit) {
  var state by rememberSaveable(stateSaver = Saver(save = { it.encode() }, restore = { EditorState.decode(it) })) { mutableStateOf(start) }
  var sheet by remember { mutableStateOf<SaveSheetUi?>(null) }
  var discard by remember { mutableStateOf(false) }
  var busy by remember { mutableStateOf<String?>(null) }
  var baseBitmap by remember { mutableStateOf<Bitmap?>(null) }
  var preview by remember { mutableStateOf<Pair<Bitmap, Inpaint.Report?>?>(null) }
  var cropSource by remember { mutableStateOf<Bitmap?>(null) }
  var roughSeen by remember { mutableStateOf<Inpaint.Report?>(null) }
  var newTag by remember { mutableStateOf(false) }
  val scope = rememberCoroutineScope()
  val base = state.session.base
  val raster = state.scene.raster
  val cache = remember(base) { RasterCache(deps.renderer) }

  LaunchedEffect(base) {
    baseBitmap = null
    baseBitmap = try {
      withContext(Dispatchers.Default) { deps.renderer.base(base, PREVIEW_SIDE) }
    } catch (e: RenderError) {
      deps.toast(e.message ?: "讀不到圖")
      null
    }
  }
  LaunchedEffect(baseBitmap, raster) {
    val b = baseBitmap ?: return@LaunchedEffect
    if (raster.any { it is RasterOp.EraseStep }) busy = "正在用周圍的顏色補平…"
    preview = withContext(Dispatchers.Default) { cache.render(b, raster) }
    busy = null
  }
  val draftTransform = (state.mode as? Mode.Cropping)?.draft?.copy(rect = NRect.FULL, aspect = Aspect.ORIGINAL)
  LaunchedEffect(preview, draftTransform) {
    val p = preview?.first
    cropSource = if (p == null || draftTransform == null) null else withContext(Dispatchers.Default) { Renderer.crop(p, draftTransform) }
  }

  fun encodeThen(label: String, then: (ByteArray) -> Unit) {
    scope.launch {
      busy = label
      try {
        then(deps.saver.encode(state.session.doc()))
      } catch (e: CancellationException) {
        throw e
      } catch (e: Exception) {
        deps.toast("畫不出來：${e.message}")
      } finally {
        busy = null
      }
    }
  }

  fun openSave() {
    discard = false
    val sourceTags = deps.lookup(base.primary)?.tags.orEmpty()
    sheet = SaveSheetUi(tags = (sourceTags + deps.allTags).distinct().take(12), chosen = sourceTags.toSet())
    scope.launch {
      val bytes = try {
        deps.saver.encode(state.session.doc())
      } catch (e: CancellationException) {
        throw e
      } catch (_: Exception) {
        null
      }
      sheet = sheet?.copy(sizeLabel = bytes?.let { sizeLabel(it.size.toLong()) })
    }
  }

  fun save() {
    val ui = sheet ?: return
    sheet = ui.copy(saving = true)
    scope.launch {
      try {
        val meme = deps.saver.save(state.session.doc(), ui.chosen)
        state = state.markSaved()
        sheet = null
        onSaved(meme, ui.shareAfter)
      } catch (e: CancellationException) {
        throw e
      } catch (e: Exception) {
        sheet = ui.copy(saving = false)
        deps.toast("存不進去：${e.message}")
      }
    }
  }

  BackHandler {
    when {
      sheet != null -> sheet = null
      discard -> discard = false
      state.mode != Mode.Main -> state = state.back()
      state.dirty -> discard = true
      else -> onClose()
    }
  }

  val single = base as? Base.Single
  val baseMeme = single?.let { deps.lookup(it.meme) }
  val ocrBoxes = if (baseMeme == null || raster.any { it is RasterOp.CropStep }) emptyList() else ocrBoxes(baseMeme)
  val report = preview?.second
  val view = EditorView(
    preview = preview?.first,
    cropSource = cropSource,
    original = baseBitmap,
    busy = busy,
    roughErase = report != null && !report.clean && report != roughSeen && raster.lastOrNull() is RasterOp.EraseStep,
    ocrBoxes = ocrBoxes,
    library = deps.library,
    gif = baseMeme?.facts?.kind == MediaKind.GIF,
    pictureSize = { id -> deps.lookup(id)?.facts?.let { it.width to it.height } },
  )
  EditorScreen(
    state, view, deps.fonts,
    EditorActions(
      onState = { state = it },
      onClose = { if (state.dirty) discard = true else onClose() },
      onDiscard = { discard = false; onClose() },
      onKeepEditing = { discard = false; sheet = null },
      onCopy = { encodeThen("準備複製…", deps.copy) },
      onOpenSave = ::openSave,
      onSave = ::save,
      onToggleShare = { on -> sheet = sheet?.copy(shareAfter = on) },
      onToggleTag = { t -> sheet = sheet?.let { s -> s.copy(chosen = if (t in s.chosen) s.chosen - t else s.chosen + t) } },
      onNewTag = { newTag = true },
      onPick = { m ->
        scope.launch {
          if (deps.ensureOriginal(m)) state = state.putInCell(m.id) else deps.toast("這張的原圖還不在手機上：連上電腦或雲端後再放進拼圖")
        }
      },
      onDismissRough = { roughSeen = report },
    ),
    saveSheet = sheet,
    confirmDiscard = discard,
  )
  if (newTag) {
    TagDialog(
      subtitle = "替新的這張加一個標籤",
      suggestions = deps.allTags,
      onConfirm = { t ->
        sheet = sheet?.let { s -> s.copy(tags = (s.tags + t).distinct(), chosen = s.chosen + t) }
        newTag = false
      },
      onDismiss = { newTag = false },
    )
  }
}

/** Recognised lines as canvas fractions of the untouched picture (only meaningful before any crop moves the canvas). */
fun ocrBoxes(m: Meme): List<NRect> {
  val lines = (m.ocr as? OcrText.Text)?.lines ?: return emptyList()
  val w = m.facts.width.toFloat()
  val h = m.facts.height.toFloat()
  return lines.mapNotNull { l ->
    val x = (l.rect.x / w).coerceIn(0f, 1f)
    val y = (l.rect.y / h).coerceIn(0f, 1f)
    val r = NRect(x, y, (l.rect.w / w).coerceAtMost(1f - x), (l.rect.h / h).coerceAtMost(1f - y))
    r.takeIf { it.w > 0f && it.h > 0f }
  }
}

fun sizeLabel(bytes: Long): String = if (bytes < 1_000_000) "${(bytes + 500) / 1000} KB" else "%.1f MB".format(bytes / 1_000_000.0)
