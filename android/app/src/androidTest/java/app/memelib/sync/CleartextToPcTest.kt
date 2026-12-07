package app.memelib.sync

import android.security.NetworkSecurityPolicy
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The computer serves plain http on the LAN or VPN. JVM tests never apply Android's network security
 * policy, so only a device can prove the phone is allowed to reach it.
 */
@RunWith(AndroidJUnit4::class)
class CleartextToPcTest {
  @Test
  fun plainHttpToLanAndVpnAddressesIsAllowed() {
    val policy = NetworkSecurityPolicy.getInstance()
    for (host in listOf("192.168.25.4", "192.168.31.20", "10.0.0.5", "10.0.2.2")) {
      assertTrue("明文 HTTP 到 $host 被擋", policy.isCleartextTrafficPermitted(host))
    }
  }

  /** Run with `-Pandroid.testInstrumentationRunnerArguments.pcAddr=10.0.2.2:<port>` and `meme serve --bind 127.0.0.1 --port <port>` on the host. */
  @Test
  fun reachesARealComputer() {
    val addr = InstrumentationRegistry.getArguments().getString("pcAddr")
    assumeTrue("沒給 pcAddr，略過", !addr.isNullOrBlank())
    runBlocking { DirectClient(addr!!).publicStatus() }
  }
}
