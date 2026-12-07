package app.memelib.data

import app.memelib.model.Meme
import app.memelib.model.MediaKind
import app.memelib.model.Sha256
import java.io.File

/**
 * Original files and thumbnails under filesDir. Names come from the content hash, so the same bytes can only be stored once
 * and a half-written file never carries a final name (written as `.part`, then renamed).
 */
class Blobs(private val root: File) {
  fun original(sha: Sha256, kind: MediaKind): File = File(root, "blobs/${sha.shard}/${sha.hex}.${kind.ext}")
  fun original(m: Meme): File = original(m.sha256, m.facts.kind)
  fun thumb(sha: Sha256): File = File(root, "thumbs/${sha.hex}.webp")
  fun thumb(m: Meme): File = thumb(m.sha256)

  fun writeAtomically(target: File, bytes: ByteArray) {
    target.parentFile?.mkdirs()
    val part = File(target.parentFile, target.name + ".part")
    part.writeBytes(bytes)
    if (!part.renameTo(target)) {
      part.delete()
      error("寫入失敗：${target.name}")
    }
  }

  /** Total bytes of originals, shown in settings. */
  fun originalsSize(): Long = File(root, "blobs").walkTopDown().filter { it.isFile }.sumOf { it.length() }
  fun thumbsSize(): Long = File(root, "thumbs").walkTopDown().filter { it.isFile }.sumOf { it.length() }
}
