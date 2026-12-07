package app.memelib.sync

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Keeps the phone and the computer in step without anyone pressing "sync".
 *
 * - [localChanged]: a round once the library has been quiet for [debounceMs], so ten tags in a row are one round.
 * - [foreground] `true`: a round right away, then one every [fastEveryMs] while the app stays in front, so pictures
 *   added on the computer show up on the phone within that time.
 * - After a round in which no computer answered directly (away from the VPN, computer off, cloud only), the next timed
 *   round waits [slowEveryMs] instead, so a phone off the VPN does not call the cloud every few seconds.
 *
 * [round] returns true when a computer answered directly. A round that throws is treated like one that did not.
 */
class AutoSync(
  scope: CoroutineScope,
  private val round: suspend () -> Boolean,
  private val debounceMs: Long = 2_000,
  private val fastEveryMs: Long = 15_000,
  private val slowEveryMs: Long = 5 * 60_000,
) {
  private enum class Kick { NOW, SOON, RECHECK }

  private val kicks = Channel<Kick>(Channel.UNLIMITED)

  @Volatile
  private var inFront = false

  init {
    scope.launch { loop() }
  }

  fun localChanged() {
    kicks.trySend(Kick.SOON)
  }

  fun foreground(on: Boolean) {
    inFront = on
    kicks.trySend(if (on) Kick.NOW else Kick.RECHECK)
  }

  private suspend fun loop() {
    var every = fastEveryMs
    while (true) {
      val kick = if (inFront) withTimeoutOrNull(every) { kicks.receive() } ?: Kick.NOW else kicks.receive()
      when (kick) {
        Kick.RECHECK -> continue
        Kick.SOON -> settle()
        Kick.NOW -> Unit
      }
      while (kicks.tryReceive().isSuccess) Unit
      every = try {
        if (round()) fastEveryMs else slowEveryMs
      } catch (e: CancellationException) {
        throw e
      } catch (_: Exception) {
        slowEveryMs
      }
    }
  }

  private suspend fun settle() {
    while (withTimeoutOrNull(debounceMs) { kicks.receive() } != null) Unit
  }
}
