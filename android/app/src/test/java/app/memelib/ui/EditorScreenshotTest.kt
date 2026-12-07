package app.memelib.ui

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.pinch
import androidx.test.core.app.ApplicationProvider
import app.memelib.editor.Aspect
import app.memelib.editor.Base
import app.memelib.editor.EditorActions
import app.memelib.editor.EditorScreen
import app.memelib.editor.EditorState
import app.memelib.editor.EditorView
import app.memelib.editor.Fit
import app.memelib.editor.FontBook
import app.memelib.editor.Layout
import app.memelib.editor.NRect
import app.memelib.editor.Pt
import app.memelib.editor.Renderer
import app.memelib.editor.Rgba
import app.memelib.editor.SaveSheetUi
import app.memelib.editor.TextStyle
import app.memelib.model.tag
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.captureScreenRoboImage
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/** The phone editor's screens, to set beside mockup/畫面/Android-04 and -05. The editor is always dark, so one set. */
@OptIn(ExperimentalRoborazziApi::class)
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w411dp-h891dp-xhdpi")
class EditorScreenshotTest {
  @get:Rule val compose = createComposeRule()

  private val context = ApplicationProvider.getApplicationContext<android.content.Context>()
  private val root = File(context.cacheDir, "editor-shots-${System.nanoTime()}").also { it.mkdirs() }
  private val lib = FakeLibrary(root, 1_765_100_000_000L)
  private val fonts = FontBook(context.assets)
  private val renderer = Renderer(fonts) { id -> lib.all.firstOrNull { it.id == id }?.let { lib.blobs.original(it).readBytes() } }
  private val boss = lib.memes.first { it.useCount == 12 }
  private val okay = lib.memes.first { it.ocr.plain().startsWith("下班了沒") }

  @After
  fun cleanup() {
    root.deleteRecursively()
  }

  private fun view(state: EditorState, extra: (EditorView) -> EditorView = { it }): EditorView {
    val base = renderer.base(state.session.base, 1440)
    val preview = renderer.raster(base, state.scene.raster)
    return extra(EditorView(preview = preview, original = base, library = lib.memes, ocrBoxes = captions))
  }

  private fun shoot(name: String, state: EditorState, view: EditorView, sheet: SaveSheetUi? = null, discard: Boolean = false, touch: (() -> Unit)? = null) {
    compose.setContent {
      Frame { EditorScreen(state, view, fonts, EditorActions(), sheet, discard) }
    }
    compose.waitForIdle()
    touch?.invoke()
    compose.waitForIdle()
    captureScreenRoboImage(File(System.getProperty("meme.shots")!!, name).path)
  }

  @Composable
  private fun Frame(content: @Composable () -> Unit) {
    MemeTheme(darkTheme = true, dynamicColor = false) {
      CompositionLocalProvider(LocalBlobs provides lib.blobs, LocalImageRenderer provides BitmapRenderer) {
        Surface(Modifier.fillMaxSize()) { content() }
      }
    }
  }

  private val opened = EditorState.open(Base.Single(boss.id))

  /** Where FakeLibrary draws the two caption lines on the 640×400 picture (its fake OCR rects are placeholders). */
  private val captions = listOf(NRect(0.17f, 0.0f, 0.66f, 0.21f), NRect(0.19f, 0.76f, 0.62f, 0.23f))

  private val withNewCaption = opened
    .startErase().toggleRect(captions[1]).finishErase()
    .startText(Pt(0.5f, 0.86f)).updateDraft { it.copy(text = "我已經下班了", color = Rgba.parse("#FFD60A"), size = 0.1f) }.finishTyping()

  @Test fun opening() = shoot("editor-open.png", opened, view(opened))

  @Test fun typing() {
    val s = opened.startText(Pt(0.5f, 0.16f)).updateDraft { it.copy(text = "老闆說下班", size = 0.11f) }
    shoot("editor-typing.png", s, view(s))
  }

