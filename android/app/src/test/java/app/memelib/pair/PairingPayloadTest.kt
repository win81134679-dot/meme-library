package app.memelib.pair

import app.memelib.cloud.Addressing
import app.memelib.cloud.CloudConfig
import app.memelib.cloud.Secret
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.File

/** The vectors in `docs/vectors/pairing-*.json` are shared with the desktop; both sides must agree on every one. */
class PairingPayloadTest {
  private class Vector(val name: String, val nowMs: Long, val encoded: String, val expect: String, val payload: JsonObject?)

  private fun vectors(): List<Vector> {
    val dir = File(javaClass.classLoader!!.getResource("vectors")!!.toURI())
    return dir.listFiles { f -> f.name.startsWith("pairing-") && f.name.endsWith(".json") }!!.sortedBy { it.name }.map { f ->
      val o = Json.parseToJsonElement(f.readText(Charsets.UTF_8)).jsonObject
      Vector(f.name, o.getValue("now_ms").jsonPrimitive.long, o.getValue("encoded").jsonPrimitive.content, o.getValue("expect").jsonPrimitive.content, o["payload"] as? JsonObject)
    }
  }

  @Test
  fun everySharedVectorDecodesToTheExpectedResult() {
    val all = vectors()
    assertEquals("向量檔數量變了，Rust 端也要對", 10, all.size)
    for (v in all) {
      if (v.expect == "ok") continue
      try {
        PairingPayload.decode(v.encoded, v.nowMs)
        fail("${v.name} 應該被拒收：${v.expect}")
      } catch (e: PairingError) {
        assertEquals(v.name, v.expect, e.failure.code)
      }
    }
  }

  @Test
  fun everyOkVectorDecodesToItsPayloadAndEncodesBackToTheSameBytes() {
    val ok = vectors().filter { it.expect == "ok" }
    assertEquals(3, ok.size)
    for (v in ok) {
      val want = v.payload!!
      val got = PairingPayload.decode(v.encoded, v.nowMs)
      assertEquals(v.name, want.getValue("v").jsonPrimitive.long.toInt(), got.v)
      assertEquals(v.name, want.getValue("pc_name").jsonPrimitive.content, got.pcName)
      assertEquals(v.name, want.getValue("addrs").jsonArray.map { it.jsonPrimitive.content }, got.addrs)
      assertEquals(v.name, want.getValue("pair_token").jsonPrimitive.content, got.pairToken.expose())
      assertEquals(v.name, want.getValue("expires_at").jsonPrimitive.long, got.expiresAt.ms)
      val cloud = want.getValue("cloud")
      if (cloud is JsonNull) {
        assertNull(v.name, got.cloud)
      } else {
        val c = cloud.jsonObject
        val g = got.cloud!!
        assertEquals(c.getValue("endpoint").jsonPrimitive.content, g.endpoint)
        assertEquals(c.getValue("bucket").jsonPrimitive.content, g.bucket)
        assertEquals(c.getValue("region").jsonPrimitive.content, g.region)
        assertEquals(c.getValue("access_key").jsonPrimitive.content, g.accessKey)
        assertEquals(c.getValue("secret").jsonPrimitive.content, g.secret.expose())
        assertEquals(Addressing.PATH, g.addressing)
      }
      assertEquals("${v.name} 編回去要逐位元組相同", v.encoded, got.encode())
    }
  }

  private fun payload(cloud: CloudConfig?, addrs: List<String> = listOf("192.168.25.4:45790")) =
    PairingPayload(1, "我的電腦", addrs, PairToken.parse("k3Jd8-Qw_x9Zp2LmN4vB7tYh"), app.memelib.model.Time(1_765_000_300_000), cloud)

  private val cloud = CloudConfig("https://acct.r2.cloudflarestorage.com", "memes", "auto", "AKEXAMPLE0123456789", Secret("secret-for-tests-only"))

  @Test
  fun anEncodedCodeIsShortEnoughForAQrCodeAndUsesOnlyUrlSafeCharacters() {
    val text = payload(cloud).encode()
    assertTrue(text.startsWith("memelib:1:"))
    assertTrue("${text.length}", text.length < 700)
    assertFalse(text.any { it == '+' || it == '/' || it == '=' })
  }

  @Test
  fun aCodeWithWhitespaceAroundItIsStillAccepted() {
    val text = "  " + payload(null).encode() + "\n"
    assertEquals("我的電腦", PairingPayload.decode(text, 1_765_000_000_000).pcName)
  }

  @Test
  fun anExpiredCodeIsRefusedAtTheExactExpiryInstant() {
    val text = payload(null).encode()
    PairingPayload.decode(text, 1_765_000_299_999)
    try {
      PairingPayload.decode(text, 1_765_000_300_000)
      fail()
    } catch (e: PairingError) {
      assertEquals(PairingFailure.EXPIRED, e.failure)
    }
  }

  @Test
  fun cloudSettingsThatCannotBeUsedAreRefused() {
    val bad = listOf(
      cloud.copy(endpoint = "acct.r2.cloudflarestorage.com"),
      cloud.copy(endpoint = "https://host/with/path"),
      cloud.copy(bucket = "has/slash"),
      cloud.copy(secret = Secret("")),
      cloud.copy(accessKey = "has space"),
    )
    for (c in bad) {
      try {
        PairingPayload.decode(payload(c).encode(), 1_765_000_000_000)
        fail("應該被拒收：$c")
      } catch (e: PairingError) {
        assertEquals(PairingFailure.BAD_CLOUD_CONFIG, e.failure)
      }
    }
  }

  @Test
  fun aMalformedAddressOrTokenIsABadPayload() {
    fun failure(text: String) = try {
      PairingPayload.decode(text, 1_765_000_000_000)
      null
    } catch (e: PairingError) {
      e.failure
    }
    assertEquals(PairingFailure.BAD_PAYLOAD, failure(payload(null, listOf("not-an-address")).encode()))
    assertEquals(PairingFailure.BAD_PAYLOAD, failure(payload(null, listOf("192.168.25.4:99999")).encode()))
    val shortToken = payload(null).encode().let { PairingPayload.PREFIX + "1:" + java.util.Base64.getUrlEncoder().withoutPadding().encodeToString(
      """{"v":1,"pc_name":"x","addrs":["1.2.3.4:5"],"pair_token":"short","expires_at":1765000300000,"cloud":null}""".toByteArray(),
    ) }
    assertEquals(PairingFailure.BAD_PAYLOAD, failure(shortToken))
  }

  @Test
  fun socketAddressesOfBothFamiliesAreRecognized() {
    assertTrue(PairingPayload.isSocketAddr("10.8.0.2:45790"))
    assertTrue(PairingPayload.isSocketAddr("[fd00::2]:45790"))
    assertFalse(PairingPayload.isSocketAddr("10.8.0.2"))
    assertFalse(PairingPayload.isSocketAddr("10.8.0.256:1"))
    assertFalse(PairingPayload.isSocketAddr("01.8.0.2:1"))
    assertFalse(PairingPayload.isSocketAddr("fd00::2:45790"))
  }

  @Test
  fun secretsDoNotAppearInToString() {
    val p = payload(cloud)
    val shown = listOf(p.pairToken.toString(), cloud.toString(), cloud.secret.toString()).joinToString(" ")
    assertFalse(shown.contains("secret-for-tests-only"))
    assertFalse(shown.contains("k3Jd8"))
    assertTrue(shown.contains("Secret(***)"))
    assertTrue(shown.contains("PairToken(***)"))
  }
}
