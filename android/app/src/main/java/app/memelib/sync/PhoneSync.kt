package app.memelib.sync

import app.memelib.cloud.BlobFetch
import app.memelib.cloud.CloudConfig
import app.memelib.cloud.CloudCursor
import app.memelib.cloud.CloudError
import app.memelib.cloud.Mailbox
import app.memelib.cloud.PostReport
import app.memelib.cloud.PullReport
import app.memelib.cloud.Remote
import app.memelib.cloud.S3Remote
import app.memelib.data.Blobs
import app.memelib.data.MemeStore
import app.memelib.model.DeviceId
import app.memelib.model.Meme
import app.memelib.pair.DirectLink
import app.memelib.pair.PairedPc
import app.memelib.pair.PairingStore
import app.memelib.pair.PcKey
import app.memelib.pair.Route
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import okhttp3.OkHttpClient
import java.util.concurrent.TimeUnit

/** Asks whether the paired computer can be reached right now. */
interface PcLink {
  /** The first address whose `GET /status` is a meme library (and, when [device] is known, that very computer); else null. */
  suspend fun reach(addrs: List<String>, device: DeviceId?): String?
}

class HttpPcLink(
  private val http: OkHttpClient = OkHttpClient.Builder().followRedirects(false)
    .connectTimeout(2, TimeUnit.SECONDS).readTimeout(2, TimeUnit.SECONDS).callTimeout(4, TimeUnit.SECONDS).build(),
) : PcLink {
  override suspend fun reach(addrs: List<String>, device: DeviceId?): String? = addrs.firstOrNull { addr ->
    try {
      val st = DirectClient(addr, http).publicStatus()
      st.app == "meme" && (device == null || st.device == device)
    } catch (_: DirectError) {
      false
    } catch (_: IllegalArgumentException) {
      false
    }
  }
}

/** Which way a sync goes. */
sealed interface SyncRoute {
  data class Direct(val addr: String, val link: DirectLink.Paired) : SyncRoute
  data object Cloud : SyncRoute
  /** The computer answers but this phone has no token for it and there is no cloud to fall back on. */
  data object NeedsCode : SyncRoute
  data object Unreachable : SyncRoute
}

/** The computer when it answers and this phone holds a token for it; the cloud when it does not; otherwise nowhere. */
fun planRoute(pc: PairedPc, reachableAddr: String?): SyncRoute {
  val direct = pc.direct
  return when {
    reachableAddr != null && direct is DirectLink.Paired -> SyncRoute.Direct(reachableAddr, direct)
    pc.cloudUsable -> SyncRoute.Cloud
    reachableAddr != null -> SyncRoute.NeedsCode
    else -> SyncRoute.Unreachable
  }
}

sealed interface SyncOutcome {
  data object NotPaired : SyncOutcome
  data object Unreachable : SyncOutcome
  data object NeedsCode : SyncOutcome
  data class Direct(val addr: String, val report: DirectReport) : SyncOutcome
  data class Cloud(val pulled: PullReport, val posted: PostReport) : SyncOutcome
  data class Failed(val message: String, val error: Throwable) : SyncOutcome
}

const val NEEDS_CODE_MESSAGE = "連得到電腦，但這支手機還沒跟它直連配對。請在「連到電腦」輸入電腦上的 6 碼。"
const val UNREACHABLE_MESSAGE = "連不到電腦，也沒有開雲端"

/** Sentence for the screen. */
fun DirectError.userMessage(): String = when (this) {
  is DirectError.Unauthorized -> "電腦說這支手機沒有配對（可能在電腦上移除了，或電腦換了庫）。請重新配對。"
  is DirectError.Transport -> "連到電腦時斷線了，下次同步會從斷掉的地方接著做。"
  is DirectError.Refused -> PairOutcome.Refused(refusal, serverMessage).userMessage()
  is DirectError.TooManyAttempts -> PairOutcome.Throttled(retryAfterSeconds).userMessage()
  is DirectError.Forbidden, is DirectError.BadRequest, is DirectError.Protocol, is DirectError.HashMismatch ->
    "電腦回的資料不對，這一輪沒做完：$message"
}

