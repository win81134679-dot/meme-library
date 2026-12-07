package app.memelib.data

import androidx.room.withTransaction
import app.memelib.model.Applied
import app.memelib.model.Change
import app.memelib.model.DeviceId
import app.memelib.model.Lamport
import app.memelib.model.Meme
import app.memelib.model.MemeId
import app.memelib.model.MemeState
import app.memelib.model.OcrText
import app.memelib.model.Op
import app.memelib.model.Seq
import app.memelib.model.Sha256
import app.memelib.model.Time
import app.memelib.model.WireJson
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * Persistent library. Every edit goes in as a [Change] and is applied by [MemeState.apply], the same rule the desktop and
 * the in-memory reference model use. Room is the durable copy; [memes] is the decoded view the screens observe,
 * updated only after a transaction commits.
 */
class MemeStore private constructor(
  private val db: MemeDatabase,
  private val now: () -> Long,
  val deviceId: DeviceId,
  private var nextSeq: Long,
  private var clock: Long,
  private val states: HashMap<MemeId, MemeState>,
  private val ocrs: HashMap<MemeId, OcrText>,
) {
  private val dao = db.dao()
  private val writer = Mutex()
  private val _memes = MutableStateFlow(snapshot())

  /** Every picture that has an AddMeme, trashed ones included, newest first. */
  val memes: StateFlow<List<Meme>> get() = _memes

  private val _recorded = MutableStateFlow(0L)

  /** Goes up once for every change this phone records (not for ones pulled in): what has to be sent to the computer. */
  val recorded: StateFlow<Long> get() = _recorded

  fun find(id: MemeId): Meme? = view(id)

  /** Identical bytes are the same picture: used to refuse duplicates. Trashed copies count. */
  fun findBySha(sha: Sha256): Meme? = _memes.value.firstOrNull { it.sha256 == sha }

  suspend fun apply(change: Change): Applied = writer.withLock { applyLocked(change) }

  /** Produce a new change from this device: next own seq, a lamport above everything seen. */
  suspend fun record(op: Op): Change = writer.withLock {
    val change = Change(Seq(nextSeq), deviceId, Lamport(clock + 1), Time(now()), op)
    applyLocked(change)
    _recorded.value += 1
    change
  }

  suspend fun setOcr(id: MemeId, ocr: OcrText) = writer.withLock {
    val state = states[id] ?: return@withLock
    db.withTransaction { dao.putMeme(row(id, state, ocr)) }
    ocrs[id] = ocr
    publish()
  }

  suspend fun changes(): List<Change> = dao.allChanges().map {
    WireJson.decodeFromString(Change.serializer(), it.op)
  }

  /** This device's own changes after [seq], oldest first: what the cloud inbox still has to receive. */
  suspend fun ownChangesAfter(seq: Long, limit: Int): List<Change> =
    dao.ownAfter(deviceId.value, seq, limit).map { WireJson.decodeFromString(Change.serializer(), it.op) }

  suspend fun meta(key: String): String? = dao.meta(key)?.value
  suspend fun putMeta(key: String, value: String) = dao.putMeta(MetaRow(key, value))
  suspend fun deleteMeta(key: String) = dao.deleteMeta(key)

  /** Where this device stopped reading [peer]'s journal (`devices.pulled_pos` on the desktop). */
  suspend fun cursor(peer: String): Long = dao.cursor(peer)?.pos ?: 0L

  /**
   * One page pulled from [peer] (the computer's device id) and the position it ends at, committed together:
   * cut off anywhere, the next round starts again from the first page that is not in.
   */
  suspend fun applyPage(changes: List<Change>, peer: String, pos: Long): List<Applied> =
    writer.withLock { applyAllLocked(changes, CursorRow(peer, pos)) }

  /** Ids that later ops point at but whose AddMeme has not arrived. */
  fun pendingIds(): List<MemeId> = states.filterValues { it.facts == null }.keys.sorted()

  private suspend fun applyLocked(change: Change): Applied = applyAllLocked(listOf(change), cursor = null).single()

  /** The in-memory view changes only after the transaction commits, so a failed batch leaves it as it was. */
  private suspend fun applyAllLocked(changes: List<Change>, cursor: CursorRow?): List<Applied> {
    val next = HashMap<MemeId, MemeState>()
    val fresh = ArrayList<Change>()
    val results = db.withTransaction {
      val out = changes.map { change ->
        val id = change.op.memeId
        val pos = dao.insertChange(
          ChangeRow(
            device = change.device.value, seq = change.seq.value, lamport = change.lamport.value, at = change.at.ms,
            op = WireJson.encodeToString(Change.serializer(), change),
          ),
        )
        if (pos == -1L) {
          Applied.Duplicate
        } else {
          val state = (next[id] ?: states[id] ?: MemeState()).apply(change)
          next[id] = state
          dao.putMeme(row(id, state, ocrs[id] ?: OcrText.NotRun))
          fresh += change
          Applied.New
        }
      }
      cursor?.let { dao.putCursor(it) }
      out
    }
    if (fresh.isEmpty()) return results
    states.putAll(next)
    for (change in fresh) {
      if (change.lamport.value > clock) clock = change.lamport.value
      if (change.device == deviceId && change.seq.value >= nextSeq) nextSeq = change.seq.value + 1
    }
    publish()
    return results
  }

  private fun row(id: MemeId, state: MemeState, ocr: OcrText) = MemeRow(
    id = id.value,
    state = WireJson.encodeToString(MemeState.serializer(), state),
    ocr = WireJson.encodeToString(OcrText.serializer(), ocr),
    sha256 = state.facts?.facts?.sha256?.hex,
  )

  private fun view(id: MemeId): Meme? = states[id]?.view(ocrs[id] ?: OcrText.NotRun)

  private fun snapshot(): List<Meme> =
    states.keys.mapNotNull { view(it) }.sortedByDescending { it.facts.addedAt.ms }

  private fun publish() {
    _memes.value = snapshot()
  }

  companion object {
    private const val DEVICE_KEY = "device_id"

    suspend fun open(db: MemeDatabase, now: () -> Long = System::currentTimeMillis): MemeStore {
      val dao = db.dao()
      val device = dao.meta(DEVICE_KEY)?.value?.let(DeviceId::parse)
        ?: DeviceId.generate().also { dao.putMeta(MetaRow(DEVICE_KEY, it.value)) }
      val states = HashMap<MemeId, MemeState>()
      val ocrs = HashMap<MemeId, OcrText>()
      for (row in dao.allMemes()) {
        val id = MemeId.parse(row.id)
        states[id] = WireJson.decodeFromString(MemeState.serializer(), row.state)
        ocrs[id] = WireJson.decodeFromString(OcrText.serializer(), row.ocr)
      }
      return MemeStore(db, now, device, dao.maxSeq(device.value) + 1, dao.maxLamport(), states, ocrs)
    }
  }
}
