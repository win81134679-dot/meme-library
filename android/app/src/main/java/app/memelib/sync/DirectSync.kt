package app.memelib.sync

import app.memelib.data.Blobs
import app.memelib.data.MemeStore
import app.memelib.model.Applied
import app.memelib.model.DeviceId
import app.memelib.model.MemeFacts
import app.memelib.model.Sha256

data class DirectReport(
  val pcDevice: DeviceId,
  val pulledNew: Int = 0,
  val pulledDuplicate: Int = 0,
  val pushed: Int = 0,
  val thumbsDown: Int = 0,
  val blobsDown: Int = 0,
  val blobsUp: Int = 0,
)

/**
 * The phone's side of one direct sync round, in the same order as the desktop's `sync::run` (docs/協定.md §5):
 * status, pull, push, thumbnails (originals only when [fetchBlobs]), then upload what the computer is missing.
 *
 * Every step works out what to do from what exists now, so a round cut off anywhere is finished by the next one:
 * a pulled page and the cursor commit in one transaction, and pushing starts from what the computer says it has.
 */
class DirectSync(private val store: MemeStore, private val blobs: Blobs) {
  suspend fun run(peer: Peer, fetchBlobs: Boolean = false): DirectReport {
    val status = peer.status()
    if (!status.paired) throw DirectError.Unauthorized()
    if (status.device == store.deviceId) throw DirectError.Protocol("電腦的裝置代號跟這支手機一樣（同一個庫或複製出來的庫）")
    val pc = status.device
    var report = DirectReport(pc)

    var since = LogPos(store.cursor(pc.value))
    while (true) {
      val page = peer.pull(since, Protocol.PAGE_MAX)
      if (since > page.head) {
        since = LogPos(0)
        continue
      }
      if (page.next < since || (page.more && page.next == since) || page.changes.size > Protocol.PAGE_MAX) {
        throw DirectError.Protocol("頁的游標不前進：since ${since.value} → next ${page.next.value}，more=${page.more}")
      }
      page.changes.firstOrNull { it.seq.value !in 1..Protocol.MAX_COUNTER || it.lamport.value !in 0..Protocol.MAX_COUNTER }?.let {
        throw DirectError.Protocol("${it.device} 的第 ${it.seq.value} 筆：seq 要在 1..${Protocol.MAX_COUNTER}、lamport 不能超過 ${Protocol.MAX_COUNTER}")
      }
      val results = store.applyPage(page.changes, pc.value, page.next.value)
      report = report.copy(
        pulledNew = report.pulledNew + results.count { it == Applied.New },
        pulledDuplicate = report.pulledDuplicate + results.count { it == Applied.Duplicate },
      )
      since = page.next
      if (!page.more) break
    }

    var have = status.haveFromYou?.value ?: throw DirectError.Protocol("已配對的 status 沒有 have_from_you")
    while (true) {
      val batch = store.ownChangesAfter(have, Protocol.PAGE_MAX)
      if (batch.isEmpty()) break
      val results = peer.push(batch)
      if (results.size != batch.size) throw DirectError.Protocol("推了 ${batch.size} 筆，回了 ${results.size} 個結果")
      report = report.copy(pushed = report.pushed + results.count { it == ApplyResult.NEW })
      have = batch.last().seq.value
    }

    for (meme in store.memes.value) {
      if (fetchBlobs && fetchOriginal(peer, meme.facts)) report = report.copy(blobsDown = report.blobsDown + 1)
      val thumb = blobs.thumb(meme.sha256)
      if (!thumb.isFile) {
        val bytes = peer.getThumb(meme.sha256) ?: continue
        blobs.writeAtomically(thumb, bytes)
        report = report.copy(thumbsDown = report.thumbsDown + 1)
      }
    }

    while (true) {
      var uploaded = 0
      for (sha in peer.missingBlobs()) {
        val bytes = localOriginal(sha) ?: continue
        peer.putBlob(sha, bytes)
        uploaded++
      }
      report = report.copy(blobsUp = report.blobsUp + uploaded)
      if (uploaded == 0) break
    }
    return report
  }

  /** True when the original was downloaded just now. Bytes whose hash is not the name never reach disk. */
  suspend fun fetchOriginal(peer: Peer, facts: MemeFacts): Boolean {
    val file = blobs.original(facts.sha256, facts.kind)
    if (file.isFile) return false
    val bytes = peer.getBlob(facts.sha256) ?: return false
    val actual = Sha256.of(bytes)
    if (actual != facts.sha256) throw DirectError.HashMismatch(facts.sha256, actual)
    blobs.writeAtomically(file, bytes)
    return true
  }

  private fun localOriginal(sha: Sha256): ByteArray? {
    val meme = store.findBySha(sha) ?: return null
    return blobs.original(meme).takeIf { it.isFile }?.readBytes()
  }
}