/**
 * Wires the pairings, the direct protocol, the cloud mailboxes and the library together for the screens.
 * A round with one computer goes to it when it answers and to its cloud when it does not; each computer's result is
 * written back to its pairing, so the settings page reads it from there.
 */
class PhoneSync(
  private val store: suspend () -> MemeStore,
  private val blobs: Blobs,
  private val pairing: PairingStore,
  private val deviceName: String,
  private val link: PcLink = HttpPcLink(),
  private val clientFor: (String) -> DirectClient = { DirectClient(it) },
  private val remoteFor: (CloudConfig) -> Remote = { S3Remote(it) },
  private val fetchAllOriginals: () -> Boolean = { false },
  private val now: () -> Long = System::currentTimeMillis,
) {
  private val lock = Mutex()
  private val _running = MutableStateFlow(false)
  val running: StateFlow<Boolean> get() = _running

  private fun mailbox(s: MemeStore, cfg: CloudConfig) = Mailbox(remoteFor(cfg), s, blobs)

  suspend fun pairer(): DirectPairing = DirectPairing(store().deviceId, deviceName, clientFor)

  /** One round with every paired computer, in the order they were paired. Empty when nothing is paired. */
  suspend fun syncAll(): Map<PcKey, SyncOutcome> =
    pairing.state.value.map { it.key }.associateWith { syncOne(it) }

  /** One round with one computer. Safe to call twice at once; the second waits its turn. */
  suspend fun syncOne(key: PcKey): SyncOutcome = lock.withLock {
    val paired = pairing.find(key) ?: return@withLock SyncOutcome.NotPaired
    _running.value = true
    val outcome = try {
      val addr = reach(paired)
      val pc = if (addr != null) redeemPending(paired, addr) else paired
      when (val route = planRoute(pc, addr)) {
        is SyncRoute.Direct -> directRound(pc, route)
        SyncRoute.Cloud -> cloudRound(pc)
        SyncRoute.NeedsCode -> SyncOutcome.NeedsCode
        SyncRoute.Unreachable -> SyncOutcome.Unreachable
      }
    } catch (e: CloudError) {
      SyncOutcome.Failed(e.userMessage(), e)
    } catch (e: DirectError) {
      SyncOutcome.Failed(e.userMessage(), e)
    } finally {
      _running.value = false
    }
    when (outcome) {
      is SyncOutcome.Direct -> pairing.markSynced(key, now(), Route.DIRECT)
      is SyncOutcome.Cloud -> pairing.markSynced(key, now(), Route.CLOUD)
      is SyncOutcome.Failed ->
        pairing.markFailed(key, outcome.message, unreachable = outcome.error is DirectError.Transport || outcome.error is CloudError.Transport)
      SyncOutcome.Unreachable -> pairing.markFailed(key, UNREACHABLE_MESSAGE, unreachable = true)
      SyncOutcome.NeedsCode -> pairing.markFailed(key, NEEDS_CODE_MESSAGE)
      SyncOutcome.NotPaired -> Unit
    }
    outcome
  }

  /**
   * Unpairs one computer on this phone: its tokens and cloud settings go, and so does the cloud cursor kept for its
   * mailbox. The library (every Change and picture, the computer's included) stays. Waits for a round in progress, so a
   * round cannot write that computer's cursor back after it is gone. The computer keeps its own record of this phone
   * until it is removed there (docs/協定.md §3 has no request for a phone to unpair itself).
   */
  suspend fun forget(key: PcKey): Boolean = lock.withLock {
    val removed = pairing.remove(key)
    store().deleteMeta(cursorKey(key))
    removed
  }

  private suspend fun reach(pc: PairedPc): String? =
    if (pc.addrs.isEmpty()) null else link.reach(pc.addrs, (pc.direct as? DirectLink.Paired)?.pcDevice)

  /** A QR code scanned away from the computer: its pair_token is traded the first time the computer answers. */
  private suspend fun redeemPending(pc: PairedPc, addr: String): PairedPc {
    val pending = pc.direct as? DirectLink.Pending ?: return pc
    val next = if (pending.expiresAt.ms <= now()) {
      DirectLink.None
    } else {
      when (val out = pairer().redeemQr(listOf(addr), pending.pairToken)) {
        is PairOutcome.Paired -> out.link
        is PairOutcome.Refused -> DirectLink.None
        // Throttled is "not now", not "no": keep the token and try on a later round.
        is PairOutcome.Throttled, PairOutcome.NotFound -> return pc
      }
    }
    pairing.setDirect(pc.key, next)
    return pairing.find(pc.key) ?: pc
  }

  /**
   * When the computer stops answering or no longer knows this phone halfway, the cloud (if on) finishes the round;
   * a forgotten token is dropped so the settings page asks for a new pairing instead of retrying it forever.
   */
  private suspend fun directRound(pc: PairedPc, route: SyncRoute.Direct): SyncOutcome {
    val s = store()
    return try {
      val report = DirectSync(s, blobs).run(clientFor(route.addr).peer(route.link.token), fetchAllOriginals())
      SyncOutcome.Direct(route.addr, report)
    } catch (e: DirectError) {
      if (e is DirectError.Unauthorized) pairing.setDirect(pc.key, DirectLink.None)
      val fallback = e is DirectError.Unauthorized || e is DirectError.Transport
      if (fallback && pc.cloudUsable) cloudRound(pc) else SyncOutcome.Failed(e.userMessage(), e)
    }
  }

  private suspend fun cloudRound(pc: PairedPc): SyncOutcome {
    val s = store()
    val box = mailbox(s, pc.cloud!!)
    val cursor = CloudCursor.fromJson(s.meta(cursorKey(pc.key)))
    try {
      val posted = box.postInbox(cursor)
      val pulled = box.pull(cursor)
      return SyncOutcome.Cloud(pulled, posted)
    } finally {
      s.putMeta(cursorKey(pc.key), cursor.toJson())
    }
  }

  /** "Copy share link": a 7-day URL to the original in the first bucket that has it. */
  suspend fun shareLink(meme: Meme): String {
    val clouds = pairing.state.value.filter { it.cloudUsable }
    if (clouds.isEmpty()) throw CloudError.Config("還沒開雲端")
    val s = store()
    var notThere: CloudError.NotInCloud? = null
    for (pc in clouds) {
      try {
        return mailbox(s, pc.cloud!!).shareUrl(meme.sha256)
      } catch (e: CloudError.NotInCloud) {
        notThere = e
      }
    }
    throw notThere!!
  }

  /**
   * Before sharing: downloads the originals this phone does not have, from a computer that answers, else from a cloud.
   * Returns the pictures none of them could supply.
   */
  suspend fun ensureOriginals(memes: List<Meme>): List<Meme> {
    var missing = memes.filter { !blobs.original(it).isFile }
    val pcs = pairing.state.value
    if (missing.isEmpty() || pcs.isEmpty()) return missing
    val s = store()
    for (pc in pcs) {
      if (missing.isEmpty()) return missing
      val direct = pc.direct as? DirectLink.Paired ?: continue
      val addr = reach(pc) ?: continue
      val peer = clientFor(addr).peer(direct.token)
      val sync = DirectSync(s, blobs)
      missing = missing.filter { m ->
        try {
          !sync.fetchOriginal(peer, m.facts)
        } catch (_: DirectError) {
          true
        }
      }
    }
    for (pc in pcs.filter { it.cloudUsable }) {
      if (missing.isEmpty()) return missing
      val box = mailbox(s, pc.cloud!!)
      missing = missing.filter { m ->
        try {
          box.fetchBlob(m.facts) == BlobFetch.NOT_IN_CLOUD
        } catch (_: CloudError) {
          true
        }
      }
    }
    return missing
  }

  private companion object {
    fun cursorKey(key: PcKey) = "cloud_cursor/${key.value}"
  }
}
