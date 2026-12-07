package app.memelib.share

import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import androidx.core.content.FileProvider
import app.memelib.data.Blobs
import app.memelib.model.MediaKind
import app.memelib.model.Meme

/** Sending out: the original file goes through FileProvider so the receiving app gets the exact bytes, not a re-encode. */
class ShareOut(private val context: Context, private val blobs: Blobs) {
  /** Pictures whose original is not on this phone yet cannot be sent; callers tell the user which. */
  fun sendable(memes: List<Meme>): List<Meme> = memes.filter { blobs.original(it).isFile }

  fun uri(m: Meme): Uri = FileProvider.getUriForFile(context, authority(context), blobs.original(m))

  fun chooser(memes: List<Meme>): Intent? {
    val ready = sendable(memes)
    if (ready.isEmpty()) return null
    val single = ready.size == 1
    val intent = Intent(if (single) Intent.ACTION_SEND else Intent.ACTION_SEND_MULTIPLE).apply {
      type = if (single) ready[0].facts.kind.mime else "image/*"
      val uris = ready.map(::uri)
      if (single) putExtra(Intent.EXTRA_STREAM, uris[0]) else putParcelableArrayListExtra(Intent.EXTRA_STREAM, ArrayList(uris))
      clipData = ClipData.newUri(context.contentResolver, "梗圖", uris[0]).also { clip -> uris.drop(1).forEach { clip.addItem(ClipData.Item(it)) } }
      addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
    return Intent.createChooser(intent, null)
  }

  /** Puts the picture on the clipboard as a content URI, which chat apps accept as an image paste. */
  fun copy(m: Meme): Boolean {
    if (!blobs.original(m).isFile) return false
    val cm = context.getSystemService(ClipboardManager::class.java)
    cm.setPrimaryClip(ClipData.newUri(context.contentResolver, "梗圖", uri(m)))
    return true
  }

  /**
   * The editor's "複製" without saving: the drawn PNG goes to cache/edits/ (one file, replaced each time) and onto the
   * clipboard as a content URI, the same way an original is copied.
   */
  fun copyBytes(bytes: ByteArray): Boolean = try {
    val dir = java.io.File(context.cacheDir, "edits").apply { mkdirs() }
    dir.listFiles()?.forEach { it.delete() }
    val file = java.io.File(dir, "${app.memelib.model.Sha256.of(bytes).hex.take(16)}.png").apply { writeBytes(bytes) }
    val uri = FileProvider.getUriForFile(context, authority(context), file)
    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newUri(context.contentResolver, "梗圖", uri))
    true
  } catch (_: Exception) {
    false
  }

  /**
   * "存到手機相簿": copies each original into Pictures/梗圖庫 (Movies/梗圖庫 for video) through MediaStore, which needs no
   * storage permission on Android 10+. The entry stays pending until its bytes are written, so the gallery never shows half a
   * file. Returns how many were saved; pictures whose original is not on the phone are skipped.
   */
  fun saveToGallery(memes: List<Meme>): Int = sendable(memes).count { m ->
    val video = m.facts.kind == MediaKind.MP4
    val collection = if (video) MediaStore.Video.Media.EXTERNAL_CONTENT_URI else MediaStore.Images.Media.EXTERNAL_CONTENT_URI
    val values = ContentValues().apply {
      put(MediaStore.MediaColumns.DISPLAY_NAME, "${m.sha256.hex.take(16)}.${m.facts.kind.ext}")
      put(MediaStore.MediaColumns.MIME_TYPE, m.facts.kind.mime)
      put(MediaStore.MediaColumns.RELATIVE_PATH, (if (video) Environment.DIRECTORY_MOVIES else Environment.DIRECTORY_PICTURES) + "/梗圖庫")
      put(MediaStore.MediaColumns.IS_PENDING, 1)
    }
    val resolver = context.contentResolver
    val uri = resolver.insert(collection, values) ?: return@count false
    try {
      resolver.openOutputStream(uri)!!.use { out -> blobs.original(m).inputStream().use { it.copyTo(out) } }
      resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
      true
    } catch (_: Exception) {
      resolver.delete(uri, null, null)
      false
    }
  }

  companion object {
    fun authority(context: Context) = "${context.packageName}.files"
  }
}
