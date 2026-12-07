package app.memelib.cloud

import app.memelib.data.Blobs
import app.memelib.data.MemeStore
import app.memelib.model.Applied
import app.memelib.model.Change
import app.memelib.model.DeviceId
import app.memelib.model.MemeFacts
import app.memelib.model.Op
import app.memelib.model.ParseError
import app.memelib.model.Sha256
import app.memelib.model.WireJson
import kotlinx.serialization.SerializationException
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer

/** Every kind of object in the mailbox. Strings only appear in [objectKey] and [parse]; spec: docs/雲端信箱.md. */
sealed interface MailKey {
  fun objectKey(): ObjectKey

  /** `changes/<device>/<from>-<to>.json`: the desktop's journal positions `from..=to`. */
  data class Segment(val device: DeviceId, val from: Long, val to: Long) : MailKey {
    override fun objectKey() = ObjectKey.of("$CHANGES_ROOT$device/${pad(from, 12)}-${pad(to, 12)}.json")
  }

  data class Blob(val sha: Sha256) : MailKey {
    override fun objectKey() = ObjectKey.of("$BLOBS_ROOT$sha")
  }

  data class Thumb(val sha: Sha256) : MailKey {
    override fun objectKey() = ObjectKey.of("$THUMBS_ROOT$sha")
  }

  /** `inbox/<device>/<lamport>-<seq>.json`: one change from the phone. */
  data class InboxChange(val device: DeviceId, val lamport: Long, val seq: Long) : MailKey {
    override fun objectKey() = ObjectKey.of("$INBOX_ROOT$device/${pad(lamport, 20)}-${pad(seq, 20)}.json")
  }

  data class InboxBlob(val device: DeviceId, val sha: Sha256) : MailKey {
    override fun objectKey() = ObjectKey.of("$INBOX_ROOT$device/blobs/$sha")
  }

  companion object {
    const val CHANGES_ROOT = "changes/"
    const val BLOBS_ROOT = "blobs/"
    const val THUMBS_ROOT = "thumbs/"
    const val INBOX_ROOT = "inbox/"

    private fun pad(n: Long, width: Int) = n.toString().padStart(width, '0')

    /** Keys this app does not know (the user's own files, future kinds) are `null`. Zero padding is optional when reading. */
    fun parse(key: String): MailKey? = try {
      when {
        key.startsWith(CHANGES_ROOT) -> {
          val (device, file) = key.removePrefix(CHANGES_ROOT).split('/', limit = 2).also { if (it.size != 2) return null }
          val (from, to) = file.removeSuffix(".json").takeIf { file.endsWith(".json") }?.split('-', limit = 2)
            ?.takeIf { it.size == 2 } ?: return null
          Segment(DeviceId.parse(device), digits(from) ?: return null, digits(to) ?: return null)
        }
        key.startsWith(BLOBS_ROOT) -> Blob(Sha256.parse(key.removePrefix(BLOBS_ROOT)))
        key.startsWith(THUMBS_ROOT) -> Thumb(Sha256.parse(key.removePrefix(THUMBS_ROOT)))
        key.startsWith(INBOX_ROOT) -> {
          val (deviceText, file) = key.removePrefix(INBOX_ROOT).split('/', limit = 2).also { if (it.size != 2) return null }
          val device = DeviceId.parse(deviceText)
          if (file.startsWith("blobs/")) {
            InboxBlob(device, Sha256.parse(file.removePrefix("blobs/")))
          } else {
            if (!file.endsWith(".json")) return null
            val parts = file.removeSuffix(".json").split('-', limit = 2)
            if (parts.size != 2) return null
            InboxChange(device, digits(parts[0]) ?: return null, digits(parts[1]) ?: return null)
          }
        }
        else -> null
      }
    } catch (_: ParseError) {
      null
    }

    private fun digits(s: String): Long? = if (s.isNotEmpty() && s.all { it in '0'..'9' }) s.toLongOrNull() else null

    fun segmentsPrefix(device: DeviceId) = "$CHANGES_ROOT$device/"
    fun inboxBlobsPrefix(device: DeviceId) = "$INBOX_ROOT$device/blobs/"
  }
}

/**
 * How far this phone has got with the cloud. Only a time saver: lose it and the next run starts over with the same
 * result, because changes are de-duplicated on (device, seq).
 */
@Serializable
class CloudCursor(
  /** For each pushing device, the last journal position pulled. */
  val pulled: MutableMap<String, Long> = mutableMapOf(),
  /** Own changes up to this seq have been put in the inbox. */
  var posted: Long = 0,
) {
  fun toJson(): String = WireJson.encodeToString(serializer(), this)

  companion object {
    fun fromJson(text: String?): CloudCursor = text?.let { runCatching { WireJson.decodeFromString(serializer(), it) }.getOrNull() } ?: CloudCursor()
  }
}

class PullReport(
  val applied: Int,
  val duplicates: Int,
  val thumbsFetched: Int,
  val blobsFetched: Int,
  val missingThumbs: List<Sha256>,
  val missingBlobs: List<Sha256>,
)

class PostReport(val changes: Int, val blobsUploaded: Int)

enum class BlobFetch { DOWNLOADED, ALREADY_LOCAL, NOT_IN_CLOUD }

/**
 * The phone's side of the mailbox. Each operation works out what is missing from what the cloud and the phone hold now,
 * so running it twice, or after a crash, ends in the same state. Order matters for that: the desktop puts blobs before
 * the change segments that mention them, and the phone puts a picture's original before its change file.
 */
