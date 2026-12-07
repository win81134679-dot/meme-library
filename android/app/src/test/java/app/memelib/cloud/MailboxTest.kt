package app.memelib.cloud

import androidx.room.Room
import androidx.test.core.app.ApplicationProvider
import app.memelib.data.Blobs
import app.memelib.data.MemeDatabase
import app.memelib.data.MemeStore
import app.memelib.model.Change
import app.memelib.model.MediaKind
import app.memelib.model.Op
import app.memelib.model.Sha256
import app.memelib.model.WireJson
import app.memelib.model.change
import app.memelib.model.dev
import app.memelib.model.facts
import app.memelib.model.mid
import app.memelib.model.tag
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.builtins.ListSerializer
import okhttp3.OkHttpClient
import okhttp3.Request
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class MailboxTest {
  private val context = ApplicationProvider.getApplicationContext<android.content.Context>()
  private val root = File(context.cacheDir, "mailbox-${System.nanoTime()}")
  private val blobs = Blobs(root)
  private lateinit var db: MemeDatabase
  private lateinit var store: MemeStore
  private val s3 = FakeS3()
  private lateinit var mailbox: Mailbox

  @Before
  fun setUp() {
    db = Room.inMemoryDatabaseBuilder(context, MemeDatabase::class.java).allowMainThreadQueries().build()
    store = runBlocking { MemeStore.open(db) }
    mailbox = Mailbox(s3.remote(), store, blobs)
  }

  @After
  fun tearDown() {
    s3.close()
    db.close()
    root.deleteRecursively()
  }

  private fun picture(n: Int): Pair<ByteArray, Sha256> {
    val bytes = "fake picture bytes $n".toByteArray()
    return bytes to Sha256.of(bytes)
  }

  private fun segment(from: Long, to: Long, changes: List<Change>) {
    s3.put(
      MailKey.Segment(dev("pc"), from, to).objectKey().value,
      WireJson.encodeToString(ListSerializer(Change.serializer()), changes).toByteArray(),
      "application/json",
    )
  }

  /** What the desktop would have pushed: two pictures, one with a thumbnail, and a tag on the first. */
  private fun desktopPushed(): Pair<Sha256, Sha256> {
    val (bytes1, sha1) = picture(1)
    val (bytes2, sha2) = picture(2)
    s3.put(MailKey.Blob(sha1).objectKey().value, bytes1)
    s3.put(MailKey.Blob(sha2).objectKey().value, bytes2)
    s3.put(MailKey.Thumb(sha1).objectKey().value, "thumb 1".toByteArray(), "image/webp")
    segment(1, 3, listOf(
      change("pc", 1, 1, facts(mid(1), sha = sha1.hex)),
      change("pc", 2, 2, Op.TagAdd(mid(1), tag("加班"))),
      change("pc", 3, 3, facts(mid(2), sha = sha2.hex)),
    ))
    segment(4, 4, listOf(change("pc", 4, 4, Op.SetNote(mid(2), "電腦寫的"))))
    return sha1 to sha2
  }

  @Test
  fun pullAppliesTheDesktopsSegmentsInOrderAndFetchesThumbnails() = runBlocking {
    val (sha1, sha2) = desktopPushed()
    val cursor = CloudCursor()
    val report = mailbox.pull(cursor)

    assertEquals(4, report.applied)
    assertEquals(0, report.duplicates)
    assertEquals(setOf(mid(1), mid(2)), store.memes.value.map { it.id }.toSet())
    assertEquals(listOf(tag("加班")), store.find(mid(1))!!.tags)
    assertEquals("電腦寫的", store.find(mid(2))!!.note)
    assertEquals("縮圖只有第一張有", 1, report.thumbsFetched)
    assertEquals(listOf(sha2), report.missingThumbs)
    assertEquals("thumb 1", blobs.thumb(sha1).readText())
    assertFalse("手機預設不拉原圖", blobs.original(sha1, MediaKind.PNG).exists())
    assertEquals(4L, cursor.pulled["pc"])
  }

  @Test
  fun pullAgainDoesNotTouchTheSegmentsAgainAndALostCursorStillConverges() = runBlocking {
    desktopPushed()
    val cursor = CloudCursor()
    mailbox.pull(cursor)

    s3.log.clear()
    val second = mailbox.pull(cursor)
    assertEquals(0, second.applied)
    assertTrue("游標之後沒有東西要拿", s3.log.none { it.startsWith("GET changes/") })

    val fromScratch = mailbox.pull(CloudCursor())
    assertEquals("游標弄丟了重來，結果一樣", 0, fromScratch.applied)
    assertEquals(4, fromScratch.duplicates)
    assertEquals(2, store.memes.value.size)
  }

  @Test
  fun pullWithFetchBlobsBringsTheOriginalsAndVerifiesThem() = runBlocking {
    val (sha1, _) = desktopPushed()
    val report = mailbox.pull(CloudCursor(), fetchBlobs = true)
    assertEquals(2, report.blobsFetched)
    assertEquals("fake picture bytes 1", blobs.original(sha1, MediaKind.PNG).readText())
  }

  @Test
  fun aMissingSegmentIsAnErrorAndLaterSegmentsAreNotApplied() = runBlocking {
    val sha1 = picture(1).second
    segment(1, 3, listOf(change("pc", 1, 1, facts(mid(1), sha = sha1.hex))))
    segment(7, 9, listOf(change("pc", 7, 7, Op.SetNote(mid(1), "不該被套用"))))
    val cursor = CloudCursor()

    val e = assertThrows(CloudError.SegmentGap::class.java) { runBlocking { mailbox.pull(cursor) } }
    assertEquals(3L, e.have)
    assertEquals(7L, e.nextFrom)
    assertEquals("前一段已經套用、游標停在 3", 3L, cursor.pulled["pc"])
    assertEquals("", store.find(mid(1))!!.note)
  }

  @Test
  fun aSegmentThatIsNotAChangeArrayIsReportedAsCorrupt() {
    s3.put(MailKey.Segment(dev("pc"), 1, 1).objectKey().value, "[{\"nonsense\":1}]".toByteArray())
    assertThrows(CloudError.Corrupt::class.java) { runBlocking { mailbox.pull(CloudCursor()) } }
  }

  @Test
  fun keysThatAreNotMailboxObjectsAreIgnored() = runBlocking {
    s3.put("my-own-notes.txt", "hi".toByteArray())
    s3.put("changes/pc/not-a-segment.json", "x".toByteArray())
    s3.put("blobs/not-a-hash", "x".toByteArray())
    assertEquals(0, mailbox.pull(CloudCursor()).applied)
  }

  @Test
  fun postInboxPutsEachOriginalBeforeTheChangeThatNamesItAndNeverRepeatsItself() = runBlocking {
    val (bytes, sha) = picture(5)
    val file = blobs.original(sha, MediaKind.PNG)
    file.parentFile!!.mkdirs()
    file.writeBytes(bytes)
    store.record(facts(mid(5), sha = sha.hex))
    store.record(Op.SetNote(mid(5), "手機寫的"))
    val me = store.deviceId
    val cursor = CloudCursor()

    val report = mailbox.postInbox(cursor)
    assertEquals(2, report.changes)
    assertEquals(1, report.blobsUploaded)
    val puts = s3.puts()
    val blobAt = puts.indexOf("inbox/$me/blobs/$sha")
    val addAt = puts.indexOfFirst { it.startsWith("inbox/$me/") && it.endsWith("-00000000000000000001.json") }
    assertTrue("原圖先放：$puts", blobAt in 0 until addAt)
    assertEquals(bytes.toList(), s3.objects["inbox/$me/blobs/$sha"]!!.bytes.toList())
    assertEquals(2L, cursor.posted)
    val uploaded = s3.objects.keys.filter { MailKey.parse(it) is MailKey.InboxChange }
    assertEquals(2, uploaded.size)
    val decoded = uploaded.map { WireJson.decodeFromString(Change.serializer(), String(s3.objects.getValue(it).bytes)) }
    assertEquals(store.changes(), decoded.sortedBy { it.seq.value })

    s3.log.clear()
    assertEquals("游標之後沒有新的，不重傳", 0, mailbox.postInbox(cursor).changes)
    assertTrue(s3.puts().isEmpty())

    s3.log.clear()
    val again = mailbox.postInbox(CloudCursor())
    assertEquals("游標弄丟了：Change 檔重放", 2, again.changes)
    assertEquals("但原圖已經在信箱裡，不重傳", 0, again.blobsUploaded)
    assertTrue(s3.puts().none { it.contains("/blobs/") })
  }

  @Test
  fun postInboxRefusesToUploadAnOriginalThatIsMissingOrWrong() {
    val (_, sha) = picture(6)
    runBlocking { store.record(facts(mid(6), sha = sha.hex)) }
    assertThrows(CloudError.MissingLocalBlob::class.java) { runBlocking { mailbox.postInbox(CloudCursor()) } }
    assertTrue("沒傳任何東西", s3.puts().isEmpty())

    val file = blobs.original(sha, MediaKind.PNG)
    file.parentFile!!.mkdirs()
    file.writeBytes("not the bytes the hash names".toByteArray())
    assertThrows(CloudError.HashMismatch::class.java) { runBlocking { mailbox.postInbox(CloudCursor()) } }
    assertTrue(s3.puts().isEmpty())
  }

  @Test
  fun fetchBlobRefusesBytesWhoseHashIsNotTheirName() = runBlocking {
    val (_, sha) = picture(7)
    val f = facts(mid(7), sha = sha.hex)
    s3.put(MailKey.Blob(sha).objectKey().value, "tampered".toByteArray())
    assertThrows(CloudError.HashMismatch::class.java) { runBlocking { mailbox.fetchBlob(f) } }
    assertFalse("壞的內容不落地", blobs.original(sha, MediaKind.PNG).exists())
    assertTrue(root.walkTopDown().none { it.name.endsWith(".part") })
  }

  @Test
  fun fetchBlobDownloadsOnceThenFindsItLocalAndReportsWhatTheCloudLacks() = runBlocking {
    val (bytes, sha) = picture(8)
    val f = facts(mid(8), sha = sha.hex)
    assertEquals(BlobFetch.NOT_IN_CLOUD, mailbox.fetchBlob(f))
    s3.put(MailKey.Blob(sha).objectKey().value, bytes)
    assertEquals(BlobFetch.DOWNLOADED, mailbox.fetchBlob(f))
    assertEquals(bytes.toList(), blobs.original(sha, MediaKind.PNG).readBytes().toList())
    s3.log.clear()
    assertEquals(BlobFetch.ALREADY_LOCAL, mailbox.fetchBlob(f))
    assertTrue(s3.log.isEmpty())
  }

  @Test
  fun shareUrlIsAPresignedGetThatWorksWithoutAnyHeaderAndExpiresAfterSevenDays() = runBlocking {
    val (bytes, sha) = picture(9)
    assertThrows(CloudError.NotInCloud::class.java) { runBlocking { mailbox.shareUrl(sha) } }
    s3.put(MailKey.Blob(sha).objectKey().value, bytes)

    val t0 = 1_765_000_000_000L
    val remote = s3.remote(clock = { t0 })
    s3.nowMs = { t0 + 3_600_000 }
    val url = Mailbox(remote, store, blobs).shareUrl(sha)
    assertTrue(url.contains("X-Amz-Expires=604800"))

    val client = OkHttpClient()
    fun fetch(u: String) = client.newCall(Request.Builder().url(u).build()).execute().use { it.code to it.body.bytes() }
    val ok = fetch(url)
    assertEquals(200, ok.first)
    assertEquals(bytes.toList(), ok.second.toList())

    assertEquals("簽章被改過", 403, fetch(url.replace("X-Amz-Expires=604800", "X-Amz-Expires=604799")).first)
    s3.nowMs = { t0 + 7L * 24 * 3600 * 1000 + 1_000 }
    assertEquals("過期之後", 403, fetch(url).first)
  }

  @Test
  fun aWrongSecretComesBackAsAnHttp403WithTheServicesCode() {
    val bad = s3.remote(secretOverride = "wrong-secret")
    val e = assertThrows(CloudError.Http::class.java) { runBlocking { bad.list("") } }
    assertEquals(403, e.status)
    assertEquals("SignatureDoesNotMatch", e.code)
    assertTrue(e.userMessage().contains("金鑰"))
  }

  @Test
  fun listFollowsContinuationTokensAndReturnsEveryKeyInOrder() = runBlocking {
    s3.pageSize = 2
    val keys = listOf("a/1", "a/2", "a/3", "a/4", "a/5", "b/1")
    keys.forEach { s3.put(it, it.toByteArray()) }
    val got = s3.remote().list("a/")
    assertEquals(keys.take(5), got.map { it.key.value })
    assertEquals(3, s3.log.count { it.startsWith("LIST") })
  }

  @Test
  fun keysWithSpacesPlusAmpersandAndNonAsciiRoundTripThroughSigning() = runBlocking {
    val remote = s3.remote()
    val key = ObjectKey.of("inbox/d1/a b+c&d~梗.json")
    remote.put(key, "body".toByteArray(), "application/json")
    assertEquals("body", String(remote.get(key)!!))
    assertEquals(4L, remote.head(key))
    assertEquals(listOf(key.value), remote.list("inbox/d1/").map { it.key.value })
    remote.delete(key)
    assertNull(remote.get(key))
    remote.delete(key)
  }

  @Test
  fun aMissingBucketIsAnErrorNotAnAbsentKey() {
    val wrong = S3Remote(CloudConfig(s3.endpoint, "other-bucket", s3.region, s3.accessKey, Secret("fake-secret-for-tests-only")))
    val e = assertThrows(CloudError.Http::class.java) { runBlocking { wrong.get(ObjectKey.of("blobs/x")) } }
    assertEquals("NoSuchBucket", e.code)
  }

  @Test
  fun mailKeysParseWhatTheyWriteAndIgnoreZeroPaddingWhenReading() {
    val sha = Sha256.of("x".toByteArray())
    val keys = listOf(
      MailKey.Segment(dev("pc"), 1, 500), MailKey.Blob(sha), MailKey.Thumb(sha),
      MailKey.InboxChange(dev("phone-1"), 12, 3), MailKey.InboxBlob(dev("phone-1"), sha),
    )
    for (k in keys) assertEquals(k, MailKey.parse(k.objectKey().value))
    assertEquals("changes/pc/000000000001-000000000500.json", keys[0].objectKey().value)
    assertEquals("inbox/phone-1/00000000000000000012-00000000000000000003.json", keys[3].objectKey().value)
    assertEquals(MailKey.InboxChange(dev("phone-1"), 7, 3), MailKey.parse("inbox/phone-1/7-3.json"))
    assertNull(MailKey.parse("inbox/phone-1/x-3.json"))
    assertNull(MailKey.parse("readme.txt"))
  }

  @Test
  fun aVirtualHostConfigSignsTheAwsDocumentedPresignedExample() {
    val cfg = CloudConfig(
      "https://s3.amazonaws.com", "examplebucket", "us-east-1", "AKIAIOSFODNN7EXAMPLE",
      Secret("wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY"), Addressing.VIRTUAL_HOST,
    )
    val url = S3Remote(cfg).presignGetAt(ObjectKey.of("test.txt"), 86_400, Sigv4.parseAmzDate("20130524T000000Z")!!)
    assertEquals(
      "https://examplebucket.s3.amazonaws.com/test.txt?X-Amz-Algorithm=AWS4-HMAC-SHA256&" +
        "X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request&" +
        "X-Amz-Date=20130524T000000Z&X-Amz-Expires=86400&X-Amz-SignedHeaders=host&" +
        "X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404",
      url,
    )
  }

  @Test
  fun pathStyleKeepsTheBucketInThePathAndEndpointsAreCheckedOnce() {
    val r = S3Remote(CloudConfig("https://acct.r2.cloudflarestorage.com", "memes", "auto", "AK", Secret("s")))
    val p = r.prepare("GET", ObjectKey.of("inbox/d1/blobs/x y"), emptyList(), ByteArray(0), 1_369_353_600_000)
    assertEquals("https://acct.r2.cloudflarestorage.com/memes/inbox/d1/blobs/x%20y", p.url)
    for (bad in listOf("s3.amazonaws.com", "https://", "https://h/path", "https://h:x", "ftp://h", "https://u@h")) {
      assertThrows(bad, CloudError.Config::class.java) { Endpoint.parse(bad) }
    }
    assertEquals("h", Endpoint.parse("https://h:443").hostHeader())
    assertEquals("b.h:9000", Endpoint.parse("http://h:9000").hostHeader("b"))
  }

  @Test
  fun configToStringHidesTheSecret() {
    val shown = s3.config().toString()
    assertFalse(shown.contains("fake-secret-for-tests-only"))
    assertTrue(shown.contains("Secret(***)"))
  }
}
