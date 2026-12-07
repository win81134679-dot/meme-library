package app.memelib.update

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.time.ZoneId
import java.util.Base64

/**
 * docs/update-vectors.json is shared with the desktop (meme-core tests/update.rs): the same manifest bytes and
 * signatures, made by tools/make_update_vectors.py with OpenSSL, must verify the same way on both.
 */
class UpdateTest {
  private val v: JsonObject = Json.parseToJsonElement(
    javaClass.classLoader!!.getResource("update-vectors.json")!!.readText(),
  ).jsonObject
  private fun str(k: String) = v[k]!!.jsonPrimitive.content
  private fun b64(k: String): ByteArray = Base64.getDecoder().decode(str(k))
  private val key = UpdateSource.publicKey(str("public_key"))
  private val manifest = b64("manifest")
  private val expect = v["expect"]!!.jsonObject

  private fun rejects(bytes: ByteArray, sig: ByteArray, k: java.security.PublicKey = key) {
    try {
      Updates.verify(bytes, sig, k)
      fail("should have been rejected")
    } catch (_: UpdateException.BadSignature) {
    }
  }

  @Test fun bothSignatureFormsVerifyAndParse() {
    for (sig in listOf("signature_low_s", "signature_high_s")) {
      val m = Updates.verify(manifest, str(sig).toByteArray(), key)
      assertEquals(expect["version"]!!.jsonPrimitive.content, m.version.toString())
      assertEquals(expect["min_version"]!!.jsonPrimitive.content, m.minVersion.toString())
      assertEquals(expect["android_name"]!!.jsonPrimitive.content, m.android!!.name)
      assertEquals(expect["android_sha256"]!!.jsonPrimitive.content, m.android.sha256)
      assertEquals(expect["windows_size"]!!.jsonPrimitive.long, m.windows!!.size)
      assertTrue("notes keep their line break", m.notes.contains('\n'))
    }
    Updates.verify(manifest, (str("signature_low_s") + "\r\n").toByteArray(), key)
  }

  @Test fun tamperedBytesAnotherKeyAndGarbageAreRejected() {
    rejects(b64("tampered_manifest"), str("signature_low_s").toByteArray())
    rejects(manifest.copyOf().also { it[it.size - 1] = ' '.code.toByte() }, str("signature_low_s").toByteArray())
    rejects(manifest, str("signature_other_key").toByteArray())
    rejects(manifest, str("signature_low_s").toByteArray(), UpdateSource.publicKey())
    rejects(manifest, "not base64 !!".toByteArray())
    rejects(manifest, ByteArray(0))
  }

  @Test fun versionsCompareByNumber() {
    fun ver(s: String) = Version.parse(s)!!
    assertTrue(ver("0.1.10") > ver("0.1.9"))
    assertTrue(ver("0.2.0") > ver("0.1.99"))
    assertTrue(ver("1.0.0") > ver("0.99.99"))
    assertEquals("1.2.3", ver("1.2.3").toString())
    for (bad in listOf("1.2", "1.2.3.4", "a.b.c", "1.2.-3", " 1.2.3", "1..3", "9999999999.0.0")) assertNull(bad, Version.parse(bad))
  }

  private fun m(version: String, min: String? = null, android: Boolean = true) = Manifest(
    Version.parse(version)!!, "2026-12-07", "說明", min?.let { Version.parse(it)!! },
    windows = null, android = if (android) Asset("a.apk", "u", 1, "0".repeat(64)) else null,
  )

  @Test fun onlyNewerVersionsWithAnApkAreOffered() {
    val cur = Version.parse("0.1.9")!!
    assertEquals(Verdict.UpToDate, Updates.judge(m("0.1.9"), cur))
    assertEquals(Verdict.UpToDate, Updates.judge(m("0.1.8"), cur))
    assertEquals("0.1.10", (Updates.judge(m("0.1.10"), cur) as Verdict.Available).offer.version.toString())
    assertEquals(Verdict.ManualOnly(Version.parse("0.3.0")!!), Updates.judge(m("0.3.0", min = "0.2.0"), cur))
    assertTrue(Updates.judge(m("0.3.0", min = "0.1.9"), cur) is Verdict.Available)
    assertEquals("no APK in the release means nothing to install", Verdict.UpToDate, Updates.judge(m("0.2.0", android = false), cur))
  }

  @Test fun automaticChecksHappenOncePerLocalDay() {
    val taipei = ZoneId.of("Asia/Taipei")
    // 2026-12-07 00:00 in Taipei.
    val midnight = 1_796_572_800_000L
    val hour = 3_600_000L
    assertTrue(Updates.due(null, midnight, taipei))
    assertTrue("same day", !Updates.due(midnight, midnight + 23 * hour, taipei))
    assertTrue("next day", Updates.due(midnight, midnight + 24 * hour, taipei))
    assertTrue("23:00 yesterday, now past midnight", Updates.due(midnight - hour, midnight, taipei))
    assertTrue("the same instant can be another day elsewhere", Updates.due(midnight - hour, midnight, ZoneId.of("UTC")).not())
  }
}