  @Test fun typingBoxStyleMoreColours() {
    val s = opened.startText(Pt(0.5f, 0.5f)).updateDraft { it.copy(text = "再開個短會", style = TextStyle.BOX, color = Rgba.parse("#FF453A")) }.typingPanel(moreColours = true)
    shoot("editor-typing-box.png", s, view(s))
  }

  @Test fun captionReplaced() = shoot("editor-caption-replaced.png", withNewCaption, view(withNewCaption))

  @Test fun draggingToTheTrash() {
    shoot("editor-drag-trash.png", withNewCaption, view(withNewCaption)) {
      val canvas = compose.onNodeWithContentDescription("編輯中的圖：點一下加字，按住看原圖")
      canvas.performTouchInput {
        down(Offset(width * 0.5f, height * 0.86f))
        moveBy(Offset(-20f, 40f))
      }
      compose.waitForIdle()
      val from = canvas.fetchSemanticsNode().boundsInRoot
      val trash = compose.onNodeWithContentDescription("垃圾桶").fetchSemanticsNode().boundsInRoot
      canvas.performTouchInput {
        moveBy(Offset(trash.center.x - (from.left + width * 0.5f - 20f), trash.center.y - (from.top + height * 0.86f + 40f)))
      }
    }
  }

  @Test fun cropping() {
    val s = opened.startCrop().setAspect(Aspect.SQUARE, 640, 400)
    val v = view(s)
    shoot("editor-crop.png", s, v.copy(cropSource = v.preview))
  }

  @Test fun croppingTurnedAndTilted() {
    val s = opened.startCrop().rotateLeft(640, 400).setAspect(Aspect.STORY, 640, 400).setAngle(-8f)
    val v = view(s)
    val draft = (s.mode as app.memelib.editor.Mode.Cropping).draft
    shoot("editor-crop-turned.png", s, v.copy(cropSource = Renderer.crop(v.preview!!, draft.copy(rect = NRect.FULL))))
  }

  @Test fun collage() {
    val s = opened.startCollage().putInCell(lib.memes[0].id).setLayout(Layout.STACK3).selectCell(1)
    shoot("editor-collage.png", s, view(s))
  }

  /** The collage cells' picture sizes, which turn a drag in a cell into its pan. */
  private fun sized(v: EditorView) = v.copy(pictureSize = { id -> lib.all.firstOrNull { it.id == id }?.let { it.facts.width to it.facts.height } })

  private val others = lib.memes.filter { it.id != boss.id && it.facts.kind != app.memelib.model.MediaKind.GIF }
  private val threeWhole = opened.startCollage().putInCell(others[0].id).setLayout(Layout.STACK3).putInCell(others[1].id).selectCell(0)

  private fun cellOf(s: EditorState?, i: Int) = (s!!.session.base as Base.Collage).cells[i]!!

  @Test fun collageOneCellFilled() {
    val s = threeWhole.toggleFit()
    shoot("editor-collage-fill.png", s, view(s))
  }

  @Test fun draggingInsideTheSelectedCellMovesThePicture() {
    var got: EditorState? = null
    compose.setContent { Frame { EditorScreen(threeWhole, sized(view(threeWhole)), fonts, EditorActions(onState = { got = it })) } }
    compose.waitForIdle()
    val cell = compose.onNodeWithContentDescription("拼圖第 1 格")
    cell.performTouchInput {
      down(center)
      moveBy(Offset(width * 0.2f, 0f))
    }
    compose.waitForIdle()
    captureScreenRoboImage(File(System.getProperty("meme.shots")!!, "editor-collage-dragging.png").path)
    assertNull("手指還沒放開就不換底圖", got)
    cell.performTouchInput { up() }
    compose.waitForIdle()
    val moved = cellOf(got, 0)
    assertTrue("整張比格子窄，往右拖就往右移：${moved.pan}", moved.pan.x > 0f)
    assertEquals(0f, moved.pan.y)
    assertEquals(Fit.CONTAIN, moved.fit)
  }

