package app.memelib.editor

import app.memelib.model.mid
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class EditorStateTest {
  private val base = Base.Single(mid(1))
  private fun fresh() = EditorState.open(base)

  private fun typed(s: EditorState, text: String) = s.startText().updateDraft { it.copy(text = text) }.finishTyping()

  @Test
  fun typingANewBlockAddsOneLayerAndUndoRedoWalkTheCursor() {
    val s = typed(fresh(), "老闆說下班前")
    assertEquals(Mode.Main, s.mode)
    assertEquals(listOf("老闆說下班前"), s.scene.layers.map { it.text })
    assertTrue(s.dirty)
    val undone = s.undo()
    assertTrue(undone.scene.layers.isEmpty())
    assertFalse("復原到底等於沒改", undone.dirty)
    assertEquals(s.scene, undone.redo().scene)
  }

  @Test
  fun aNewOpDropsWhatCouldBeRedone() {
    val two = typed(typed(fresh(), "一"), "二")
    val back = two.undo()
    assertTrue(back.session.canRedo)
    val forked = typed(back, "三")
    assertFalse(forked.session.canRedo)
    assertEquals(listOf("一", "三"), forked.scene.layers.map { it.text })
  }

  @Test
  fun newLayerIdsNeverCollideWithOnesThatCanStillBeRedone() {
    val s = typed(typed(fresh(), "一"), "二").undo()
    assertEquals(LayerId(2), s.session.nextLayerId())
    val ids = typed(s, "三").scene.layers.map { it.id }
    assertEquals(listOf(LayerId(0), LayerId(2)), ids)
  }

  @Test
  fun blankTypingAddsNothingAndBlankingAnExistingBlockRemovesIt() {
    val nothing = fresh().startText().finishTyping()
    assertTrue(nothing.session.all.isEmpty())
    val s = typed(fresh(), "下班")
    val id = s.scene.layers.single().id
    val blanked = s.editText(id).updateDraft { it.copy(text = "  ") }.finishTyping()
    assertTrue(blanked.scene.layers.isEmpty())
    assertEquals(EditOp.RemoveText(id), blanked.session.ops.last())
  }

  @Test
  fun reopeningABlockWithoutChangesAddsNoOp() {
    val s = typed(fresh(), "下班")
    val again = s.editText(s.scene.layers.single().id).finishTyping()
    assertEquals(s.session, again.session)
  }

  @Test
  fun theNextBlockStartsWithTheLastLook() {
    val s = fresh().startText().updateDraft { it.copy(text = "一", font = FontId.ROUND, color = Rgba.parse("#FFD60A"), style = TextStyle.BOX) }.finishTyping()
    val draft = (s.startText().mode as Mode.Typing).draft
    assertEquals(FontId.ROUND, draft.font)
    assertEquals(TextStyle.BOX, draft.style)
    assertEquals("", draft.text)
    assertEquals(LayerId(1), draft.id)
  }

  @Test
  fun backWhileTypingKeepsTheTextLikeDone() {
    val s = fresh().startText().updateDraft { it.copy(text = "下班") }.back()
    assertEquals(listOf("下班"), s.scene.layers.map { it.text })
  }

  @Test
  fun aWholeDragIsOneOpAndAWildPinchStaysInRange() {
    val s = typed(fresh(), "下班")
    val layer = s.scene.layers.single()
    val moved = s.moveText(layer.copy(pos = Pt(0.2f, 0.8f), scale = 40f, rotation = 400f))
    assertEquals(2, moved.session.ops.size)
    val after = moved.scene.layers.single()
    assertEquals(10f, after.scale)
    assertEquals(40f, after.rotation, 1e-3f)
    assertSame("沒動就不記", moved, moved.moveText(after))
  }

  @Test
  fun droppingOnTheTrashRemovesTheBlock() {
    val s = typed(fresh(), "下班")
    assertTrue(s.removeText(s.scene.layers.single().id).scene.layers.isEmpty())
  }

  @Test
  fun undoDoesNothingInsideASubMode() {
    val s = typed(fresh(), "下班").startCrop()
    assertSame(s, s.undo())
  }

  @Test
  fun anUntouchedCropAddsNoOpAndFourLeftTurnsComeBackToNone() {
    assertTrue(fresh().startCrop().finishCrop().session.all.isEmpty())
    var s = fresh().startCrop()
    repeat(4) { s = s.rotateLeft(640, 400) }
    assertEquals(0, (s.mode as Mode.Cropping).draft.quarterTurns)
    assertTrue(s.finishCrop().session.all.isEmpty())
  }

  @Test
  fun aRatioFramesTheLargestCentredBoxOnTheTurnedCanvas() {
    fun assertRect(e: NRect, a: NRect) = listOf(e.x to a.x, e.y to a.y, e.w to a.w, e.h to a.h).forEach { (x, y) -> assertEquals(x, y, 1e-5f) }
    val s = fresh().startCrop().setAspect(Aspect.SQUARE, 640, 400)
    assertRect(NRect(0.1875f, 0f, 0.625f, 1f), (s.mode as Mode.Cropping).draft.rect)
    val turned = s.rotateLeft(640, 400)
    val c = (turned.mode as Mode.Cropping).draft
    assertEquals(3, c.quarterTurns)
    assertRect(NRect(0f, 0.1875f, 1f, 0.625f), c.rect)
    val story = EditorState.aspectRect(Aspect.STORY, 1080, 1080)!!
    assertEquals(0.5625f, story.w, 1e-6f)
    assertNull(EditorState.aspectRect(Aspect.FREE, 10, 10))
  }

  @Test
  fun flippingWhatTheUserSeesFollowsTheTurnAndMirrorsTheFrame() {
    val s = fresh().startCrop().setCropRect(NRect(0.1f, 0f, 0.5f, 1f)).setAngle(10f).flipHorizontal()
    val c = (s.mode as Mode.Cropping).draft
    assertTrue(c.flipH)
    assertEquals(0.4f, c.rect.x, 1e-6f)
    assertEquals(-10f, c.angle)
    val sideways = fresh().startCrop().rotateLeft(100, 50).flipHorizontal()
    val d = (sideways.mode as Mode.Cropping).draft
    assertTrue("轉了 90° 時畫面的左右是原圖的上下", d.flipV)
    assertFalse(d.flipH)
  }

  @Test
  fun aFinishedCropIsOneOpThatCanBeUndone() {
    val s = fresh().startCrop().setAspect(Aspect.SQUARE, 640, 400).setAngle(60f).finishCrop()
    val crop = (s.session.ops.single() as EditOp.CropOp).crop
    assertEquals("角度夾在 ±45°", 45f, crop.angle)
    assertEquals(Aspect.SQUARE, crop.aspect)
    assertTrue(s.undo().session.ops.isEmpty())
  }

  @Test
  fun aCollageStartsWithThePictureAndFillsTheNextEmptyCell() {
    val s = fresh().startCollage()
    val c = s.session.base as Base.Collage
    assertEquals(Layout.STACK2, c.layout)
    assertEquals(listOf(mid(1)), c.memes)
    assertEquals(Mode.Collaging(1), s.mode)
    val filled = s.putInCell(mid(2))
    assertEquals(listOf(mid(1), mid(2)), filled.session.base.memes)
    assertTrue(filled.dirty)
    val three = filled.setLayout(Layout.STACK3)
    assertEquals(Mode.Collaging(2), three.mode)
    assertEquals(listOf(mid(1), mid(2), mid(3)), three.putInCell(mid(3)).session.base.memes)
  }

  @Test
  fun picturesGoInWholeAndTheSelectedCellSwitchesBetweenFillAndWhole() {
    val s = fresh().startCollage().putInCell(mid(2)).selectCell(1)
    val cells = { st: EditorState -> (st.session.base as Base.Collage).cells }
    assertEquals("從圖庫放進格子預設整張看得到", listOf(Fit.CONTAIN, Fit.CONTAIN), cells(s).map { it!!.fit })
    val moved = s.adjustCell(1, 3f, Pt(0.5f, -0.5f))
    val filled = moved.toggleFit()
    assertEquals(Cell(mid(2), fit = Fit.COVER), cells(filled)[1])
    assertEquals("只動選中的那格", Fit.CONTAIN, cells(filled)[0]!!.fit)
    assertEquals(Fit.CONTAIN, cells(filled.toggleFit())[1]!!.fit)
    val emptySelected = fresh().startCollage()
    assertSame("空格沒有放法可切", emptySelected, emptySelected.toggleFit())
  }

  @Test
  fun aDragOrPinchInACellIsOneChangeKeptInRange() {
    val s = fresh().startCollage().putInCell(mid(2))
    val adjusted = s.adjustCell(0, 12f, Pt(-3f, 0.25f))
    assertEquals(Cell(mid(1), fit = Fit.CONTAIN, zoom = 8f, pan = Pt(-1f, 0.25f)), (adjusted.session.base as Base.Collage).cells[0])
    assertEquals(Mode.Collaging(0), adjusted.mode)
    adjusted.session.doc()
    assertSame("沒變就不換底圖", adjusted, adjusted.adjustCell(0, 8f, Pt(-1f, 0.25f)))
    val withGap = fresh().startCollage()
    assertSame("空格不能調", withGap, withGap.adjustCell(1, 2f, Pt(0f, 0f)))
  }

  @Test
  fun swappingAndClearingCellsKeepAtLeastOnePicture() {
    val s = fresh().startCollage().putInCell(mid(2))
    assertEquals(listOf(mid(2), mid(1)), s.swapCells(0, 1).session.base.memes)
    val one = s.clearCell(0)
    assertEquals(listOf(mid(2)), one.session.base.memes)
    assertSame("最後一張不能清掉", one, one.clearCell(1))
  }

  @Test
  fun gapAndBackgroundCycleThroughValuesTheDocumentAccepts() {
    var s = fresh().startCollage()
    val seen = mutableListOf<Int>()
    repeat(EditorState.GAPS.size) { s = s.cycleGap(); seen += (s.session.base as Base.Collage).gap }
    assertEquals(EditorState.GAPS.toSet(), seen.toSet())
    s = s.cycleBackground()
    assertEquals(Rgba.BLACK, (s.session.base as Base.Collage).bg)
    s.session.doc()
  }

  @Test
  fun collageBaseChangesAreNotUndoneButTextOnTopIs() {
    val s = typed(fresh().startCollage().putInCell(mid(2)).finishCollage(), "我：好喔")
    val undone = s.undo()
    assertTrue(undone.session.base is Base.Collage)
    assertTrue(undone.scene.layers.isEmpty())
    assertEquals(EditSummary(collage = true), undone.session.summary(undone.initial))
  }

  @Test
  fun erasingCollectsStrokesAndBoxesIntoOneOp() {
    val e = fresh().startErase().addStroke(listOf(Pt(0.2f, 0.7f), Pt(0.4f, 0.72f))).toggleRect(NRect(0.1f, 0.05f, 0.8f, 0.15f))
    val mask = (e.mode as Mode.Erasing).mask
    assertEquals(1, mask.strokes.size)
    assertEquals(0.03f, mask.strokes[0].radius)
    val untoggled = e.toggleRect(NRect(0.1f, 0.05f, 0.8f, 0.15f))
    assertTrue((untoggled.mode as Mode.Erasing).mask.rects.isEmpty())
    val done = e.finishErase()
    assertEquals(EditOp.Erase(mask), done.session.ops.single())
    assertTrue("沒塗任何東西就不記", fresh().startErase().finishErase().session.all.isEmpty())
    assertTrue("取消就丟掉", e.back().session.all.isEmpty())
  }

  @Test
  fun savingClearsDirtyAndAReopenedVersionIsCleanUntilChanged() {
    val s = typed(fresh(), "下班").markSaved()
    assertFalse(s.dirty)
    assertTrue(typed(s, "又一段").dirty)
    val reopened = EditorState.resume(s.session.doc())
    assertFalse(reopened.dirty)
    assertTrue(reopened.session.canUndo)
    assertTrue("復原也是改", reopened.undo().dirty)
  }

  @Test
  fun anInvalidOpLeavesTheSessionAsItWas() {
    val session = EditSession(base)
    assertThrows(EditError::class.java) { session.push(EditOp.RemoveText(LayerId(9))) }
    assertTrue(session.all.isEmpty())
  }

  @Test
  fun theSummaryCountsWhatTheDiscardQuestionNames() {
    val s = typed(fresh(), "一").startCrop().setAspect(Aspect.SQUARE, 200, 100).finishCrop()
    assertEquals("加了 1 段字、裁切 1 次", s.session.summary(s.initial).describe())
  }

  @Test
  fun aBlockSnapsToTheMiddleLinesOnlyWhenClose() {
    val (p, g) = EditorState.snap(Pt(0.51f, 0.3f))
    assertEquals(Pt(0.5f, 0.3f), p)
    assertEquals(Guides(vertical = true), g)
    assertEquals(Guides(), EditorState.snap(Pt(0.6f, 0.3f)).second)
  }

  @Test
  fun aMultiSelectionOpensAsACollageOfThosePicturesInOrder() {
    val three = EditorState.collage(listOf(mid(1), mid(2), mid(3)))
    val c = three.session.base as Base.Collage
    assertEquals(Layout.STACK3, c.layout)
    assertEquals(listOf(mid(1), mid(2), mid(3)), c.cells.map { it!!.meme })
    assertEquals(Mode.Collaging(0), three.mode)
    assertTrue("關閉時要問，不然拼好的會不見", three.dirty)

    val two = EditorState.collage(listOf(mid(4), mid(5))).session.base as Base.Collage
    assertEquals(Layout.STACK2, two.layout)
    val many = EditorState.collage((1..6).map(::mid)).session.base as Base.Collage
    assertEquals(Layout.GRID4, many.layout)
    assertEquals("最多四格，照選的順序", (1..4).map(::mid), many.cells.map { it!!.meme })
  }
}
