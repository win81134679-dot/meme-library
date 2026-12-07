package app.memelib.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Surface
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.material3.SnackbarHostState
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.test.core.app.ApplicationProvider
import app.memelib.CachePolicy
import app.memelib.SettingsData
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
import app.memelib.model.MemeSearch
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.captureScreenRoboImage
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File
import java.time.ZoneId

private const val PHONE = "w411dp-h891dp-xhdpi"
private const val NOW = 1_765_100_000_000L
private val TAIPEI: ZoneId = ZoneId.of("Asia/Taipei")

@OptIn(ExperimentalRoborazziApi::class)
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = PHONE)
class ScreenshotTest {
  @get:Rule val compose = createComposeRule()

  private val root = File(ApplicationProvider.getApplicationContext<android.content.Context>().cacheDir, "shots-${System.nanoTime()}").also { it.mkdirs() }
  private val lib = FakeLibrary(root, NOW)
  private val visible = lib.memes.sortedByDescending { it.facts.addedAt.ms }
  private val tags = MemeSearch.tagCounts(lib.all)

  @After
  fun cleanup() {
    root.deleteRecursively()
  }

  @Test fun wallLight() = shoot("wall-light.png") { Wall() }
  @Test fun wallDark() = shoot("wall-dark.png", dark = true) { Wall() }
  @Test fun searchLight() = shoot("search-light.png") { Search() }
  @Test fun searchDark() = shoot("search-dark.png", dark = true) { Search() }
  @Test fun detailLight() = shoot("detail-light.png") { Detail() }
  @Test fun detailDark() = shoot("detail-dark.png", dark = true) { Detail() }
  @Test fun detailWithShareLink() = shoot("detail-cloud-light.png") {
    val m = lib.memes.first { it.useCount == 12 }
    DetailScreen(visible, m.id, ocrEnabled = true, actions = DetailActions(), nowMs = NOW, cloudAvailable = true)
  }
  @Test fun recentLight() = shoot("recent-light.png") { Recent(RecentTab.USED) }
  @Test fun recentDark() = shoot("recent-dark.png", dark = true) { Recent(RecentTab.USED) }
  @Test fun settingsLight() = shoot("settings-light.png") { Settings() }
  @Test fun settingsDark() = shoot("settings-dark.png", dark = true) { Settings() }

  @Test fun wallSelecting() = shoot("wall-selecting-light.png") {
    AppShell(Tab.WALL, {}) {
      WallScreen(visible, tags, null, setOf(visible[0].id, visible[2].id, visible[4].id), WallStatus(visible.size), WallActions())
    }
  }

  @Test fun wallSelectionMenu() = shoot("wall-select-menu-light.png") {
    AppShell(Tab.WALL, {}) {
      WallScreen(visible, tags, null, setOf(visible[0].id, visible[3].id, visible[4].id), WallStatus(visible.size), WallActions(), selectionMenuOpen = true)
    }
  }

  private fun remote() = setOf(visible[1].id, visible[2].id, visible[5].id)

  @Test fun wallSynced() = shoot("wall-synced-light.png") {
    AppShell(Tab.WALL, {}) { WallScreen(visible, tags, null, emptySet(), WallStatus(visible.size, "辦公室電腦", remote()), WallActions()) }
  }

  @Test fun wallOffline() = shoot("wall-offline-light.png") { WallOffline() }
  @Test fun wallOfflineDark() = shoot("wall-offline-dark.png", dark = true) { WallOffline() }

  @Composable
  private fun WallOffline() {
    val snack = remember { SnackbarHostState() }
    LaunchedEffect(Unit) { snack.showSnackbar("這張的原圖還在電腦上，連上電腦後再點一次就會下載", actionLabel = "知道了") }
    AppShell(Tab.WALL, {}, snack) {
      WallScreen(visible, tags, null, emptySet(), WallStatus(visible.size, "辦公室電腦", remote(), offline = true), WallActions())
    }
  }

  @Test fun recentTrash() = shoot("recent-trash-light.png") { Recent(RecentTab.TRASH) }

