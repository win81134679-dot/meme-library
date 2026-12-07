package app.memelib.sync

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory

/**
 * v0.1.0 shipped without this and every phone was refused before a single byte reached the computer.
 * The JVM never applies Android's policy, so pin the config here; CleartextToPcTest proves it on a device.
 */
class CleartextConfigTest {
  private fun xml(path: String) =
    DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }.newDocumentBuilder().parse(File(path))

  @Test
  fun theAppPointsAtANetworkSecurityConfigThatAllowsPlainHttp() {
    val app = xml("src/main/AndroidManifest.xml").getElementsByTagName("application").item(0)
    val ref = app.attributes.getNamedItemNS("http://schemas.android.com/apk/res/android", "networkSecurityConfig")?.nodeValue
    assertEquals("@xml/network_security_config", ref)

    val base = xml("src/main/res/xml/network_security_config.xml").getElementsByTagName("base-config").item(0)
    assertTrue("沒有 base-config", base != null)
    assertEquals("true", base.attributes.getNamedItem("cleartextTrafficPermitted")?.nodeValue)
  }
}
