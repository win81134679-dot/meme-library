package app.memelib.editor

import app.memelib.data.MemeStore
import app.memelib.model.Derived
import app.memelib.model.EditDocJson
import app.memelib.model.Meme
import app.memelib.model.Op
import app.memelib.model.Source
import app.memelib.model.TagId
import app.memelib.share.ImportResult
import app.memelib.share.Importer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * "Save as new": draw the document at full size, then take the same path as a picture shared in (hash dedup, thumbnail,
 * perceptual hash), with `derived_from` naming the source and carrying the document so the new picture can be reopened and
 * undone. The original is never written. The AddMeme is an ordinary change, so the next sync carries it to the computer.
 */
class EditorSaver(private val store: MemeStore, private val importer: Importer, private val renderer: Renderer) {

  suspend fun encode(doc: EditDoc): ByteArray = withContext(Dispatchers.Default) { Renderer.png(renderer.render(doc)) }

  suspend fun save(doc: EditDoc, tags: Collection<TagId> = emptyList()): Meme {
    val bytes = encode(doc)
    val derived = Derived(doc.base.primary, EditDocJson(doc.toJson()))
    val meme = when (val r = importer.importBytes(bytes, Source.Editor, derived)) {
      is ImportResult.Added -> r.meme
      // Identical pixels saved before: that picture is the result, its own history stays as it was.
      is ImportResult.Duplicate -> r.existing
      is ImportResult.Restored -> r.meme
      is ImportResult.Rejected -> throw RenderError("存不進去：${r.reason}")
    }
    for (t in tags) if (t !in meme.tags) store.record(Op.TagAdd(meme.id, t))
    return store.find(meme.id) ?: meme
  }

  companion object {
    /**
     * What opening [meme] in the editor starts from. A picture this editor (or the desktop's) saved reopens with its whole
     * history when every source picture is still here; otherwise the picture itself is the base.
     */
    fun start(meme: Meme, lookup: (app.memelib.model.MemeId) -> Meme?, hasOriginal: (Meme) -> Boolean): EditorState {
      val doc = meme.facts.derivedFrom?.let {
        try {
          EditDoc.parse(it.editDoc.json)
        } catch (_: EditError) {
          null
        }
      }
      val usable = doc != null && doc.base.memes.all { id -> lookup(id)?.let { !it.trashed && hasOriginal(it) } == true }
      return if (usable) EditorState.resume(doc!!) else EditorState.open(Base.Single(meme.id))
    }
  }
}