  @Test fun receivedSheet() = shoot("share-received-light.png") {
    val added = visible[0]
    ReceivedSheet(
      Received(listOf(added)), ocrEnabled = true, suggestions = tags.map { it.first },
      onToggleTag = { _, _ -> }, onNewTag = {}, onDone = {}, onView = {},
    )
  }

  @Test fun duplicateSheet() = shoot("share-duplicate-light.png") {
    DuplicateSheet(lib.memes.first { it.useCount == 12 }, onView = {}, onOk = {}, nowMs = NOW)
  }

  @Test fun settingsPairedLight() = shoot("settings-paired-light.png") { SettingsPaired(listOf(office())) }
  @Test fun settingsPairedDark() = shoot("settings-paired-dark.png", dark = true) { SettingsPaired(listOf(office())) }
  @Test fun settingsPairedFailed() = shoot("settings-paired-failed-light.png") {
    SettingsPaired(listOf(office(lastSync = LastSync.Failed("雲端金鑰不對或沒有權限，請在電腦上重新產生配對碼", null))))
  }
  @Test fun settingsTwoComputers() = shoot("settings-two-pcs-light.png") {
    SettingsPaired(listOf(office(), home(DirectLink.Pending(PairToken.parse("k3Jd8-Qw_x9Zp2LmN4vB7tYh"), Time(NOW + 7 * 60_000)))))
  }
  @Test fun settingsTwoComputersDark() = shoot("settings-two-pcs-dark.png", dark = true) {
    SettingsPaired(listOf(office(), home(DirectLink.Pending(PairToken.parse("k3Jd8-Qw_x9Zp2LmN4vB7tYh"), Time(NOW + 7 * 60_000)))))
  }
  @Test fun settingsNeedsCodeAndCloudOnly() = shoot("settings-needs-code-light.png") {
    SettingsPaired(
      listOf(
        office(direct = DirectLink.None, lastSync = LastSync.Ok(NOW - 3 * 3_600_000, Route.CLOUD)),
        home(DirectLink.None, addrs = emptyList(), lastSync = LastSync.Failed("連不上雲端，檢查網路後再試", LastSync.Ok(NOW - 26 * 3_600_000, Route.CLOUD))),
      ),
    )
  }
  @Test fun settingsUnpairConfirm() = shoot("settings-unpair-confirm-light.png") {
    val pcs = listOf(office(), home(DirectLink.None, addrs = emptyList()))
    SettingsPaired(pcs, confirmUnpair = pcs[1].key)
  }
  @Test fun settingsUnpairConfirmDark() = shoot("settings-unpair-confirm-dark.png", dark = true) {
    val pcs = listOf(office(), home(DirectLink.None, addrs = emptyList()))
    SettingsPaired(pcs, confirmUnpair = pcs[0].key)
  }

  @Test fun pairScanLight() = shoot("pair-scan-light.png") { PairPage(PairUi()) }
  @Test fun pairScanDark() = shoot("pair-scan-dark.png", dark = true) { PairPage(PairUi()) }
  @Test fun pairScanRefused() = shoot("pair-scan-refused-light.png") {
    PairPage(PairUi(scanError = "這個 QR 碼過期了。請在電腦上按「換一組」，再掃新的 QR 碼。"))
  }
  @Test fun pairCodeLight() = shoot("pair-code-light.png") { PairPage(PairUi(PairMode.CODE, digits = "4829")) }
  @Test fun pairCodeDark() = shoot("pair-code-dark.png", dark = true) { PairPage(PairUi(PairMode.CODE, digits = "4829")) }
  @Test fun pairCodeWrong() = shoot("pair-code-wrong-light.png") {
    PairPage(PairUi(PairMode.CODE, digits = "482917", codeError = "配對碼不對（再錯 4 次就作廢）。請對照電腦畫面再輸入一次。"))
  }
  @Test fun pairCodeSearching() = shoot("pair-code-searching-light.png") {
    PairPage(PairUi(PairMode.CODE, digits = "482917", notice = PAIR_SEARCHING, busy = true))
  }
  @Test fun pairDone() = shoot("pair-done-light.png") {
    PairPage(PairUi(paired = PairedSummary("辦公室電腦", "192.168.25.4:45790", direct = true, cloud = true)))
  }
  @Test fun pairDoneAwayFromTheComputer() = shoot("pair-done-pending-light.png") {
    PairPage(PairUi(paired = PairedSummary("辦公室電腦", "192.168.25.4:45790", direct = false, cloud = true)))
  }

