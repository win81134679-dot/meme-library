package app.memelib

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.OpenableColumns
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.lifecycleScope
import app.memelib.model.Source
import app.memelib.share.ImportResult
import app.memelib.share.ShareOut
import app.memelib.ui.Host
import app.memelib.ui.LocalBlobs
import app.memelib.ui.MemeRoot
import app.memelib.ui.MemeTheme
import app.memelib.ui.OpenRequest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class MainActivity : ComponentActivity() {
  private var openRequest by mutableStateOf<OpenRequest?>(null)
  private var openSettings by mutableStateOf(false)

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    enableEdgeToEdge()
    val graph = (application as MemeApp).graph
    openRequest = request(intent)
    openSettings = intent.getBooleanExtra(EXTRA_SETTINGS, false)
    val out = ShareOut(this, graph.blobs)
    setContent {
      val settings by graph.settings.data.collectAsState()
      val picker = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia()) { uris -> importPicked(graph, uris) }
      val notificationPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}
      val host = Host(
        pickImages = { picker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) },
        share = { list ->
          val intent = out.chooser(list)
          if (intent == null) toast("這張還沒下載到手機") else startActivity(intent)
        },
        copy = { m -> toast(if (out.copy(m)) "已複製，可以直接貼上" else "這張還沒下載到手機") },
        copyLink = { url ->
          getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("梗圖分享連結", url))
        },
        toast = ::toast,
        copyImage = { bytes -> toast(if (out.copyBytes(bytes)) "已複製，可以直接貼上" else "複製失敗") },
        saveToGallery = { list ->
          val saved = withContext(Dispatchers.IO) { out.saveToGallery(list) }
          toast(if (saved == list.size) "已存 $saved 張到相簿的「梗圖庫」" else "存了 $saved 張，${list.size - saved} 張原圖還不在手機上")
        },
        requestNotifications = {
          if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
          }
        },
      )
      val dark = when (settings.theme) {
        ThemeMode.SYSTEM -> isSystemInDarkTheme()
        ThemeMode.LIGHT -> false
        ThemeMode.DARK -> true
      }
      MemeTheme(darkTheme = dark) {
        CompositionLocalProvider(LocalBlobs provides graph.blobs) {
          Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
            MemeRoot(graph, host, openRequest, { openRequest = null }, openSettings) { openSettings = false }
          }
        }
      }
    }
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    request(intent)?.let { openRequest = it }
    if (intent.getBooleanExtra(EXTRA_SETTINGS, false)) openSettings = true
  }

  override fun onResume() {
    super.onResume()
    (application as MemeApp).graph.updater.autoCheck()
  }

  override fun onStart() {
    super.onStart()
    (application as MemeApp).graph.autoSync.foreground(true)
  }

  override fun onStop() {
    (application as MemeApp).graph.autoSync.foreground(false)
    super.onStop()
  }

  private fun request(intent: Intent): OpenRequest? =
    intent.getStringExtra(EXTRA_OPEN)?.let { OpenRequest(it, intent.getBooleanExtra(EXTRA_EDIT, false)) }

  /** Photo-picker URIs are only readable now, so each is copied into the library before this returns control. */
  private fun importPicked(graph: Graph, uris: List<Uri>) {
    if (uris.isEmpty()) return
    lifecycleScope.launch {
      val importer = graph.importer()
      val results = uris.map { importer.importUri(contentResolver, it, Source.File(displayName(it))) }
      graph.scheduleOcr()
      val added = results.count { it is ImportResult.Added || it is ImportResult.Restored }
      val dup = results.count { it is ImportResult.Duplicate }
      val bad = results.count { it is ImportResult.Rejected }
      toast(
        buildList {
          add("收進 $added 張")
          if (dup > 0) add("$dup 張原本就在")
          if (bad > 0) add("$bad 張讀不了")
        }.joinToString("，"),
      )
    }
  }

  private fun displayName(uri: Uri): String =
    contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
      if (c.moveToFirst()) c.getString(0) else null
    } ?: ""

  private fun toast(text: String) = Toast.makeText(this, text, Toast.LENGTH_SHORT).show()

  companion object {
    const val EXTRA_OPEN = "app.memelib.OPEN_MEME"
    const val EXTRA_EDIT = "app.memelib.EDIT_MEME"
    /** The update notification opens 設定 (where 關於 shows the new version). */
    const val EXTRA_SETTINGS = "app.memelib.OPEN_SETTINGS"
  }
}
