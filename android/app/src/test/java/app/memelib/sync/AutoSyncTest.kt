package app.memelib.sync

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class AutoSyncTest {
  private class Rounds(var direct: Boolean = true, var fail: Boolean = false) {
    var count = 0
    suspend fun run(): Boolean {
      count++
      if (fail) error("電腦回的資料不對")
      return direct
    }
  }

  private fun TestScope.auto(r: Rounds) = AutoSync(backgroundScope, r::run, debounceMs = 2_000, fastEveryMs = 15_000, slowEveryMs = 300_000)

  @Test
  fun severalLocalChangesInARowAreOneRoundOnceTheLibraryIsQuiet() = runTest {
    val r = Rounds()
    val a = auto(r)
    runCurrent()
    a.localChanged()
    advanceTimeBy(1_000)
    a.localChanged()
    advanceTimeBy(1_000)
    a.localChanged()
    advanceTimeBy(1_900)
    assertEquals("還在連續改，不該同步", 0, r.count)
    advanceTimeBy(200)
    assertEquals("安靜 2 秒後同步一次", 1, r.count)
    advanceTimeBy(600_000)
    assertEquals("在背景時沒有改動就不再同步", 1, r.count)
  }

  @Test
  fun comingToTheFrontSyncsAtOnceThenOnATimerUntilItLeaves() = runTest {
    val r = Rounds()
    val a = auto(r)
    a.foreground(true)
    runCurrent()
    assertEquals("一打開就同步", 1, r.count)
    advanceTimeBy(15_001)
    assertEquals(2, r.count)
    advanceTimeBy(15_000)
    assertEquals("留在前景，每 15 秒拉一次電腦的新圖", 3, r.count)
    a.foreground(false)
    advanceTimeBy(600_000)
    assertEquals("離開前景就停", 3, r.count)
  }

  @Test
  fun withoutADirectAnswerTheTimerSlowsDownButALocalChangeStillGoesOut() = runTest {
    val r = Rounds(direct = false)
    val a = auto(r)
    a.foreground(true)
    runCurrent()
    advanceTimeBy(200_000)
    assertEquals("連不到電腦（只有雲端）就不每 15 秒打一次", 1, r.count)
    a.localChanged()
    advanceTimeBy(2_001)
    assertEquals("自己改的東西照樣送出去", 2, r.count)
    r.direct = true
    advanceTimeBy(300_001)
    assertEquals(3, r.count)
    advanceTimeBy(15_000)
    assertEquals("電腦回來後恢復 15 秒", 4, r.count)
  }

  @Test
  fun aRoundThatThrowsDoesNotStopTheLoop() = runTest {
    val r = Rounds(fail = true)
    val a = auto(r)
    a.localChanged()
    advanceTimeBy(2_001)
    assertEquals(1, r.count)
    r.fail = false
    a.localChanged()
    advanceTimeBy(2_001)
    assertEquals("出錯後下一次改動照樣同步", 2, r.count)
  }
}
