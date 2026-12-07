package app.memelib.ui

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performScrollTo
import app.memelib.CachePolicy
import app.memelib.SettingsData
import app.memelib.update.Asset
import app.memelib.update.Offer
import app.memelib.update.UpdatePhase
import app.memelib.update.Version
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.captureScreenRoboImage
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/** 設定 › 關於 in each update state (recordRoborazziDebug writes them to out/m6a). */
@OptIn(ExperimentalRoborazziApi::class)
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w411dp-h891dp-xhdpi")
class UpdateScreenshotTest {
  @get:Rule val compose = createComposeRule()

  private val offer = Offer(
    Version.parse("0.2.0")!!, "2026-12-07", "複製 GIF 到 Discord 會動了。\n快速面板的搜尋快一倍。",
    Asset("meme-library-0.2.0.apk", "https://example.invalid/a.apk", 31_457_280, "0".repeat(64)),
  )

  @Test fun latest() = shoot("update-latest-light.png", UpdatePhase.Latest, "檢查更新")
  @Test fun available() = shoot("update-available-light.png", UpdatePhase.Available(offer), "下載並安裝")
  @Test fun availableDark() = shoot("update-available-dark.png", UpdatePhase.Available(offer), "下載並安裝", dark = true)
  @Test fun downloading() = shoot("update-downloading-light.png", UpdatePhase.Downloading(offer, 12_000_000), "梗圖庫 0.1.0")
  @Test fun ready() = shoot("update-ready-light.png", UpdatePhase.Ready(offer, File("x.apk")), "安裝")
  @Test fun readyDark() = shoot("update-ready-dark.png", UpdatePhase.Ready(offer, File("x.apk")), "安裝", dark = true)
  @Test fun failed() = shoot(
    "update-failed-light.png", UpdatePhase.Failed("下載的檔案跟清單上的 SHA-256 不同，已刪除", offer), "重新下載",
  )

  private fun shoot(name: String, phase: UpdatePhase, scrollTo: String, dark: Boolean = false) {
    compose.setContent {
      MemeTheme(darkTheme = dark, dynamicColor = false) {
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) { Page(phase) }
      }
    }
    compose.onNodeWithText(scrollTo).performScrollTo()
    compose.waitForIdle()
    captureScreenRoboImage(File(System.getProperty("meme.shots")!!, name).path)
  }

  @Composable
  private fun Page(phase: UpdatePhase) = AppShell(Tab.SETTINGS, {}) {
    SettingsScreen(
      SettingsData(CachePolicy.THUMBS_ONLY, ocrEnabled = true), StorageInfo(14_000_000, 72_000_000, 1_288_490_188L, 486), SettingsActions(),
      about = AboutInfo("0.1.0", phase),
    )
  }
}