class Mailbox(private val remote: Remote, private val store: MemeStore, private val blobs: Blobs) {
  /**
   * Applies the desktop's change segments in order. A missing segment is an error, never skipped: skipping it would
   * leave the library permanently short of those changes while the cursor moved on.
   */
  suspend fun pull(cursor: CloudCursor, fetchBlobs: Boolean = false): PullReport {
    val byDevice = sortedMapOf<String, MutableList<MailKey.Segment>>()
    for (o in remote.list(MailKey.CHANGES_ROOT)) {
      val k = MailKey.parse(o.key.value)
      if (k is MailKey.Segment) byDevice.getOrPut(k.device.value) { mutableListOf() } += k
    }
    var applied = 0
    var duplicates = 0
    var thumbs = 0
    var blobCount = 0
    val missingThumbs = mutableListOf<Sha256>()
    val missingBlobs = mutableListOf<Sha256>()
    for ((device, segments) in byDevice) {
      var have = cursor.pulled[device] ?: 0L
      for (seg in segments.sortedWith(compareBy({ it.from }, { it.to }))) {
        if (seg.to <= have) continue
        if (seg.from > have + 1) throw CloudError.SegmentGap(seg.device, have, seg.from)
        val bytes = remote.get(seg.objectKey()) ?: throw CloudError.Corrupt("${seg.objectKey()} 列得到卻讀不到")
        val changes = try {
          WireJson.decodeFromString(ListSerializer(Change.serializer()), String(bytes, Charsets.UTF_8))
        } catch (e: SerializationException) {
          throw CloudError.Corrupt("${seg.objectKey()} 不是 Change 陣列：${e.message}")
        } catch (e: ParseError) {
          throw CloudError.Corrupt("${seg.objectKey()} 裡有不合法的值：${e.message}")
        }
        for (change in changes) {
          when (store.apply(change)) {
            Applied.New -> applied++
            Applied.Duplicate -> duplicates++
          }
          val facts = (change.op as? Op.AddMeme) ?: continue
          if (fetchThumb(facts)) thumbs++ else if (!blobs.thumb(facts.sha256).isFile) missingThumbs += facts.sha256
          if (fetchBlobs) {
            when (fetchBlob(facts)) {
              BlobFetch.DOWNLOADED -> blobCount++
              BlobFetch.ALREADY_LOCAL -> {}
              BlobFetch.NOT_IN_CLOUD -> missingBlobs += facts.sha256
            }
          }
        }
        have = seg.to
        cursor.pulled[device] = have
      }
    }
    return PullReport(applied, duplicates, thumbs, blobCount, missingThumbs, missingBlobs)
  }

  /** True when a thumbnail was downloaded just now; false when it is already here or the cloud has none. */
  private suspend fun fetchThumb(facts: MemeFacts): Boolean {
    val file = blobs.thumb(facts.sha256)
    if (file.isFile) return false
    val bytes = remote.get(MailKey.Thumb(facts.sha256).objectKey()) ?: return false
    blobs.writeAtomically(file, bytes)
    return true
  }

  /** Brings one original to the phone; bytes whose hash is not the name never reach disk. */
  suspend fun fetchBlob(facts: MemeFacts): BlobFetch {
    val file = blobs.original(facts.sha256, facts.kind)
    if (file.isFile) return BlobFetch.ALREADY_LOCAL
    val bytes = remote.get(MailKey.Blob(facts.sha256).objectKey()) ?: return BlobFetch.NOT_IN_CLOUD
    checkHash(bytes, facts.sha256, "雲端 blobs/")
    blobs.writeAtomically(file, bytes)
    return BlobFetch.DOWNLOADED
  }

  /** A link good for 7 days. The original has to be in the cloud already (the desktop pushes it). */
  suspend fun shareUrl(sha: Sha256, ttlSecs: Long = SHARE_TTL_SECS): String {
    val key = MailKey.Blob(sha).objectKey()
    if (remote.head(key) == null) throw CloudError.NotInCloud(sha)
    return remote.presignGet(key, ttlSecs)
  }

  /** Puts this phone's own changes after `cursor.posted` into the inbox, each picture's original first. */
  suspend fun postInbox(cursor: CloudCursor): PostReport {
    val device = store.deviceId
    var changes = 0
    var uploaded = 0
    var haveBlobs: MutableSet<Sha256>? = null
    while (true) {
      val batch = store.ownChangesAfter(cursor.posted, SEGMENT_MAX)
      if (batch.isEmpty()) return PostReport(changes, uploaded)
      for (change in batch) {
        val facts = change.op as? Op.AddMeme
        if (facts != null) {
          val have = haveBlobs ?: remote.list(MailKey.inboxBlobsPrefix(device))
            .mapNotNullTo(mutableSetOf<Sha256>()) { (MailKey.parse(it.key.value) as? MailKey.InboxBlob)?.sha }
            .also { haveBlobs = it }
          if (facts.sha256 !in have) {
            val file = blobs.original(facts.sha256, facts.kind)
            if (!file.isFile) throw CloudError.MissingLocalBlob(facts.sha256)
            val bytes = file.readBytes()
            checkHash(bytes, facts.sha256, file.name)
            remote.put(MailKey.InboxBlob(device, facts.sha256).objectKey(), bytes, facts.kind.mime)
            have += facts.sha256
            uploaded++
          }
        }
        val key = MailKey.InboxChange(device, change.lamport.value, change.seq.value).objectKey()
        remote.put(key, WireJson.encodeToString(Change.serializer(), change).toByteArray(Charsets.UTF_8), "application/json")
        changes++
        cursor.posted = change.seq.value
      }
    }
  }

  private fun checkHash(bytes: ByteArray, expected: Sha256, origin: String) {
    val actual = Sigv4.sha256Hex(bytes)
    if (actual != expected.hex) throw CloudError.HashMismatch(origin, expected, actual)
  }

  companion object {
    const val SEGMENT_MAX = 500
    const val SHARE_TTL_SECS = 7L * 24 * 3600
  }
}