  @Composable
  private fun Wall() = AppShell(Tab.WALL, {}) {
    WallScreen(visible, tags, null, emptySet(), WallStatus(visible.size), WallActions())
  }

  @Composable
  private fun Search() {
    val query = "下班"
    val base = MemeSearch.search(lib.all, query)
    SearchScreen(
      query, null, base, SearchCounts.of(base), tags, listOf("開會", "好喔", "貓"), SearchActions(), autoFocus = false,
    )
  }

  @Composable
  private fun Detail() {
    val m = lib.memes.first { it.useCount == 12 }
    DetailScreen(visible, m.id, ocrEnabled = true, actions = DetailActions(), nowMs = NOW)
  }

  @Composable
  private fun Recent(tab: RecentTab) = AppShell(Tab.RECENT, {}) { RecentScreen(lib.all, tab, NOW, RecentActions()) }

  @Composable
  private fun PairPage(ui: PairUi) = PairScreen(
    ui, PairActions(),
    camera = { m -> Box(m.background(Brush.verticalGradient(listOf(Color(0xFF3A4254), Color(0xFF1B1F29))))) },
    autoFocus = false,
  )

  private val bucket = CloudConfig("https://acct.r2.cloudflarestorage.com", "memes", "auto", "AKEXAMPLE0123456789", Secret("x"), Addressing.PATH)

  private fun office(
    direct: DirectLink = DirectLink.Paired(DeviceToken.parse("5a".repeat(32)), DeviceId.parse("01KC0PCPC000000000000000PC")),
    lastSync: LastSync? = LastSync.Ok(NOW - 2 * 60_000, Route.DIRECT),
  ) = PairedPc(PcKey("office"), "辦公室電腦", listOf("192.168.25.4:45790"), direct, bucket, true, 0, lastSync)

  private fun home(direct: DirectLink, addrs: List<String> = listOf("192.168.31.7:45790"), lastSync: LastSync? = null) =
    PairedPc(PcKey("home"), "家裡電腦", addrs, direct, bucket.copy(bucket = "home-memes"), addrs.isEmpty(), 0, lastSync)

  @Composable
  private fun SettingsPaired(pcs: List<PairedPc>, confirmUnpair: PcKey? = null) =
    AppShell(Tab.SETTINGS, {}) {
      SettingsScreen(
        SettingsData(CachePolicy.THUMBS_ONLY, ocrEnabled = true), StorageInfo(14_000_000, 72_000_000, 1_288_490_188L, 486), SettingsActions(),
        pcs = pcs.map { it.toPairInfo(NOW, TAIPEI) }, confirmUnpair = confirmUnpair,
      )
    }

  @Composable
  private fun Settings() = AppShell(Tab.SETTINGS, {}) {
    SettingsScreen(
      SettingsData(CachePolicy.THUMBS_ONLY, ocrEnabled = true), StorageInfo(14_000_000, 72_000_000, 1_288_490_188L, 486), SettingsActions(),
    )
  }

  private fun shoot(name: String, dark: Boolean = false, content: @Composable () -> Unit) {
    compose.setContent {
      MemeTheme(darkTheme = dark, dynamicColor = false) {
        CompositionLocalProvider(LocalBlobs provides lib.blobs, LocalImageRenderer provides BitmapRenderer) {
          Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) { content() }
        }
      }
    }
    compose.waitForIdle()
    captureScreenRoboImage(File(System.getProperty("meme.shots")!!, name).path)
  }
}
