package app.memelib.sync

import android.content.Context
import androidx.room.Room
import androidx.test.core.app.ApplicationProvider
import app.memelib.cloud.CloudConfig
import app.memelib.cloud.CloudError
import app.memelib.cloud.FakeS3
import app.memelib.cloud.MailKey
import app.memelib.cloud.S3Remote
import app.memelib.data.Blobs
import app.memelib.data.MemeDatabase
import app.memelib.data.MemeStore
import app.memelib.model.Change
import app.memelib.model.DeviceId
import app.memelib.model.MediaKind
import app.memelib.model.Op
import app.memelib.model.Sha256
import app.memelib.model.Time
import app.memelib.model.WireJson
import app.memelib.model.change
import app.memelib.model.dev
import app.memelib.model.facts
import app.memelib.model.mid
import app.memelib.pair.AesGcmBox
import app.memelib.pair.DirectLink
import app.memelib.pair.LastSync
import app.memelib.pair.PcKey
import app.memelib.pair.Route
import app.memelib.pair.PairToken
import app.memelib.pair.PairedPc
import app.memelib.pair.PairingPayload
import app.memelib.pair.PairingStore
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.builtins.ListSerializer
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import javax.crypto.KeyGenerator

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class PhoneSyncTest {
  private val context = ApplicationProvider.getApplicationContext<Context>()
  private val root = File(context.cacheDir, "sync-${System.nanoTime()}")
  private val blobs = Blobs(root)
  private val s3 = FakeS3()
  private val qrToken = PairToken.parse("k3Jd8-Qw_x9Zp2LmN4vB7tYh")
  private lateinit var db: MemeDatabase
  private lateinit var store: MemeStore
  private lateinit var pairing: PairingStore
  private lateinit var pc: FakePc

  private class StubLink(var reachable: String?) : PcLink {
    var asked = 0
    override suspend fun reach(addrs: List<String>, device: DeviceId?): String? {
      asked++
      return reachable
    }
  }

  @Before
  fun setUp() {
    db = Room.inMemoryDatabaseBuilder(context, MemeDatabase::class.java).allowMainThreadQueries().build()
    store = runBlocking { MemeStore.open(db) }
    val prefs = context.getSharedPreferences("sync-test-${System.nanoTime()}", Context.MODE_PRIVATE)
    val key = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
    pairing = PairingStore(prefs, AesGcmBox { key })
    pc = FakePc(phone = store.deviceId)
  }

  @After
  fun tearDown() {
    s3.close()
    pc.close()
    db.close()
    root.deleteRecursively()
  }

  private fun pair(cloud: CloudConfig? = s3.config(), direct: DirectLink = DirectLink.None): PcKey =
    pairing.pair(PairingPayload(1, "辦公室電腦", listOf(pc.addr), qrToken, Time(Long.MAX_VALUE / 2), cloud), direct, 1).key

  private fun only(): PairedPc = pairing.state.value.single()

  private suspend fun PhoneSync.syncNow(): SyncOutcome = syncOne(only().key)

  private fun pairDirect(cloud: CloudConfig? = s3.config()) = pair(cloud, DirectLink.Paired(pc.token, pc.device))

  private fun sync(link: PcLink, now: Long = 1_765_000_000_000) =
    PhoneSync({ store }, blobs, pairing, "測試手機", link, remoteFor = { S3Remote(it) }, now = { now })

  private fun desktopPushed(): Sha256 {
    val bytes = "desktop picture".toByteArray()
    val sha = Sha256.of(bytes)
    s3.put(MailKey.Blob(sha).objectKey().value, bytes)
    s3.put(
      MailKey.Segment(dev("pc"), 1, 1).objectKey().value,
      WireJson.encodeToString(ListSerializer(Change.serializer()), listOf(change("pc", 1, 1, facts(mid(1), sha = sha.hex)))).toByteArray(),
    )
    return sha
  }

  /** A picture the fake computer holds in its journal, with its original and thumbnail. */
  private fun onTheComputer(n: Int): Sha256 {
    val bytes = "pc picture $n".toByteArray()
    val sha = Sha256.of(bytes)
    pc.blobs[sha] = bytes
    pc.thumbs[sha] = "thumb $n".toByteArray()
    pc.add(change(pc.device.value, n.toLong(), n.toLong(), facts(mid(n), sha = sha.hex)))
    return sha
  }

  @Test
  fun planRouteGoesDirectOnlyWithATokenAndAnAnsweringComputer() {
    val paired = DirectLink.Paired(pc.token, pc.device)
    fun pcWith(direct: DirectLink, cloud: Boolean, enabled: Boolean = true) =
      PairedPc(PcKey("k"), "pc", listOf("1.2.3.4:5"), direct, if (cloud) s3.config() else null, enabled, 0, null)

    assertEquals(SyncRoute.Direct("1.2.3.4:5", paired), planRoute(pcWith(paired, cloud = true), "1.2.3.4:5"))
    assertEquals("連不到電腦才走雲端", SyncRoute.Cloud, planRoute(pcWith(paired, cloud = true), null))
    assertEquals(SyncRoute.Direct("1.2.3.4:5", paired), planRoute(pcWith(paired, cloud = false), "1.2.3.4:5"))
    assertEquals("連得到但沒有權杖，有雲端就走雲端", SyncRoute.Cloud, planRoute(pcWith(DirectLink.None, cloud = true), "1.2.3.4:5"))
    assertEquals("連得到但沒有權杖也沒有雲端：要輸入 6 碼", SyncRoute.NeedsCode, planRoute(pcWith(DirectLink.None, cloud = false), "1.2.3.4:5"))
    assertEquals(SyncRoute.Unreachable, planRoute(pcWith(paired, cloud = false), null))
    assertEquals("雲端關掉就不走雲端", SyncRoute.Unreachable, planRoute(pcWith(paired, cloud = true, enabled = false), null))
  }

  @Test
  fun aReachableComputerIsSyncedDirectlyAndTheCloudIsLeftAlone() = runBlocking {
    pairDirect()
    onTheComputer(1)
    store.record(Op.SetNote(mid(1), "手機的備註"))

    val out = sync(StubLink(pc.addr), now = 1_765_000_222_000).syncNow() as SyncOutcome.Direct
    assertEquals(pc.addr, out.addr)
    assertEquals(1, out.report.pulledNew)
    assertEquals(1, out.report.pushed)
    assertEquals(store.changes().toSet(), pc.journal.toSet())
    assertTrue("直連時不碰雲端", s3.log.isEmpty())
    assertEquals(LastSync.Ok(1_765_000_222_000, Route.DIRECT), only().lastSync)
  }

  @Test
  fun aQrCodeScannedAwayFromTheComputerIsRedeemedTheFirstTimeItAnswers() = runBlocking {
    pair(cloud = null, direct = DirectLink.Pending(qrToken, Time(Long.MAX_VALUE / 2)))
    val redeemer = MockWebServer()
    redeemer.enqueue(MockResponse.Builder().code(200).body("""{"token":"${pc.token.expose()}","device":"${pc.device}"}""").build())
    redeemer.start()
    try {
      val addr = "${redeemer.hostName}:${redeemer.port}"
      sync(StubLink(addr)).syncNow()
      val req = redeemer.takeRequest()
      assertEquals("/pair", req.url.encodedPath)
      assertTrue(req.body!!.utf8().contains("\"pair_token\":\"${qrToken.expose()}\""))
      assertEquals(DirectLink.Paired(pc.token, pc.device), only().direct)
    } finally {
      redeemer.close()
    }
  }

  @Test
  fun anExpiredPendingQrCodeIsDroppedWithoutAskingTheComputer() = runBlocking {
    pair(cloud = null, direct = DirectLink.Pending(qrToken, Time(1_000)))
    val out = sync(StubLink(pc.addr)).syncNow()
    assertEquals(SyncOutcome.NeedsCode, out)
    assertEquals(DirectLink.None, only().direct)
    assertEquals(LastSync.Failed(NEEDS_CODE_MESSAGE, null), only().lastSync)
    assertTrue(pc.log.isEmpty())
  }

  @Test
  fun aTokenTheComputerForgotIsDroppedAndTheCloudFinishesTheRound() = runBlocking {
    pairDirect()
    desktopPushed()
    pc.revoked = true
    val out = sync(StubLink(pc.addr)).syncNow()
    assertTrue("$out", out is SyncOutcome.Cloud)
    assertEquals(DirectLink.None, only().direct)
    assertEquals(1, store.memes.value.size)
  }

  @Test
  fun aForgottenTokenWithoutACloudIsReportedAsNeedingANewPairing() = runBlocking {
    pairDirect(cloud = null)
    pc.revoked = true
    val phone = sync(StubLink(pc.addr))
    val out = phone.syncNow() as SyncOutcome.Failed
    assertTrue(out.message, out.message.contains("重新配對"))
    assertEquals(LastSync.Failed(out.message, null), only().lastSync)
    assertFalse(phone.running.value)
  }

  @Test
  fun syncNowWhenTheComputerIsOutOfReachPullsFromTheCloudAndRemembersWhereItGot() = runBlocking {
    pairDirect()
    desktopPushed()
    val cloud = sync(StubLink(null), now = 1_765_000_123_000)

    val first = cloud.syncNow() as SyncOutcome.Cloud
    assertEquals(1, first.pulled.applied)
    assertEquals(1, store.memes.value.size)
    assertEquals(LastSync.Ok(1_765_000_123_000, Route.CLOUD), only().lastSync)
    assertFalse(cloud.running.value)

    s3.log.clear()
    val second = cloud.syncNow() as SyncOutcome.Cloud
    assertEquals(0, second.pulled.applied)
    assertTrue("游標存起來了，第二輪不再拿分段", s3.log.none { it.startsWith("GET changes/") })
  }

  @Test
  fun syncNowAlsoSendsThePhonesOwnPicturesToTheInbox() = runBlocking {
    pair()
    val bytes = "phone picture".toByteArray()
    val sha = Sha256.of(bytes)
    blobs.original(sha, MediaKind.PNG).also { it.parentFile!!.mkdirs() }.writeBytes(bytes)
    store.record(facts(mid(9), sha = sha.hex))

    val out = sync(StubLink(null)).syncNow() as SyncOutcome.Cloud
    assertEquals(1, out.posted.changes)
    assertEquals(1, out.posted.blobsUploaded)
    assertTrue(s3.objects.keys.any { it == "inbox/${store.deviceId}/blobs/$sha" })
  }

  @Test
  fun withoutAPairingThereIsNothingToSyncAndNoNetworkIsTouched() = runBlocking {
    val link = StubLink(null)
    assertEquals(emptyMap<PcKey, SyncOutcome>(), sync(link).syncAll())
    assertEquals(SyncOutcome.NotPaired, sync(link).syncOne(PcKey("gone")))
    assertEquals(0, link.asked)
  }

  @Test
  fun anUnreachableComputerWithNoCloudIsReportedNotHidden() = runBlocking {
    pairDirect(cloud = null)
    val cloud = sync(StubLink(null))
    assertEquals(SyncOutcome.Unreachable, cloud.syncNow())
    assertEquals(LastSync.Failed(UNREACHABLE_MESSAGE, null, unreachable = true), only().lastSync)
    assertNull(only().lastSyncAtMs)
  }

  @Test
  fun aBadKeyBecomesAMessageTheUserCanActOn() = runBlocking {
    pair(cloud = s3.config(secretOverride = "wrong-secret"))
    val cloud = sync(StubLink(null))
    val out = cloud.syncNow() as SyncOutcome.Failed
    assertTrue(out.message, out.message.contains("金鑰"))
    assertEquals(LastSync.Failed(out.message, null), only().lastSync)
    assertNull("失敗不算同步過", only().lastSyncAtMs)
  }

  @Test
  fun ensureOriginalsAsksTheComputerFirstAndTheCloudForTheRest() = runBlocking {
    pairDirect()
    val fromPc = onTheComputer(2)
    sync(StubLink(pc.addr)).syncNow()
    val cloudOnly = desktopPushed()
    sync(StubLink(null)).syncNow()
    val memes = store.memes.value
    assertEquals(2, memes.size)

    assertEquals(emptyList<Any>(), sync(StubLink(pc.addr)).ensureOriginals(memes))
    assertEquals("pc picture 2", blobs.original(fromPc, MediaKind.PNG).readText())
    assertEquals("desktop picture", blobs.original(cloudOnly, MediaKind.PNG).readText())
    assertTrue(pc.log.contains("GET /blob/$fromPc"))
  }

  @Test
  fun ensureOriginalsReturnsWhatNeitherTheComputerNorTheCloudHas() = runBlocking {
    pair()
    val sha = desktopPushed()
    val cloud = sync(StubLink(null))
    cloud.syncNow()
    val meme = store.find(mid(1))!!
    assertEquals(MediaKind.PNG, meme.facts.kind)
    assertEquals(emptyList<Any>(), cloud.ensureOriginals(listOf(meme)))
    assertEquals("desktop picture", blobs.original(sha, MediaKind.PNG).readText())

    s3.objects.remove(MailKey.Blob(sha).objectKey().value)
    blobs.original(sha, MediaKind.PNG).delete()
    assertEquals(listOf(meme.id), cloud.ensureOriginals(listOf(meme)).map { it.id })
  }

  @Test
  fun shareLinkNeedsTheCloudToBeOnAndTheOriginalToBeUploaded() = runBlocking {
    pair()
    val sha = desktopPushed()
    val cloud = sync(StubLink(null))
    cloud.syncNow()
    val meme = store.find(mid(1))!!
    assertTrue(cloud.shareLink(meme).contains("/memes/blobs/$sha?X-Amz-Algorithm="))

    s3.objects.remove(MailKey.Blob(sha).objectKey().value)
    var missing: Throwable? = null
    try { cloud.shareLink(meme) } catch (e: CloudError.NotInCloud) { missing = e }
    assertNotNull(missing)

    pairing.setCloudEnabled(only().key, false)
    var off: Throwable? = null
    try { cloud.shareLink(meme) } catch (e: CloudError.Config) { off = e }
    assertNotNull(off)
  }

  @Test
  fun theHttpLinkReportsTheFirstAddressThatAnswersAsThePairedLibrary() = runBlocking {
    val other = MockWebServer()
    other.enqueue(MockResponse.Builder().code(200).body("""{"app":"something-else","protocol":1,"version":"9","device":"x","paired":false}""").build())
    other.start()
    try {
      val otherAddr = "${other.hostName}:${other.port}"
      assertEquals(pc.addr, HttpPcLink().reach(listOf("127.0.0.1:1", otherAddr, pc.addr), pc.device))
      assertNull("別台電腦的梗圖庫不算", HttpPcLink().reach(listOf(pc.addr), dev("someone-else")))
      assertEquals("還不知道是哪一台時，任何梗圖庫都算", pc.addr, HttpPcLink().reach(listOf(pc.addr), null))
    } finally {
      other.close()
    }
    assertNull("沒有人回答", HttpPcLink().reach(listOf("127.0.0.1:1", "not an address"), null))
  }

  @Test
  fun twoComputersAreSyncedEachTheirOwnWayAndEachKeepsItsOwnResult() = runBlocking {
    val office = pairing.pair(
      PairingPayload(1, "辦公室電腦", listOf(pc.addr), qrToken, Time(Long.MAX_VALUE / 2), null), DirectLink.Paired(pc.token, pc.device), 1,
    ).key
    val home = pairing.pair(PairingPayload(1, "家裡電腦", emptyList(), qrToken, Time(Long.MAX_VALUE / 2), s3.config()), DirectLink.None, 2).key
    onTheComputer(2)
    desktopPushed()

    val link = object : PcLink {
      override suspend fun reach(addrs: List<String>, device: DeviceId?) = addrs.firstOrNull { it == pc.addr }
    }
    val out = sync(link, now = 50).syncAll()
    assertEquals(listOf(office, home), out.keys.toList())
    assertTrue("${out[office]}", out[office] is SyncOutcome.Direct)
    assertTrue("${out[home]}", out[home] is SyncOutcome.Cloud)
    assertEquals(LastSync.Ok(50, Route.DIRECT), pairing.find(office)!!.lastSync)
    assertEquals(LastSync.Ok(50, Route.CLOUD), pairing.find(home)!!.lastSync)
    assertEquals("兩台的圖都在手機上", 2, store.memes.value.size)
    assertNotNull("雲端游標記在那一台名下", store.meta("cloud_cursor/${home.value}"))
    assertNull(store.meta("cloud_cursor/${office.value}"))
  }

  @Test
  fun forgettingAComputerDropsItsPairingAndCloudCursorButKeepsTheLibrary() = runBlocking {
    val office = pair()
    val home = pairing.pairWithCode("192.168.31.7:45790", DirectLink.Paired(pc.token, dev("home-pc")), 2, name = "家裡電腦").key
    desktopPushed()
    val phone = sync(StubLink(null))
    phone.syncOne(office)
    store.putMeta("cloud_cursor/${home.value}", "{}")
    val changesBefore = store.changes()
    assertNotNull(store.meta("cloud_cursor/${office.value}"))

    assertTrue(phone.forget(office))
    assertEquals(listOf(home), pairing.state.value.map { it.key })
    assertNull("那台的雲端游標清掉", store.meta("cloud_cursor/${office.value}"))
    assertNotNull("別台的不動", store.meta("cloud_cursor/${home.value}"))
    assertEquals("手機的 Change 與圖都留著", changesBefore, store.changes())
    assertEquals(1, store.memes.value.size)
    assertEquals(SyncOutcome.NotPaired, phone.syncOne(office))
    assertFalse("再解除一次是沒有這台", phone.forget(office))
  }
}
