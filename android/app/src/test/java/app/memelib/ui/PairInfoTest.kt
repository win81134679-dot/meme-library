package app.memelib.ui

import app.memelib.cloud.Addressing
import app.memelib.cloud.CloudConfig
import app.memelib.cloud.Secret
import app.memelib.model.DeviceId
import app.memelib.model.Time
import app.memelib.pair.DirectLink
import app.memelib.pair.LastSync
import app.memelib.pair.PairToken
import app.memelib.pair.PairedPc
import app.memelib.pair.PcKey
import app.memelib.pair.Route
import app.memelib.sync.DeviceToken
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.ZoneId

/** What the settings page says about each paired computer, as the user reads it. */
class PairInfoTest {
  private val taipei = ZoneId.of("Asia/Taipei")
  // 2025-12-07 17:33:20 in Taipei.
  private val now = 1_765_100_000_000L
  private val cloud = CloudConfig("https://acct.r2.cloudflarestorage.com", "memes", "auto", "AKEXAMPLE0123456789", Secret("x"), Addressing.PATH)
  private val token = DirectLink.Paired(DeviceToken.parse("5a".repeat(32)), DeviceId.parse("pc-1"))

  private fun pc(direct: DirectLink, addrs: List<String> = listOf("192.168.25.4:45790"), cloud: CloudConfig? = null, lastSync: LastSync? = null) =
    PairedPc(PcKey("k"), "辦公室電腦", addrs, direct, cloud, cloud != null, 0, lastSync)

  @Test
  fun eachDirectStateHasItsOwnSentence() {
    assertEquals("已直連配對", pc(token).toPairInfo(now, taipei).direct)

    val pending = DirectLink.Pending(PairToken.parse("k3Jd8-Qw_x9Zp2LmN4vB7tYh"), Time(now + 10 * 60_000))
    assertEquals("等待兌換 QR：17:43 前連上電腦就會直連", pc(pending).toPairInfo(now, taipei).direct)
    assertEquals("過期的 QR 等於沒有直連", "需要 6 碼補直連", pc(pending).toPairInfo(now + 11 * 60_000, taipei).direct)

    val noToken = pc(DirectLink.None).toPairInfo(now, taipei)
    assertEquals("需要 6 碼補直連", noToken.direct)
    assertTrue("有「輸入 6 碼」按鈕", noToken.needsCode)
    assertEquals("需要 6 碼補直連（目前走雲端）", pc(DirectLink.None, cloud = cloud).toPairInfo(now, taipei).direct)

    val cloudOnly = pc(DirectLink.None, addrs = emptyList(), cloud = cloud).toPairInfo(now, taipei)
    assertEquals("只走雲端", cloudOnly.direct)
    assertFalse("沒有位址就沒有 6 碼可補", cloudOnly.needsCode)
    assertNull(cloudOnly.addr)
  }

  @Test
  fun theLastRoundSaysWhenAndWhichWayOrWhyNot() {
    assertEquals("還沒同步過", pc(token).toPairInfo(now, taipei).syncLabel)

    val ok = pc(token, lastSync = LastSync.Ok(now - 2 * 60_000, Route.DIRECT)).toPairInfo(now, taipei)
    assertEquals("2 分鐘前同步（直連）", ok.syncLabel)
    assertNull(ok.error)
    assertEquals("192.168.25.4", ok.addr)

    val viaCloud = pc(token, lastSync = LastSync.Ok(now - 3 * 3_600_000, Route.CLOUD)).toPairInfo(now, taipei)
    assertEquals("3 小時前同步（雲端）", viaCloud.syncLabel)

    val failed = pc(token, lastSync = LastSync.Failed("斷線了", LastSync.Ok(now - 5 * 60_000, Route.DIRECT))).toPairInfo(now, taipei)
    assertEquals("上次成功：5 分鐘前同步（直連）", failed.syncLabel)
    assertEquals("斷線了", failed.error)

    val neverOk = pc(token, lastSync = LastSync.Failed("連不到電腦，也沒有開雲端", null)).toPairInfo(now, taipei)
    assertEquals("還沒同步成功過", neverOk.syncLabel)
  }
}
