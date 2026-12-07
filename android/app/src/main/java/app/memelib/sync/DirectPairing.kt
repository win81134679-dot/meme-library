package app.memelib.sync

import app.memelib.model.DeviceId
import app.memelib.pair.DirectLink
import app.memelib.pair.PairToken
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import okhttp3.OkHttpClient
import java.net.Inet4Address
import java.net.NetworkInterface
import java.util.concurrent.TimeUnit

/** What became of trying a secret on the computer. */
sealed interface PairOutcome {
  /** [name] is the computer's display name when it sends one. */
  data class Paired(val addr: String, val link: DirectLink.Paired, val name: String? = null) : PairOutcome
  data class Refused(val refusal: PairRefusal, val serverMessage: String) : PairOutcome
  /** The computer stopped taking guesses from this phone's address for a while (§3 of docs/協定.md). */
  data class Throttled(val retryAfterSeconds: Long?) : PairOutcome
  /** No address answered as a meme library. */
  data object NotFound : PairOutcome
}

/** Sentence for the screen: what went wrong and what to do next. */
fun PairOutcome.Refused.userMessage(): String = when (refusal) {
  // The computer's message carries how many tries are left, so it is shown as is.
  PairRefusal.WRONG_PIN -> "${serverMessage.trimEnd('。')}。請對照電腦畫面再輸入一次。"
  PairRefusal.PIN_BURNED -> "錯太多次，這組號碼已經作廢。請在電腦上按「換一組」，再輸入新的號碼。"
  PairRefusal.PIN_EXPIRED -> "號碼過期了（5 分鐘有效）。請在電腦上按「換一組」，再輸入新的號碼。"
  PairRefusal.NO_PIN -> "電腦上沒有等待中的號碼。請在電腦的「設定 › 手機同步」產生一組號碼。"
  PairRefusal.PAIR_TOKEN_EXPIRED -> "這個 QR 碼過期了。請在電腦上按「換一組」，再掃新的 QR 碼。"
  PairRefusal.PAIR_TOKEN_INVALID -> "這個 QR 碼已經用過或電腦不認得了。請在電腦上按「換一組」，再掃新的 QR 碼。"
  PairRefusal.SELF_DEVICE -> "這支手機的裝置代號跟電腦一樣，不能配對。請重新安裝手機上的梗圖庫再試。"
  PairRefusal.OTHER -> "電腦拒絕配對：$serverMessage"
}

fun PairOutcome.Throttled.userMessage(): String {
  val minutes = retryAfterSeconds?.let { maxOf(1L, (it + 59) / 60) }
  return if (minutes == null) "嘗試太多次，請過幾分鐘再試。" else "嘗試太多次，請 $minutes 分鐘後再試。"
}

const val PC_NOT_FOUND =
  "找不到電腦。請確認手機和電腦連在同一個 VPN 或 Wi-Fi，而且電腦上的梗圖庫開著。"

/**
 * Finds the computer on the network and trades a PIN or a QR pair_token for a device token.
 * [clientFor] builds the HTTP client for one address; tests point it at a local server.
 */
class DirectPairing(
  private val device: DeviceId,
  private val name: String,
  private val clientFor: (String) -> DirectClient = { DirectClient(it) },
  private val probeFor: (String) -> DirectClient = { DirectClient(it, probeHttp) },
) {
  /** The QR code's own addresses, in order. A refusal is final: the same token will not work on another address. */
  suspend fun redeemQr(addrs: List<String>, token: PairToken): PairOutcome {
    for (addr in addrs) {
      when (val out = attempt(addr, PairSecret.Qr(token))) {
        null -> continue
        else -> return out
      }
    }
    return PairOutcome.NotFound
  }

  /**
   * Asks every address in [candidates] whether it is a meme library, then offers the PIN to each one that is.
   * A computer without a pending PIN answers `no_pin` without counting a failure, so trying the wrong one is harmless.
   */
  suspend fun pairWithCode(pin: Pin, candidates: List<String>): PairOutcome {
    val found = findLibraries(candidates)
    var answer: PairOutcome? = null
    for (addr in found) {
      when (val out = attempt(addr, PairSecret.Code(pin))) {
        is PairOutcome.Paired -> return out
        // "no PIN waiting" is what every other computer says, so any other answer is the one worth showing.
        is PairOutcome.Refused, is PairOutcome.Throttled ->
          if (answer == null || (answer as? PairOutcome.Refused)?.refusal == PairRefusal.NO_PIN) answer = out
        else -> {}
      }
    }
    return answer ?: PairOutcome.NotFound
  }

  /** The addresses that answer `GET /status` as a meme library, in the order given. */
  suspend fun findLibraries(candidates: List<String>): List<String> = coroutineScope {
    val gate = Semaphore(PROBE_PARALLEL)
    candidates.distinct().map { addr ->
      async {
        gate.withPermit {
          addr.takeIf { runCatching { probeFor(it).publicStatus().app == "meme" }.getOrDefault(false) }
        }
      }
    }.awaitAll().filterNotNull()
  }

  /** null when the address could not be reached at all. */
  private suspend fun attempt(addr: String, secret: PairSecret): PairOutcome? = try {
    val resp = clientFor(addr).pair(secret, device, name)
    PairOutcome.Paired(addr, DirectLink.Paired(resp.token, resp.device), resp.name?.takeIf { it.isNotBlank() })
  } catch (e: DirectError.Refused) {
    PairOutcome.Refused(e.refusal, e.serverMessage)
  } catch (e: DirectError.TooManyAttempts) {
    PairOutcome.Throttled(e.retryAfterSeconds)
  } catch (_: DirectError.Transport) {
    null
  }

  companion object {
    private const val PROBE_PARALLEL = 64

    private val probeHttp: OkHttpClient = OkHttpClient.Builder()
      .followRedirects(false).followSslRedirects(false)
      .connectTimeout(700, TimeUnit.MILLISECONDS).readTimeout(1500, TimeUnit.MILLISECONDS).callTimeout(2, TimeUnit.SECONDS)
      .build()
  }
}

/** Where to look for the computer when all the user has is the six-digit code. */
object LanCandidates {
  /**
   * [known] first (addresses from an earlier pairing), then every host of each local private IPv4 /24, the VPN's
   * 192.168.25.x first. Networks wider than /24 are only searched in the phone's own /24: a /16 is 65 thousand hosts.
   */
  fun of(known: List<String>, local: List<Inet4Address>, port: Int = Protocol.PORT): List<String> {
    val nets = local.filter { it.isSiteLocalAddress }.map { it.address }
      .sortedBy { if (it[0] == 192.toByte() && it[1] == 168.toByte() && it[2] == 25.toByte()) 0 else 1 }
    val self = local.map { it.hostAddress }.toSet()
    val scan = nets.flatMap { a ->
      val prefix = "${a[0].toInt() and 0xff}.${a[1].toInt() and 0xff}.${a[2].toInt() and 0xff}"
      (1..254).map { "$prefix.$it" }.filter { it !in self }
    }
    return (known + scan.map { "$it:$port" }).distinct()
  }

  fun localAddresses(): List<Inet4Address> = runCatching {
    NetworkInterface.getNetworkInterfaces().toList()
      .filter { it.isUp && !it.isLoopback }
      .flatMap { it.inetAddresses.toList() }
      .filterIsInstance<Inet4Address>()
  }.getOrDefault(emptyList())
}
