package app.memelib.pair

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import app.memelib.cloud.Addressing
import app.memelib.cloud.CloudConfig
import app.memelib.cloud.Secret
import app.memelib.model.DeviceId
import app.memelib.model.Time
import app.memelib.sync.DeviceToken
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class PairingStoreTest {
  private val context = ApplicationProvider.getApplicationContext<Context>()
  private val prefs = context.getSharedPreferences("pairing-test-${System.nanoTime()}", Context.MODE_PRIVATE)
  private val key: SecretKey = newKey()
  private val box = AesGcmBox { key }

  private fun newKey(): SecretKey = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()

  private val token = "k3Jd8-Qw_x9Zp2LmN4vB7tYh"
  private val secret = "secret-for-tests-only"
  private val cloud = CloudConfig("https://acct.r2.cloudflarestorage.com", "memes", "auto", "AKEXAMPLE0123456789", Secret(secret), Addressing.PATH)

  private val deviceToken = DeviceToken.parse("5a".repeat(32))
  private val pcDevice = DeviceId.parse("01KC0PCPC000000000000000PC")
  private val paired = DirectLink.Paired(deviceToken, pcDevice)
  private val pending = DirectLink.Pending(PairToken.parse(token), Time(1_765_000_300_000))

  private fun payload(cloud: CloudConfig?, addrs: List<String> = listOf("192.168.25.4:45790", "10.8.0.2:45790"), name: String = "辦公室電腦") =
    PairingPayload(1, name, addrs, PairToken.parse(token), Time(1_765_000_300_000), cloud)

  private fun PairingStore.only(): PairedPc = state.value.single()

  @Before
  fun clean() {
    prefs.edit().clear().commit()
  }

  @Test
  fun aPairedComputerIsRememberedWithItsAddressesAndCloudSettings() {
    val store = PairingStore(prefs, box)
    assertEquals(emptyList<PairedPc>(), store.state.value)
    val pc = store.pair(payload(cloud), paired, nowMs = 1_765_000_000_000)

    val again = PairingStore(prefs, box).only()
    assertEquals(pc.key, again.key)
    assertEquals("辦公室電腦", again.name)
    assertEquals(listOf("192.168.25.4:45790", "10.8.0.2:45790"), again.addrs)
    assertEquals(paired, again.direct)
    assertEquals(cloud, again.cloud)
    assertTrue(again.cloudEnabled)
    assertTrue(again.cloudUsable)
    assertEquals(1_765_000_000_000, again.pairedAtMs)
    assertNull(again.lastSync)
  }

  @Test
  fun noSecretIsLeftInReadableFormInThePreferences() {
    val store = PairingStore(prefs, box)
    val pc = store.pair(payload(cloud), pending, 1)
    val raw = prefs.all.values.joinToString("\n")
    assertTrue(raw.contains("辦公室電腦"))
    assertFalse(raw.contains(secret))
    assertFalse(raw.contains(token))
    assertFalse(raw.contains("k3Jd8"))
    assertEquals(pending, PairingStore(prefs, box).only().direct)

    store.setDirect(pc.key, paired)
    val after = prefs.all.values.joinToString("\n")
    assertFalse(after.contains(deviceToken.expose()))
    val direct = Json.parseToJsonElement(prefs.getString("computers", null)!!).jsonArray.single().jsonObject.getValue("direct").jsonObject
    assertEquals("換到權杖後 pair_token 就不留了", JsonNull, direct["pair_token_sealed"] ?: JsonNull)
    assertEquals(paired, PairingStore(prefs, box).only().direct)
  }

  @Test
  fun aCodeForTheComputerAlreadyPairedKeepsItsNameAndCloud() {
    val store = PairingStore(prefs, box)
    val first = store.pair(payload(cloud), pending, 1)
    store.pairWithCode("10.8.0.2:45790", paired, 5)
    val s = PairingStore(prefs, box).only()
    assertEquals(first.key, s.key)
    assertEquals("辦公室電腦", s.name)
    assertEquals(cloud, s.cloud)
    assertEquals(paired, s.direct)
    assertEquals("回答的位址排第一", listOf("10.8.0.2:45790", "192.168.25.4:45790"), s.addrs)
  }

  @Test
  fun aCodePairingIsNamedWhatTheComputerCallsItselfOrItsAddress() {
    val named = PairingStore(prefs, box)
    named.pairWithCode("192.168.25.4:45790", paired, 5, name = "客廳電腦")
    assertEquals("客廳電腦", PairingStore(prefs, box).only().name)
    named.remove(named.only().key)
    val bare = PairingStore(prefs, box)
    bare.pairWithCode("192.168.25.4:45790", paired, 5)
    assertEquals("192.168.25.4:45790 的電腦", bare.only().name)
    bare.pairWithCode("192.168.25.4:45790", paired, 6, name = "客廳電腦")
    assertEquals("同一台再配對時換成電腦說的名稱", "客廳電腦", bare.only().name)
  }

  @Test
  fun aCodeFromAnotherComputerIsAddedNextToTheFirst() {
    val store = PairingStore(prefs, box)
    val office = store.pair(payload(cloud), paired, 1)
    val other = DirectLink.Paired(deviceToken, DeviceId.parse("another-pc"))
    val home = store.pairWithCode("192.168.31.7:45790", other, 5, name = "家裡電腦")

    val all = PairingStore(prefs, box).state.value
    assertEquals(listOf(office.key, home.key), all.map { it.key })
    assertNotEquals(office.key, home.key)
    assertEquals("第一台原封不動", cloud, all[0].cloud)
    assertEquals(paired, all[0].direct)
    assertEquals(listOf("192.168.31.7:45790"), all[1].addrs)
    assertNull(all[1].cloud)
    assertEquals(other, all[1].direct)
    assertEquals(5, all[1].pairedAtMs)
  }

  @Test
  fun aQrCodeFromAnotherComputerIsAddedAndTheSameComputerIsPairedAgainInPlace() {
    val store = PairingStore(prefs, box)
    val office = store.pair(payload(cloud), paired, 1)
    store.markSynced(office.key, 5, Route.DIRECT)
    val home = store.pair(payload(null, addrs = listOf("192.168.31.7:45790"), name = "家裡電腦"), DirectLink.None, 2)
    assertEquals(2, store.state.value.size)

    val again = store.pair(payload(null), DirectLink.None, 9)
    assertEquals("共用位址＝同一台，key 不變", office.key, again.key)
    assertEquals(listOf(office.key, home.key), store.state.value.map { it.key })
    assertNull("重配對換成新碼的雲端設定", again.cloud)
    assertNull("重配對從頭算同步時間", again.lastSync)

    store.pair(payload(cloud), DirectLink.None, 10)
    val sameBucket = store.pair(payload(cloud, addrs = emptyList()), DirectLink.None, 10)
    assertEquals("同一個雲端儲存桶也算同一台", office.key, sameBucket.key)
  }

  @Test
  fun removingOneComputerForgetsItsSecretsAndLeavesTheOthers() {
    val store = PairingStore(prefs, box)
    val office = store.pair(payload(cloud), pending, 1)
    val home = store.pairWithCode("192.168.31.7:45790", paired, 5, name = "家裡電腦")
    val sealedBefore = Json.parseToJsonElement(prefs.getString("computers", null)!!).jsonArray
    val officeSealed = sealedBefore[0].jsonObject.toString()

    assertTrue(store.remove(office.key))
    assertFalse("再移除一次是沒有這台", store.remove(office.key))

    val reloaded = PairingStore(prefs, box)
    assertEquals(listOf(home.key), reloaded.state.value.map { it.key })
    assertEquals(paired, reloaded.only().direct)
    val raw = prefs.getString("computers", null)!!
    assertFalse("辦公室電腦的資料一個字都不留", raw.contains("辦公室電腦") || raw.contains(officeSealed))
    assertFalse("雲端設定跟著走", raw.contains("AKEXAMPLE0123456789"))
  }

  @Test
  fun theLastRoundIsRememberedPerComputerAndAFailureKeepsTheLastSuccess() {
    val store = PairingStore(prefs, box)
    val a = store.pair(payload(cloud), paired, 1)
    val b = store.pairWithCode("192.168.31.7:45790", DirectLink.Paired(deviceToken, DeviceId.parse("another-pc")), 2)

    store.markSynced(a.key, 100, Route.CLOUD)
    store.markFailed(b.key, "連不到電腦，也沒有開雲端", unreachable = true)
    store.markFailed(a.key, "斷線了")

    val r = PairingStore(prefs, box)
    assertEquals(LastSync.Failed("斷線了", LastSync.Ok(100, Route.CLOUD)), r.find(a.key)!!.lastSync)
    assertEquals(100L, r.find(a.key)!!.lastSyncAtMs)
    assertEquals(LastSync.Failed("連不到電腦，也沒有開雲端", null, unreachable = true), r.find(b.key)!!.lastSync)
    assertNull(r.find(b.key)!!.lastSyncAtMs)

    r.markSynced(a.key, 200, Route.DIRECT)
    assertEquals("成功就清掉錯誤", LastSync.Ok(200, Route.DIRECT), r.find(a.key)!!.lastSync)
  }

  @Test
  fun theDirectStateSaysWhatTheSettingsPageShows() {
    val store = PairingStore(prefs, box)
    val withToken = store.pair(payload(null), paired, 1)
    assertEquals(DirectState.Paired, withToken.directState(nowMs = 0))

    store.setDirect(withToken.key, pending)
    val waiting = store.find(withToken.key)!!
    assertEquals(DirectState.AwaitingQr(pending.expiresAt), waiting.directState(pending.expiresAt.ms - 1))
    assertEquals("QR 過期後要用 6 碼", DirectState.NeedsCode, waiting.directState(pending.expiresAt.ms))

    store.setDirect(withToken.key, DirectLink.None)
    assertEquals(DirectState.NeedsCode, store.find(withToken.key)!!.directState(0))

    val cloudOnly = store.pair(payload(cloud, addrs = emptyList(), name = "雲端電腦"), DirectLink.None, 2)
    assertEquals(DirectState.CloudOnly, cloudOnly.directState(0))
  }

  @Test
  fun theSameSecretSealsToDifferentTextEachTimeAndTamperedTextIsRefused() {
    val a = box.seal("hello")
    val b = box.seal("hello")
    assertNotEquals(a, b)
    assertEquals("hello", box.open(a))
    val tampered = a.dropLast(4) + (if (a.takeLast(4) == "AAAA") "BBBB" else "AAAA")
    assertThrows(Exception::class.java) { box.open(tampered) }
    assertThrows(Exception::class.java) { AesGcmBox { newKey() }.open(a) }
  }

  @Test
  fun anEntrySealedWithAnotherKeyMeansNotPairedAndOnlyThatOneIsDropped() {
    PairingStore(prefs, box).pair(payload(cloud), paired, 1)
    val otherPrefs = context.getSharedPreferences("pairing-other-${System.nanoTime()}", Context.MODE_PRIVATE)
    val otherKey = newKey()
    val otherBox = AesGcmBox { otherKey }
    PairingStore(otherPrefs, otherBox).pairWithCode("192.168.31.7:45790", paired, 2, name = "家裡電腦")
    val mine = Json.parseToJsonElement(prefs.getString("computers", null)!!).jsonArray
    val theirs = Json.parseToJsonElement(otherPrefs.getString("computers", null)!!).jsonArray
    prefs.edit().putString("computers", JsonArray(theirs + mine).toString()).commit()

    val opened = PairingStore(prefs, box)
    assertEquals(listOf("辦公室電腦"), opened.state.value.map { it.name })
    assertFalse("打不開的那台不留著", prefs.getString("computers", null)!!.contains("家裡電腦"))
  }

  @Test
  fun theCloudCanBeSwitchedOffWithoutLosingItsSettingsAndSyncTimeIsKept() {
    val store = PairingStore(prefs, box)
    val pc = store.pair(payload(cloud), paired, 1)
    store.setCloudEnabled(pc.key, false)
    store.markSynced(pc.key, 1_765_000_100_000, Route.DIRECT)
    val s = PairingStore(prefs, box).only()
    assertFalse(s.cloudEnabled)
    assertFalse(s.cloudUsable)
    assertNotNull(s.cloud)
    assertEquals(1_765_000_100_000, s.lastSyncAtMs)
    store.setCloudEnabled(pc.key, true)
    assertTrue(store.only().cloudUsable)
  }

  @Test
  fun pairingWithoutCloudSettingsLeavesTheCloudOff() {
    val store = PairingStore(prefs, box)
    store.pair(payload(null), DirectLink.None, 1)
    assertNull(store.only().cloud)
    assertFalse(store.only().cloudUsable)
  }

  @Test
  fun toStringDoesNotLeakTheSecrets() {
    val shown = PairingStore(prefs, box).pair(payload(cloud), paired, 1).toString() + pending.toString()
    assertFalse(shown.contains(secret) || shown.contains(token) || shown.contains(deviceToken.expose()))
  }
}
