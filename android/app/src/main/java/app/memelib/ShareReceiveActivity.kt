package app.memelib

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.core.content.IntentCompat
import androidx.lifecycle.lifecycleScope
import app.memelib.model.MemeId
import app.memelib.model.MemeSearch
import app.memelib.model.Op
import app.memelib.model.Source
import app.memelib.model.TagId
import app.memelib.share.ImportResult
import app.memelib.ui.DuplicateSheet
import app.memelib.ui.LocalBlobs
import app.memelib.ui.MemeTheme
import app.memelib.ui.Received
import app.memelib.ui.ReceivedSheet
import app.memelib.ui.TagDialog
import kotlinx.coroutines.launch

/**
 * Target of "share to 梗圖庫". The shared content URIs are only readable while this Activity is alive, so every picture is
 * copied into the library first; the sheet then stays until the user closes it (the mock-up's choice over a timer).
 */
class ShareReceiveActivity : ComponentActivity() {
  private sealed interface Outcome {
    data object Working : Outcome
    data class Done(val added: List<MemeId>, val duplicates: List<MemeId>, val restored: Int, val failed: Int) : Outcome
  }

  private var outcome by mutableStateOf<Outcome>(Outcome.Working)

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    enableEdgeToEdge()
    val graph = (application as MemeApp).graph
    val uris = sharedUris(intent)
    val from = senderName()
    lifecycleScope.launch {
      val importer = graph.importer()
      val results = uris.map { importer.importUri(contentResolver, it, Source.ShareSheet(from)) }
      graph.scheduleOcr()
      outcome = Outcome.Done(
        added = results.mapNotNull { (it as? ImportResult.Added)?.meme?.id ?: (it as? ImportResult.Restored)?.meme?.id },
        duplicates = results.mapNotNull { (it as? ImportResult.Duplicate)?.existing?.id },
        restored = results.count { it is ImportResult.Restored },
        failed = results.count { it is ImportResult.Rejected },
      )
      if (results.isNotEmpty() && results.all { it is ImportResult.Rejected }) finish()
    }
    setContent {
      val settings by graph.settings.data.collectAsState()
      val store by androidx.compose.runtime.produceState<app.memelib.data.MemeStore?>(null) { value = graph.store.await() }
      val dark = when (settings.theme) {
        ThemeMode.SYSTEM -> isSystemInDarkTheme()
        ThemeMode.LIGHT -> false
        ThemeMode.DARK -> true
      }
      MemeTheme(darkTheme = dark) {
        CompositionLocalProvider(LocalBlobs provides graph.blobs) {
          val s = store
          val o = outcome
          if (s != null && o is Outcome.Done) {
            val memes by s.memes.collectAsState()
            val byId = remember(memes) { memes.associateBy { it.id } }
            var tagDialog by remember { mutableStateOf(false) }
            val added = o.added.mapNotNull { byId[it] }
            val dup = o.duplicates.firstNotNullOfOrNull { byId[it] }
            if (added.isEmpty() && dup != null) {
              DuplicateSheet(dup, onView = { openInApp(dup.id) }, onOk = ::finish)
            } else if (added.isNotEmpty()) {
              val tags = MemeSearch.tagCounts(memes).map { it.first }
              ReceivedSheet(
                Received(added, alreadyThere = o.duplicates.size, restored = o.restored, failed = o.failed),
                ocrEnabled = settings.ocrEnabled,
                suggestions = tags,
                onToggleTag = { t, on -> lifecycleScope.launch { added.forEach { s.record(if (on) Op.TagAdd(it.id, t) else Op.TagRemove(it.id, t)) } } },
                onNewTag = { tagDialog = true },
                onDone = ::finish,
                onView = { openInApp(added.first().id) },
                onEdit = { openInApp(added.first().id, edit = true) },
              )
              if (tagDialog) {
                TagDialog(
                  subtitle = "替剛收進來的圖加一個標籤", suggestions = tags,
                  onConfirm = { t: TagId -> lifecycleScope.launch { added.forEach { s.record(Op.TagAdd(it.id, t)) } }; tagDialog = false },
                  onDismiss = { tagDialog = false },
                )
              }
            }
          }
        }
      }
    }
  }

  private fun openInApp(id: MemeId, edit: Boolean = false) {
    startActivity(
      Intent(this, MainActivity::class.java).putExtra(MainActivity.EXTRA_OPEN, id.value).putExtra(MainActivity.EXTRA_EDIT, edit)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP),
    )
    finish()
  }

  private fun sharedUris(intent: Intent): List<Uri> {
    val fromExtra = when (intent.action) {
      Intent.ACTION_SEND -> listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
      Intent.ACTION_SEND_MULTIPLE -> IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
      else -> emptyList()
    }
    if (fromExtra.isNotEmpty()) return fromExtra
    val clip = intent.clipData ?: return emptyList()
    return (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
  }

  /** The sharing app's label, from the referrer (`android-app://<package>`), when the sender provided one. */
  private fun senderName(): String = try {
    val pkg = referrer?.takeIf { it.scheme == "android-app" }?.host
    if (pkg == null) "" else packageManager.getApplicationLabel(packageManager.getApplicationInfo(pkg, 0)).toString()
  } catch (_: Exception) {
    ""
  }
}
