package app.memelib.editor

import app.memelib.model.MemeId
import app.memelib.model.WireJson
import kotlinx.serialization.Serializable
import kotlin.math.abs

/** Which screen of the editor is up. Each sub-mode holds its own draft, so leaving one can never half-apply it. */
sealed interface Mode {
  data object Main : Mode

  /** Typing a new block ([isNew]) or changing one; the draft becomes one op when typing ends. */
  data class Typing(val draft: TextLayer, val isNew: Boolean, val moreColours: Boolean = false, val eyedropper: Boolean = false) : Mode

  /** [draft] applies to the canvas as the earlier ops left it. */
  data class Cropping(val draft: Crop) : Mode

  data class Collaging(val selected: Int) : Mode

  /** [brush] is the stroke radius with the canvas's short side as 1. */
  data class Erasing(val mask: EraseMask = EraseMask(), val brush: Float = 0.03f) : Mode
}

/**
 * Everything the editor screen shows, as one immutable value; every user action is a function returning the next value.
 * Undo and redo only exist on the main and collage screens: inside a sub-mode the draft is what changes.
 */
data class EditorState(
  val session: EditSession,
  /** The base the editor was opened with: a collage made here counts as a change. */
  val initial: Base,
  val mode: Mode = Mode.Main,
  /** The document last saved (or the one reopened); unchanged since then means closing needs no question. */
  val saved: EditDoc? = null,
  /** The look the next new block starts with: the last one used, like the phone's story editors. */
  val lastStyle: TextLayer = TextLayer(LayerId(0), ""),
) {
  val scene: Scene get() = session.scene()

  val dirty: Boolean
    get() = saved?.let { session.doc() != it } ?: !session.summary(initial).isEmpty

  /** The layers drawn under a typing draft: the one being typed is drawn by itself, on top. */
  val layersUnderDraft: List<TextLayer>
    get() = (mode as? Mode.Typing)?.let { t -> scene.layers.filter { it.id != t.draft.id } } ?: scene.layers

  fun undo() = if (mode.allowsHistory()) copy(session = session.undo()) else this
  fun redo() = if (mode.allowsHistory()) copy(session = session.redo()) else this

  private fun Mode.allowsHistory() = this == Mode.Main || this is Mode.Collaging

  // Text

  fun startText(at: Pt? = null): EditorState {
    val draft = lastStyle.copy(id = session.nextLayerId(), text = "", pos = at ?: Pt(0.5f, 0.5f), scale = 1f, rotation = 0f, frames = null)
    return copy(mode = Mode.Typing(draft, isNew = true))
  }

  fun editText(id: LayerId): EditorState = scene.layer(id)?.let { copy(mode = Mode.Typing(it, isNew = false)) } ?: this

  fun updateDraft(change: (TextLayer) -> TextLayer): EditorState {
    val t = mode as? Mode.Typing ?: return this
    return copy(mode = t.copy(draft = change(t.draft).clamped()))
  }

  fun typingPanel(moreColours: Boolean = false, eyedropper: Boolean = false): EditorState {
    val t = mode as? Mode.Typing ?: return this
    return copy(mode = t.copy(moreColours = moreColours, eyedropper = eyedropper))
  }

  /** Ending with no text drops a new block and deletes an existing one; otherwise the draft goes in as one op. */
  fun finishTyping(): EditorState {
    val t = mode as? Mode.Typing ?: return this
    val draft = t.draft.copy(text = t.draft.text.trimEnd('\n'))
    val op = when {
      draft.text.isBlank() -> if (t.isNew) null else EditOp.RemoveText(draft.id)
      t.isNew -> EditOp.AddText(draft)
      draft != scene.layer(draft.id) -> EditOp.UpdateText(draft)
      else -> null
    }
    val next = copy(mode = Mode.Main, lastStyle = if (draft.text.isBlank()) lastStyle else draft)
    return op?.let { next.push(it) } ?: next
  }

  /** The end of a drag or pinch: one op for the whole gesture. */
  fun moveText(final: TextLayer): EditorState {
    val current = scene.layer(final.id) ?: return this
    val layer = final.clamped()
    return if (layer == current) this else push(EditOp.UpdateText(layer))
  }

  fun removeText(id: LayerId): EditorState = if (scene.layer(id) == null) this else push(EditOp.RemoveText(id))

  // Crop

  fun startCrop() = copy(mode = Mode.Cropping(Crop.IDENTITY))

  private fun crop(change: (Crop) -> Crop): EditorState {
    val c = mode as? Mode.Cropping ?: return this
    return copy(mode = Mode.Cropping(change(c.draft)))
  }

  /**
   * Counter-clockwise, as the button's arrow shows. [w]×[h] is the canvas before this crop (the earlier ops applied).
   * A fixed ratio keeps its ratio on the turned canvas; otherwise the frame resets to the whole picture.
   */
  fun rotateLeft(w: Int, h: Int) = crop { c ->
    val turns = (c.quarterTurns + 3) % 4
    val (tw, th) = turned(w, h, turns)
    c.copy(quarterTurns = turns, rect = aspectRect(c.aspect, tw, th) ?: NRect.FULL)
  }

  /**
   * Mirror what the user sees left-right. Flips apply before the turns, so on a sideways canvas that is the other flip;
   * the frame and the fine angle mirror with it.
   */
  fun flipHorizontal() = crop { c ->
    val r = c.rect
    val mirrored = c.copy(rect = r.copy(x = (1f - r.x - r.w).coerceAtLeast(0f)), angle = -c.angle)
    if (c.quarterTurns % 2 == 0) mirrored.copy(flipH = !c.flipH) else mirrored.copy(flipV = !c.flipV)
  }

  fun flipVertical() = crop { c ->
    val r = c.rect
    val mirrored = c.copy(rect = r.copy(y = (1f - r.y - r.h).coerceAtLeast(0f)), angle = -c.angle)
    if (c.quarterTurns % 2 == 0) mirrored.copy(flipV = !c.flipV) else mirrored.copy(flipH = !c.flipH)
  }

  fun setAngle(degrees: Float) = crop { it.copy(angle = degrees.coerceIn(-45f, 45f)) }

  fun setAspect(aspect: Aspect, w: Int, h: Int) = crop { c ->
    val (tw, th) = turned(w, h, c.quarterTurns)
    c.copy(aspect = aspect, rect = aspectRect(aspect, tw, th) ?: if (aspect == Aspect.ORIGINAL) NRect.FULL else c.rect)
  }

  fun setCropRect(rect: NRect) = crop { it.copy(rect = rect) }
  fun resetCrop() = crop { Crop.IDENTITY }

  fun finishCrop(): EditorState {
    val c = mode as? Mode.Cropping ?: return this
    val next = copy(mode = Mode.Main)
    return if (c.draft.isIdentity) next else next.push(EditOp.CropOp(c.draft))
  }

  // Collage

  /** A single picture becomes the first cell of a two-cell collage, with the empty cell selected for the next pick. */
  fun startCollage(): EditorState = when (val b = session.base) {
    is Base.Single -> copy(session = session.withBase(Base.Collage.of(Layout.STACK2, listOf(b.meme))), mode = Mode.Collaging(1))
    is Base.Collage -> copy(mode = Mode.Collaging(b.cells.indexOfFirst { it == null }.coerceAtLeast(0)))
  }

  private fun collage(): Base.Collage? = session.base as? Base.Collage

  private fun withCollage(next: Base.Collage, selected: Int) =
    copy(session = session.withBase(next), mode = Mode.Collaging(selected.coerceIn(0, next.cells.size - 1)))

  fun setLayout(layout: Layout): EditorState {
    val c = collage() ?: return this
    val next = c.withLayout(layout)
    return withCollage(next, next.cells.indexOfFirst { it == null }.takeIf { it >= 0 } ?: 0)
  }

  fun selectCell(i: Int): EditorState = collage()?.let { copy(mode = Mode.Collaging(i.coerceIn(0, it.cells.size - 1))) } ?: this

  /** Puts [meme] in the selected cell, then moves the selection to the next empty cell. */
  fun putInCell(meme: MemeId): EditorState {
    val c = collage() ?: return this
    val sel = (mode as? Mode.Collaging)?.selected ?: return this
    val cells = c.cells.toMutableList().also { it[sel] = Cell.placed(meme) }
    val nextEmpty = cells.indices.firstOrNull { cells[it] == null } ?: sel
    return withCollage(c.copy(cells = cells), nextEmpty)
  }

  /** The selected cell's "填滿／完整": the other fit, with position and zoom back to their defaults (whole and centred). */
  fun toggleFit(): EditorState {
    val c = collage() ?: return this
    val sel = (mode as? Mode.Collaging)?.selected ?: return this
    val cell = c.cells.getOrNull(sel) ?: return this
    val next = Cell(cell.meme, fit = if (cell.fit == Fit.CONTAIN) Fit.COVER else Fit.CONTAIN)
    return withCollage(c.copy(cells = c.cells.toMutableList().also { it[sel] = next }), sel)
  }

  /** The end of a drag or pinch inside cell [i]: one change of the base for the whole gesture, zoom kept within 1–8. */
  fun adjustCell(i: Int, zoom: Float, pan: Pt): EditorState {
    val c = collage() ?: return this
    val cell = c.cells.getOrNull(i) ?: return this
    val next = cell.copy(zoom = zoom.coerceIn(1f, 8f), pan = Pt(pan.x.coerceIn(-1f, 1f), pan.y.coerceIn(-1f, 1f)))
    if (next == cell) return this
    return withCollage(c.copy(cells = c.cells.toMutableList().also { it[i] = next }), i)
  }

  fun swapCells(a: Int, b: Int): EditorState {
    val c = collage() ?: return this
    if (a == b || a !in c.cells.indices || b !in c.cells.indices) return this
    val cells = c.cells.toMutableList().also { val t = it[a]; it[a] = it[b]; it[b] = t }
    return withCollage(c.copy(cells = cells), b)
  }

  /** Empties a cell, but never the last filled one (a collage needs a picture). */
  fun clearCell(i: Int): EditorState {
    val c = collage() ?: return this
    if (c.cells.getOrNull(i) == null || c.cells.count { it != null } <= 1) return this
    return withCollage(c.copy(cells = c.cells.toMutableList().also { it[i] = null }), i)
  }

  fun cycleGap(): EditorState {
    val c = collage() ?: return this
    val next = GAPS[(GAPS.indexOf(c.gap) + 1).mod(GAPS.size)]
    return withCollage(c.copy(gap = next), (mode as? Mode.Collaging)?.selected ?: 0)
  }

  fun cycleBackground(): EditorState {
    val c = collage() ?: return this
    val next = BACKGROUNDS[(BACKGROUNDS.indexOf(c.bg) + 1).mod(BACKGROUNDS.size)]
    return withCollage(c.copy(bg = next), (mode as? Mode.Collaging)?.selected ?: 0)
  }

  fun finishCollage() = if (mode is Mode.Collaging) copy(mode = Mode.Main) else this

  // Erase

  fun startErase() = copy(mode = Mode.Erasing())

  private fun erase(change: (Mode.Erasing) -> Mode.Erasing): EditorState {
    val e = mode as? Mode.Erasing ?: return this
    return copy(mode = change(e))
  }

  fun addStroke(points: List<Pt>) = erase { e ->
    if (points.isEmpty()) e else e.copy(mask = e.mask.copy(strokes = e.mask.strokes + Stroke(e.brush, points)))
  }

  /** Tapping a recognised line's box selects the whole line; tapping it again lets it go. */
  fun toggleRect(rect: NRect) = erase { e ->
    val rects = if (rect in e.mask.rects) e.mask.rects - rect else e.mask.rects + rect
    e.copy(mask = e.mask.copy(rects = rects))
  }

  fun undoStroke() = erase { e ->
    when {
      e.mask.strokes.isNotEmpty() -> e.copy(mask = e.mask.copy(strokes = e.mask.strokes.dropLast(1)))
      e.mask.rects.isNotEmpty() -> e.copy(mask = e.mask.copy(rects = e.mask.rects.dropLast(1)))
      else -> e
    }
  }

  fun setBrush(radius: Float) = erase { it.copy(brush = radius.coerceIn(0.005f, 0.12f)) }

  fun finishErase(): EditorState {
    val e = mode as? Mode.Erasing ?: return this
    val next = copy(mode = Mode.Main)
    return if (e.mask.isEmpty) next else next.push(EditOp.Erase(e.mask))
  }

  // Leaving

  /** Typing keeps what was typed (like the story editors); crop and erase drafts are thrown away. */
  fun back(): EditorState = when (mode) {
    is Mode.Typing -> finishTyping()
    is Mode.Cropping, is Mode.Erasing -> copy(mode = Mode.Main)
    is Mode.Collaging -> copy(mode = Mode.Main)
    Mode.Main -> this
  }

  fun markSaved() = copy(saved = session.doc())

  private fun push(op: EditOp) = copy(session = session.push(op))

  /** Survives the Activity being recreated (rotation, process death): history and saved point kept, sub-mode drafts dropped. */
  fun encode(): String = WireJson.encodeToString(Persisted.serializer(), Persisted(EditDoc.of(session.base, session.all), session.cursor, initial, saved, lastStyle))

  @Serializable
  private class Persisted(val doc: EditDoc, val cursor: Int, val initial: Base, val saved: EditDoc?, val lastStyle: TextLayer)

  companion object {
    val GAPS = listOf(6, 12, 24, 0)
    val BACKGROUNDS = listOf(Rgba.WHITE, Rgba.BLACK, Rgba(0xFF0E0F13.toInt()))

    fun open(base: Base) = EditorState(EditSession(base), base)

    /**
     * "拼成一張" from a multi-selection: the pictures fill a layout with that many cells (four at most, in order), opened on
     * the collage screen. It counts as a change from the first picture, so closing asks before throwing it away.
     */
    fun collage(memes: List<MemeId>): EditorState {
      val layout = when (memes.size) {
        1, 2 -> Layout.STACK2
        3 -> Layout.STACK3
        else -> Layout.GRID4
      }
      val base = Base.Collage.of(layout, memes.take(layout.slots.size))
      return open(Base.Single(memes.first())).let { it.copy(session = it.session.withBase(base), mode = Mode.Collaging(0)) }
    }

    fun decode(s: String): EditorState {
      val p = WireJson.decodeFromString(Persisted.serializer(), s)
      return EditorState(EditSession(p.doc.base, p.doc.ops, p.cursor.coerceIn(0, p.doc.ops.size)), p.initial, saved = p.saved, lastStyle = p.lastStyle)
    }

    /** A saved version reopened: every op can be undone, and an untouched reopen closes without asking. */
    fun resume(doc: EditDoc) = EditorState(EditSession.resume(doc), doc.base, saved = doc)

    fun turned(w: Int, h: Int, turns: Int) = if (turns % 2 == 1) h to w else w to h

    /** The largest centred frame with the aspect's ratio on a [w]×[h] canvas; null for the original and free ratios. */
    fun aspectRect(aspect: Aspect, w: Int, h: Int): NRect? {
      val (a, b) = aspect.ratio ?: return null
      val target = a.toFloat() / b
      val canvas = w.toFloat() / h
      return if (canvas > target) {
        val rw = target / canvas
        NRect((1f - rw) / 2f, 0f, rw, 1f)
      } else {
        val rh = canvas / target
        NRect(0f, (1f - rh) / 2f, 1f, rh)
      }
    }

    /** Snaps a block's centre to the canvas's middle lines when it passes within [threshold]; reports which lines it hit. */
    fun snap(p: Pt, threshold: Float = 0.02f): Pair<Pt, Guides> {
      val vx = abs(p.x - 0.5f) < threshold
      val hy = abs(p.y - 0.5f) < threshold
      return Pt(if (vx) 0.5f else p.x, if (hy) 0.5f else p.y) to Guides(vertical = vx, horizontal = hy)
    }
  }
}

data class Guides(val vertical: Boolean = false, val horizontal: Boolean = false)

/** Keeps a gesture's result inside what the document accepts, so a wild pinch never produces an op the desktop refuses. */
fun TextLayer.clamped(): TextLayer = copy(
  size = size.coerceIn(0.005f, 1f),
  scale = scale.coerceIn(0.1f, 10f),
  rotation = ((rotation + 180f).mod(360f) - 180f),
  pos = Pt(pos.x.coerceIn(-0.5f, 1.5f), pos.y.coerceIn(-0.5f, 1.5f)),
)
