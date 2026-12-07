package app.memelib.sync

import android.content.Context
import androidx.room.Room
import androidx.test.core.app.ApplicationProvider
import app.memelib.data.Blobs
import app.memelib.data.MemeDatabase
import app.memelib.data.MemeStore
import app.memelib.model.MediaKind
import app.memelib.model.Op
import app.memelib.model.Sha256
import app.memelib.model.change
import app.memelib.model.facts
import app.memelib.model.mid
import app.memelib.model.tag
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class DirectSyncTest {
  private val context = ApplicationProvider.getApplicationContext<Context>()
  private val root = File(context.cacheDir, "direct-${System.nanoTime()}")
  private val blobs = Blobs(root)
  private lateinit var db: MemeDatabase
  private lateinit var store: MemeStore
  private lateinit var pc: FakePc

  @Before
  fun setUp() {
    db = Room.inMemoryDatabaseBuilder(context, MemeDatabase::class.java).allowMainThreadQueries().build()
    store = runBlocking { MemeStore.open(db) }
    pc = FakePc(phone = store.deviceId)
  }

  @After
  fun tearDown() {
    pc.close()
    db.close()
    root.deleteRecursively()
  }

  private fun peer(token: DeviceToken = pc.token) = DirectClient(pc.addr).peer(token)
  private suspend fun run() = DirectSync(store, blobs).run(peer())

  private fun pcPicture(n: Int, bytes: ByteArray = "pc picture $n".toByteArray()): Sha256 {
    val sha = Sha256.of(bytes)
    pc.blobs[sha] = bytes
    pc.thumbs[sha] = "thumb $n".toByteArray()
    pc.add(change(pc.device.value, pc.journal.count { it.device == pc.device } + 1L, n.toLong(), facts(mid(n), sha = sha.hex)))
    return sha
  }

  private fun phoneFile(bytes: ByteArray): Sha256 {
    val sha = Sha256.of(bytes)
    blobs.writeAtomically(blobs.original(sha, MediaKind.PNG), bytes)
    return sha
  }

  @Test
  fun oneRoundLeavesBothSidesWithTheSameChangesAndEachOthersFiles() = runBlocking {
    val pcSha = pcPicture(1)
    pc.add(change(pc.device.value, 2, 2, Op.TagAdd(mid(1), tag("加班"))))
    val mine = phoneFile("phone picture".toByteArray())
    store.record(facts(mid(50), sha = mine.hex))
    store.record(Op.SetNote(mid(1), "手機寫的備註"))

    val r = run()

    assertEquals(pc.device, r.pcDevice)
    assertEquals(2, r.pulledNew)
    assertEquals(2, r.pushed)
    assertEquals(1, r.thumbsDown)
    assertEquals(1, r.blobsUp)
    assertEquals("兩邊的日誌是同一組 Change", store.changes().toSet(), pc.journal.toSet())
    assertArrayEquals("電腦收到手機的原圖", "phone picture".toByteArray(), pc.blobs[mine])
    assertArrayEquals("thumb 1".toByteArray(), blobs.thumb(pcSha).readBytes())
    assertFalse("手機預設不拉原圖（用到才拉）", blobs.original(pcSha, MediaKind.PNG).isFile)
    assertEquals(listOf(tag("加班")), store.find(mid(1))!!.tags)
    assertEquals("手機寫的備註", store.find(mid(1))!!.note)
  }

  @Test
  fun aSecondRoundOnlyAsksForWhatIsNew() = runBlocking {
    pcPicture(1)
    run()
    pc.log.clear()
    val r = run()
    assertEquals(0, r.pulledNew)
    assertEquals(0, r.pushed)
    assertTrue("從上次停下的位置拉：${pc.log}", pc.log.contains("GET /changes?since=1&limit=500"))
    assertTrue("沒有東西要推", pc.log.none { it.startsWith("POST /changes") })
  }

  @Test
  fun aRoundCutOffHalfwayKeepsThePagesThatArrivedAndTheNextRoundFinishes() = runBlocking {
    repeat(Protocol.PAGE_MAX + 20) { pc.add(change(pc.device.value, it + 1L, it + 1L, Op.SetNote(mid(1), "第 $it 次"))) }
    pc.cutOffPull = 2
    var cut: DirectError? = null
    try {
      run()
    } catch (e: DirectError.Transport) {
      cut = e
    }
    assertNotNull("第二頁斷線要回報，不是吞掉", cut)
    assertEquals("第一頁與它的游標已經落地", Protocol.PAGE_MAX.toLong(), store.cursor(pc.device.value))
    assertEquals(Protocol.PAGE_MAX, store.changes().size)

    pc.cutOffPull = null
    pc.log.clear()
    val r = run()
    assertEquals(20, r.pulledNew)
    assertEquals("不重拉第一頁", listOf("GET /changes?since=${Protocol.PAGE_MAX}&limit=500"), pc.log.filter { it.startsWith("GET /changes") })
    assertEquals(Protocol.PAGE_MAX + 20, store.changes().size)
  }

  @Test
  fun pushingStartsAfterWhatTheComputerAlreadyHasInARow() = runBlocking {
    repeat(3) { store.record(Op.SetNote(mid(1), "備註 $it")) }
    val own = store.changes()
    pc.add(own[0])
    pc.add(own[1])
    pc.log.clear()
    val r = run()
    assertEquals(1, r.pushed)
    assertEquals("只送電腦還沒有的那一筆", listOf(1), pc.pushedBatches.toList())
    assertEquals(3, pc.journal.count { it.device == store.deviceId })
  }

  @Test
  fun aCursorBeyondTheComputersHeadMeansANewLibraryAndPullsFromTheStart() = runBlocking {
    pcPicture(1)
    store.applyPage(emptyList(), pc.device.value, 99)
    val r = run()
    assertEquals(1, r.pulledNew)
    assertTrue(pc.log.contains("GET /changes?since=0&limit=500"))
    assertEquals(1L, store.cursor(pc.device.value))
  }

  @Test
  fun aPageWhoseCursorDoesNotMoveIsAProtocolErrorNotAnEndlessLoop() = runBlocking {
    pcPicture(1)
    pcPicture(2)
    pc.pageOverride = { it.copy(changes = emptyList(), next = LogPos(0), more = true) }
    var err: DirectError? = null
    try {
      run()
    } catch (e: DirectError.Protocol) {
      err = e
    }
    assertNotNull(err)
    assertEquals(1, pc.log.count { it.startsWith("GET /changes") })
  }

  @Test
  fun aPulledChangeWithACounterOutsideTheSafeRangeIsRefusedAndNothingOfThePageIsKept() = runBlocking {
    pcPicture(1)
    pc.pageOverride = { p -> p.copy(changes = p.changes + change(pc.device.value, 0, 2, Op.SetNote(mid(1), "seq 0"))) }
    var err: DirectError? = null
    try {
      run()
    } catch (e: DirectError.Protocol) {
      err = e
    }
    assertNotNull(err)
    assertEquals(0, store.changes().size)
    assertEquals(0L, store.cursor(pc.device.value))
  }

  @Test
  fun aForgottenTokenStopsBeforeTouchingAnything() = runBlocking {
    store.record(Op.SetNote(mid(1), "不該送出去"))
    pc.revoked = true
    var err: DirectError? = null
    try {
      run()
    } catch (e: DirectError.Unauthorized) {
      err = e
    }
    assertNotNull(err)
    assertEquals(listOf("GET /status"), pc.log.toList())
  }

  @Test
  fun anOriginalWhoseBytesDoNotMatchItsNameNeverReachesDisk() = runBlocking {
    val sha = pcPicture(1)
    run()
    pc.blobs[sha] = "something else".toByteArray()
    val facts = store.find(mid(1))!!.facts
    var err: DirectError? = null
    try {
      DirectSync(store, blobs).fetchOriginal(peer(), facts)
    } catch (e: DirectError.HashMismatch) {
      err = e
    }
    assertNotNull(err)
    assertFalse(blobs.original(sha, MediaKind.PNG).isFile)

    pc.blobs[sha] = "pc picture 1".toByteArray()
    assertTrue(DirectSync(store, blobs).fetchOriginal(peer(), facts))
    assertFalse("已經在手機上就不再下載", DirectSync(store, blobs).fetchOriginal(peer(), facts))
  }

  @Test
  fun withAllOriginalsOnTheRoundAlsoDownloadsThem() = runBlocking {
    val sha = pcPicture(1)
    val r = DirectSync(store, blobs).run(peer(), fetchBlobs = true)
    assertEquals(1, r.blobsDown)
    assertArrayEquals("pc picture 1".toByteArray(), blobs.original(sha, MediaKind.PNG).readBytes())
  }
}
