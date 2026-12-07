package app.memelib.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import app.memelib.Graph
import app.memelib.pair.CameraScanner
import app.memelib.pair.DirectLink
import app.memelib.pair.PairedPc
import app.memelib.pair.PairingError
import app.memelib.pair.PairingPayload
import app.memelib.sync.LanCandidates
import app.memelib.sync.PC_NOT_FOUND
import app.memelib.sync.PairOutcome
import app.memelib.sync.Pin
import app.memelib.sync.userMessage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

const val PAIR_SEARCHING = "正在找電腦…"
const val PAIR_CONNECTING = "正在連到電腦…"

/**
 * Pairing from the camera or the six-digit code: connects [PairScreen] to the computer, the pairing store and the first sync.
 * A QR code is traded for a device token right away when one of its addresses answers; otherwise it is kept for later.
 */
@Composable
fun PairFlow(graph: Graph, start: PairMode = PairMode.SCAN, onClose: () -> Unit) {
  var ui by remember { mutableStateOf(PairUi(mode = start)) }
  var lastScan by remember { mutableStateOf<Pair<String, Long>?>(null) }
  val scope = rememberCoroutineScope()

  fun done(pc: PairedPc) {
    scope.launch { graph.sync.syncOne(pc.key) }
    ui = PairUi(paired = PairedSummary(pc.name, pc.addrs.firstOrNull(), pc.direct is DirectLink.Paired, pc.cloud != null))
  }

  fun scanned(text: String) {
    val nowMs = System.currentTimeMillis()
    val prev = lastScan
    if (ui.paired != null || ui.busy || (prev != null && prev.first == text && nowMs - prev.second < REPEAT_MS)) return
    lastScan = text to nowMs
    val payload = try {
      PairingPayload.decode(text, nowMs)
    } catch (e: PairingError) {
      ui = ui.copy(scanError = e.userMessage())
      return
    }
    if (payload.addrs.isEmpty()) return done(graph.pairing.pair(payload, DirectLink.None, nowMs))
    ui = ui.copy(scanError = null, notice = PAIR_CONNECTING, busy = true)
    scope.launch {
      ui = when (val out = graph.sync.pairer().redeemQr(payload.addrs, payload.pairToken)) {
        is PairOutcome.Paired -> return@launch done(graph.pairing.pair(payload, out.link, System.currentTimeMillis()))
        PairOutcome.NotFound ->
          return@launch done(graph.pairing.pair(payload, DirectLink.Pending(payload.pairToken, payload.expiresAt), System.currentTimeMillis()))
        is PairOutcome.Refused -> ui.copy(scanError = out.userMessage(), notice = null, busy = false)
        is PairOutcome.Throttled -> ui.copy(scanError = out.userMessage(), notice = null, busy = false)
      }
    }
  }

  fun submit(digits: String) {
    val pin = Pin.parse(digits)
    ui = ui.copy(digits = digits, codeError = null, notice = PAIR_SEARCHING, busy = true)
    scope.launch {
      val known = graph.pairing.state.value.flatMap { it.addrs }
      val candidates = withContext(Dispatchers.IO) { LanCandidates.of(known, LanCandidates.localAddresses()) }
      ui = when (val out = graph.sync.pairer().pairWithCode(pin, candidates)) {
        is PairOutcome.Paired -> return@launch done(graph.pairing.pairWithCode(out.addr, out.link, System.currentTimeMillis(), out.name))
        is PairOutcome.Refused -> ui.copy(codeError = out.userMessage(), notice = null, busy = false)
        is PairOutcome.Throttled -> ui.copy(codeError = out.userMessage(), notice = null, busy = false)
        PairOutcome.NotFound -> ui.copy(codeError = PC_NOT_FOUND, notice = null, busy = false)
      }
    }
  }

  PairScreen(
    ui = ui,
    actions = PairActions(
      onBack = onClose,
      onMode = { if (!ui.busy) ui = ui.copy(mode = it, scanError = null, codeError = null, notice = null) },
      onDigits = { d ->
        if (d.length == CODE_LENGTH) submit(d) else ui = ui.copy(digits = d, codeError = null, notice = null)
      },
      onClear = { ui = ui.copy(digits = "", codeError = null, notice = null) },
      onDone = onClose,
    ),
    camera = { m -> CameraScanner(::scanned, m, onUseCode = { ui = ui.copy(mode = PairMode.CODE) }) },
  )
}

private const val REPEAT_MS = 3_000L
