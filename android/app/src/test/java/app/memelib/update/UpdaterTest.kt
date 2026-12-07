package app.memelib.update

import android.Manifest
import android.app.Application
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.provider.Settings
import androidx.test.core.app.ApplicationProvider
import app.memelib.R
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.runBlocking
import mockwebserver3.Dispatcher
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import mockwebserver3.RecordedRequest
import okio.Buffer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.File
import java.security.KeyPairGenerator
import java.security.MessageDigest
import java.security.Signature
import java.security.spec.ECGenParameterSpec
import java.util.Base64

/** The phone's update flow against a MockWebServer playing GitHub Releases, signed with a key made for the test. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class UpdaterTest {
  private val app = ApplicationProvider.getApplicationContext<Application>()
  private val keys = KeyPairGenerator.getInstance("EC").apply { initialize(ECGenParameterSpec("secp256r1")) }.generateKeyPair()
  private val routes = mutableMapOf<String, ByteArray>()
  private val server = MockWebServer().apply {
    dispatcher = object : Dispatcher() {
      override fun dispatch(request: RecordedRequest): MockResponse {
        val body = routes[request.url.encodedPath] ?: return MockResponse.Builder().code(404).build()
        return MockResponse.Builder().code(200).body(Buffer().write(body)).build()
      }
    }
    start()
  }
  private val dir = File(app.cacheDir, "updates-${System.nanoTime()}")
  private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
  private val apk = ByteArray(300_000) { (it % 251).toByte() }

  @After fun cleanup() {
    server.close()
    dir.deleteRecursively()
  }

  private fun hex(b: ByteArray) = MessageDigest.getInstance("SHA-256").digest(b).joinToString("") { "%02x".format(it) }

  private fun sign(bytes: ByteArray) = Base64.getEncoder().encode(
    Signature.getInstance("SHA256withECDSA").run { initSign(keys.private); update(bytes); sign() },
  )

  /** Publishes a signed update.json for [version] whose APK entry describes [described] (the served file is [apk]). */
  private fun publish(version: String, described: ByteArray = apk, signWith: (ByteArray) -> ByteArray = ::sign) {
    val manifest = """
      {"format": 1, "version": "$version", "published": "2026-12-07", "notes": "修好複製 GIF",
       "android": {"name": "meme-library-$version.apk", "url": "${server.url("/files/app.apk")}",
                   "size": ${described.size}, "sha256": "${hex(described)}"}}
    """.trimIndent().toByteArray()
    routes["/update.json"] = manifest
    routes["/update.json.sig"] = signWith(manifest)
    routes["/files/app.apk"] = apk
  }

  private fun client(url: String = server.url("/update.json").toString()) = UpdateClient(url, keys.public)

  private class Recording : ApkInstaller {
    val handed = mutableListOf<File>()
    override fun install(apk: File): InstallStart = InstallStart.STARTED.also { handed += apk }
  }

  private fun updater(
    now: () -> Long = { NOW },
    url: String = server.url("/update.json").toString(),
    installer: ApkInstaller = Recording(),
    notified: MutableList<Version> = mutableListOf(),
  ) = Updater(
    client(url), Version.parse("0.1.0")!!, dir,
    app.getSharedPreferences("update-test-${System.nanoTime()}", Context.MODE_PRIVATE),
    installer, { notified += it }, scope, now,
  )

  @Test fun fetchVerifiesTheSignatureAndSeparatesNetworkTrouble() {
    publish("0.2.0")
    assertEquals("0.2.0", client().fetch().version.toString())
    routes["/update.json"] = routes["/update.json"]!!.toString(Charsets.UTF_8).replace("0.2.0", "9.9.9").toByteArray()
    try {
      client().fetch(); fail("forged manifest")
    } catch (_: UpdateException.BadSignature) {
    }
    try {
      client(server.url("/missing/update.json").toString()).fetch(); fail("404")
    } catch (_: UpdateException.Network) {
    }
    val down = server.url("/update.json").toString()
    server.close()
    try {
      client(down).fetch(); fail("server gone")
    } catch (_: UpdateException.Network) {
    }
  }

  @Test fun downloadsLandOnlyWhenSizeAndDigestMatch() {
    publish("0.2.0")
    val asset = client().fetch().android!!
    var seen = 0L
    val file = client().download(asset, dir) { seen = it }
    assertTrue(file.readBytes().contentEquals(apk))
    assertEquals(apk.size.toLong(), seen)
    assertEquals(listOf(asset.name), dir.list()!!.toList())

    val requests = server.requestCount
    client().download(asset, dir)
    assertEquals("a good file already there is reused", requests, server.requestCount)

    for (wrong in listOf(apk.copyOf().also { it[0] = 9 }, apk + byteArrayOf(1), apk.copyOf(apk.size - 1))) {
      dir.deleteRecursively()
      val described = Asset(asset.name, asset.url, wrong.size.toLong(), hex(wrong))
      try {
        client().download(described, dir); fail("should not land")
      } catch (_: UpdateException) {
      }
      assertTrue("nothing left behind: ${dir.list()?.toList()}", dir.list().isNullOrEmpty())
    }
  }

  @Test fun automaticChecksRunOncePerDayAndOnlyThoseNotify() = runBlocking {
    publish("0.2.0")
    var now = NOW
    val notified = mutableListOf<Version>()
    val u = updater(now = { now }, notified = notified)
    u.autoCheck()!!.join()
    assertTrue(u.phase.value is UpdatePhase.Available)
    assertEquals(listOf(Version.parse("0.2.0")), notified)
    assertNull("same day: no second request", u.autoCheck())
    assertEquals(2, server.requestCount)
    now += 24 * 3_600_000L
    u.autoCheck()!!.join()
    assertEquals("next day checks again", 4, server.requestCount)

    val manual = updater(notified = notified)
    manual.check(manual = true)!!.join()
    assertTrue(manual.phase.value is UpdatePhase.Available)
    assertEquals("a manual check does not notify", 2, notified.size)

    publish("0.1.0")
    val same = updater()
    same.check(manual = true)!!.join()
    assertEquals(UpdatePhase.Latest, same.phase.value)
  }

  @Test fun unreachableIsSilentForAutomaticChecksAndShownForManualOnes() = runBlocking {
    val gone = server.url("/update.json").toString()
    server.close()
    val notified = mutableListOf<Version>()
    val auto = updater(url = gone, notified = notified)
    auto.autoCheck()!!.join()
    assertEquals(UpdatePhase.Idle, auto.phase.value)
    assertTrue(notified.isEmpty())
    val manual = updater(url = gone)
    manual.check(manual = true)!!.join()
    val failed = manual.phase.value as UpdatePhase.Failed
    assertTrue(failed.message, failed.message.contains("連不上"))
    assertNull(failed.offer)
  }

  @Test fun installRechecksTheApkThenHandsItToTheSystem() = runBlocking {
    publish("0.2.0")
    val installer = Recording()
    val u = updater(installer = installer)
    u.check(manual = true)!!.join()
    u.download()!!.join()
    val ready = u.phase.value as UpdatePhase.Ready
    assertTrue("nothing handed over before 安裝", installer.handed.isEmpty())
    assertEquals(InstallStart.STARTED, u.install())
    assertEquals(listOf(ready.file), installer.handed)
  }

  @Test fun anApkSwappedAfterDownloadIsDeletedNotInstalled() = runBlocking {
    publish("0.2.0")
    val installer = Recording()
    val u = updater(installer = installer)
    u.check(manual = true)!!.join()
    u.download()!!.join()
    val ready = u.phase.value as UpdatePhase.Ready
    ready.file.writeBytes(apk.copyOf().also { it[10] = 0 })
    assertNull(u.install())
    assertTrue(installer.handed.isEmpty())
    assertFalse(ready.file.exists())
    assertTrue((u.phase.value as UpdatePhase.Failed).offer != null)
  }

  @Test fun aMismatchedDownloadIsReportedAndRemoved() = runBlocking {
    publish("0.2.0", described = apk.copyOf().also { it[0] = 1 })
    val u = updater()
    u.check(manual = true)!!.join()
    u.download()!!.join()
    val failed = u.phase.value as UpdatePhase.Failed
    assertTrue(failed.message, failed.message.contains("SHA-256"))
    assertTrue(dir.list().isNullOrEmpty())
  }

  /**
   * FileProvider itself cannot run here: it matches roots with '/' and the test JVM on Windows hands it '\' paths
   * (every getUriForFile fails, blobs/ and edits/ too). So the test checks the provider is configured for the updates
   * folder, and the intent around the URI the provider would give.
   */
  @Test fun theSystemInstallerGetsAReadableContentUri() {
    val parser = app.resources.getXml(R.xml.file_paths)
    val cachePaths = buildList {
      while (parser.next() != org.xmlpull.v1.XmlPullParser.END_DOCUMENT) {
        if (parser.eventType == org.xmlpull.v1.XmlPullParser.START_TAG && parser.name == "cache-path") {
          add(parser.getAttributeValue("http://schemas.android.com/apk/res/android", "path") ?: parser.getAttributeValue(null, "path"))
        }
      }
    }
    assertTrue("FileProvider serves cache/updates/: $cachePaths", "updates/" in cachePaths)

    val apkFile = File(app.cacheDir, "updates/meme-library-0.2.0.apk").apply { parentFile!!.mkdirs(); writeBytes(apk) }
    val uri = android.net.Uri.parse("content://${app.packageName}.files/updates/${apkFile.name}")
    val installer = SystemApkInstaller(app) { f -> assertEquals(apkFile, f); uri }
    shadowOf(app.packageManager).setCanRequestPackageInstalls(true)
    assertEquals(InstallStart.STARTED, installer.install(apkFile))
    val view = shadowOf(app).nextStartedActivity
    assertEquals(Intent.ACTION_VIEW, view.action)
    assertEquals(SystemApkInstaller.APK_MIME, view.type)
    assertEquals(uri, view.data)
    assertTrue(view.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)

    shadowOf(app.packageManager).setCanRequestPackageInstalls(false)
    assertEquals(InstallStart.NEEDS_PERMISSION, installer.install(apkFile))
    val settings = shadowOf(app).nextStartedActivity
    assertEquals(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, settings.action)
    assertEquals("package:${app.packageName}", settings.dataString)
  }

  @Test fun theNotificationUsesTheMonochromeIconAndNeedsPermission() {
    val nm = app.getSystemService(NotificationManager::class.java)
    UpdateNotifier(app).newVersion(Version.parse("0.2.0")!!)
    assertTrue("no permission, no notification", shadowOf(nm).allNotifications.isEmpty())

    shadowOf(app).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
    UpdateNotifier(app).newVersion(Version.parse("0.2.0")!!)
    val n = shadowOf(nm).allNotifications.single()
    assertEquals(R.drawable.ic_stat_memelib, n.smallIcon.resId)
    assertEquals(UpdateNotifier.CHANNEL, n.channelId)
    assertEquals("梗圖庫有新版", shadowOf(n).contentTitle)
    assertTrue(shadowOf(n).contentText.toString().startsWith("0.2.0 可以更新了"))
  }

  private companion object {
    // 2026-12-07 10:00 in Taipei.
    const val NOW = 1_796_608_800_000L
  }
}