  @Test fun pinchingInsideTheSelectedCellZoomsIt() {
    var got: EditorState? = null
    compose.setContent { Frame { EditorScreen(threeWhole, sized(view(threeWhole)), fonts, EditorActions(onState = { got = it })) } }
    compose.waitForIdle()
    compose.onNodeWithContentDescription("拼圖第 1 格").performTouchInput {
      pinch(center - Offset(20f, 0f), center - Offset(120f, 0f), center + Offset(20f, 0f), center + Offset(120f, 0f))
    }
    compose.waitForIdle()
    assertTrue("兩指撐開放大：${cellOf(got, 0).zoom}", cellOf(got, 0).zoom > 2f)
  }

  @Test fun holdingStillInACellLeavesTheLongPressToTheSwap() {
    var got: EditorState? = null
    compose.setContent { Frame { EditorScreen(threeWhole, sized(view(threeWhole)), fonts, EditorActions(onState = { got = it })) } }
    compose.waitForIdle()
    val first = compose.onNodeWithContentDescription("拼圖第 1 格").fetchSemanticsNode().boundsInRoot
    val second = compose.onNodeWithContentDescription("拼圖第 2 格").fetchSemanticsNode().boundsInRoot
    compose.onNodeWithContentDescription("拼圖第 1 格").performTouchInput {
      down(center)
      advanceEventTime(1000)
      moveBy(Offset(0f, second.center.y - first.center.y))
      up()
    }
    compose.waitForIdle()
    assertEquals("長按拖到第 2 格是互換，不是拖移", listOf(others[0].id, boss.id, others[1].id), got!!.session.base.memes)
    assertEquals(Pt(0f, 0f), cellOf(got, 1).pan)
  }

  @Test fun erasing() {
    val s = opened.startErase().toggleRect(captions[1]).addStroke(listOf(Pt(0.2f, 0.3f), Pt(0.35f, 0.32f), Pt(0.45f, 0.3f)))
    shoot("editor-erase.png", s, view(s))
  }

  @Test fun busyBackgroundWarning() {
    val s = EditorState.open(Base.Single(okay.id)).startErase().addStroke(listOf(Pt(0.3f, 0.5f), Pt(0.7f, 0.5f))).finishErase()
    shoot("editor-erase-rough.png", s, view(s) { it.copy(roughErase = true) })
  }

  @Test fun saveSheet() = shoot(
    "editor-save.png", withNewCaption, view(withNewCaption),
    sheet = SaveSheetUi(tags = listOf(tag("上班"), tag("開會"), tag("老闆")), chosen = setOf(tag("上班"), tag("開會")), sizeLabel = "196 KB"),
  )

  @Test fun discardQuestion() = shoot("editor-discard.png", withNewCaption, view(withNewCaption), discard = true)

  @Test fun gifNotice() {
    val cat = lib.memes.first { it.facts.kind == app.memelib.model.MediaKind.GIF }
    val s = EditorState.open(Base.Single(cat.id))
    shoot("editor-gif.png", s, view(s) { it.copy(gif = true) })
  }

  @Test fun gifSaveSheet() {
    val cat = lib.memes.first { it.facts.kind == app.memelib.model.MediaKind.GIF }
    val s = EditorState.open(Base.Single(cat.id))
    shoot("editor-gif-save.png", s, view(s) { it.copy(gif = true) }, sheet = SaveSheetUi(tags = listOf(tag("貓")), chosen = setOf(tag("貓")), sizeLabel = "88 KB"))
  }

  @Test fun collageFromSelection() {
    val s = EditorState.collage(listOf(lib.memes[0].id, lib.memes[2].id, lib.memes[3].id))
    shoot("editor-collage-from-selection.png", s, view(s))
  }
}
