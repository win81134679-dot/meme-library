package app.memelib.update

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import app.memelib.MainActivity
import app.memelib.R
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

/** Where the update flow stands, as the settings page shows it. */
sealed interface UpdatePhase {
  data object Idle : UpdatePhase
  data object Checking : UpdatePhase
  data object Latest : UpdatePhase
  data class Available(val offer: Offer) : UpdatePhase
  data class ManualOnly(val version: Version) : UpdatePhase
  data class Downloading(val offer: Offer, val received: Long) : UpdatePhase
  data class Ready(val offer: Offer, val file: File) : UpdatePhase
  /** [offer] is kept after a failed download or install so the button can retry; a failed check has none. */
  data class Failed(val message: String, val offer: Offer?) : UpdatePhase
}

/** What happened when the APK was handed over. */
enum class InstallStart { STARTED, NEEDS_PERMISSION }

/** Hands a downloaded APK to the system installer. Tests swap it for one that only records. */
fun interface ApkInstaller {
  fun install(apk: File): InstallStart
}

/**
 * The system installer through a FileProvider URI. Without "install unknown apps" for this app it opens that settings
 * page instead; the user comes back and presses 安裝 again. The APK must be signed with signing/meme-release.jks to
 * replace the installed app.
 */
class SystemApkInstaller(
  private val context: Context,
  private val contentUri: (File) -> Uri = { FileProvider.getUriForFile(context, "${context.packageName}.files", it) },
) : ApkInstaller {
  override fun install(apk: File): InstallStart {
    if (!context.packageManager.canRequestPackageInstalls()) {
      context.startActivity(
        Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${context.packageName}"))
          .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
      )
      return InstallStart.NEEDS_PERMISSION
    }
    val uri = contentUri(apk)
    context.startActivity(
      Intent(Intent.ACTION_VIEW).setDataAndType(uri, APK_MIME)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK),
    )
    return InstallStart.STARTED
  }

  companion object {
    const val APK_MIME = "application/vnd.android.package-archive"
  }
}

/** The "new version" notification, with the monochrome small icon from tools/make_icon.py. Silent without permission. */
class UpdateNotifier(private val context: Context) {
  fun newVersion(version: Version) {
    if (Build.VERSION.SDK_INT >= 33 &&
      ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
    ) {
      return
    }
    val nm = context.getSystemService(NotificationManager::class.java)
    nm.createNotificationChannel(NotificationChannel(CHANNEL, "梗圖庫更新", NotificationManager.IMPORTANCE_DEFAULT))
    val open = PendingIntent.getActivity(
      context, 0,
      Intent(context, MainActivity::class.java).putExtra(MainActivity.EXTRA_SETTINGS, true).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )
    val n = NotificationCompat.Builder(context, CHANNEL)
      .setSmallIcon(R.drawable.ic_stat_memelib)
      .setContentTitle("梗圖庫有新版")
      .setContentText("$version 可以更新了；到「設定 › 關於」下載並安裝")
      .setContentIntent(open)
      .setAutoCancel(true)
      .build()
    NotificationManagerCompat.from(context).notify(NOTIFICATION_ID, n)
  }

  companion object {
    const val CHANNEL = "updates"
    const val NOTIFICATION_ID = 7001
  }
}

/**
 * The state machine behind 設定 › 關於: once-a-day automatic checks that only notify, a download the user starts,
 * and an install the user confirms. Automatic checks that cannot reach GitHub say nothing.
 */
class Updater(
  private val client: UpdateClient,
  val current: Version,
  private val dir: File,
  private val prefs: SharedPreferences,
  private val installer: ApkInstaller,
  private val notify: (Version) -> Unit,
  private val scope: CoroutineScope,
  private val clock: () -> Long = System::currentTimeMillis,
) {
  private val _phase = MutableStateFlow<UpdatePhase>(UpdatePhase.Idle)
  val phase: StateFlow<UpdatePhase> get() = _phase
  private var job: Job? = null

  val lastCheckMs: Long? get() = prefs.getLong(LAST_CHECK, -1).takeIf { it >= 0 }

  /** On start and on every resume; does nothing unless the last automatic check was on another day. */
  fun autoCheck(): Job? {
    val now = clock()
    if (!Updates.due(lastCheckMs, now) || job?.isActive == true) return null
    // Recorded before the request: an offline morning counts as checked, tomorrow tries again.
    prefs.edit().putLong(LAST_CHECK, now).apply()
    return check(manual = false)
  }

  fun check(manual: Boolean): Job? {
    if (job?.isActive == true) return null
    val before = _phase.value
    _phase.value = UpdatePhase.Checking
    return scope.launch {
      val result = runCatching { withContext(Dispatchers.IO) { Updates.judge(client.fetch(), current) } }
      _phase.value = result.fold(
        onSuccess = { verdict ->
          when (verdict) {
            Verdict.UpToDate -> UpdatePhase.Latest.also { clearDownloads(keep = null) }
            is Verdict.Available -> UpdatePhase.Available(verdict.offer).also { if (!manual) notify(verdict.offer.version) }
            is Verdict.ManualOnly -> UpdatePhase.ManualOnly(verdict.version).also { if (!manual) notify(verdict.version) }
          }
        },
        onFailure = { e -> if (manual) UpdatePhase.Failed(e.message ?: "檢查失敗", null) else before },
      )
    }.also { job = it }
  }

  fun download(): Job? {
    val offer = when (val p = _phase.value) {
      is UpdatePhase.Available -> p.offer
      is UpdatePhase.Failed -> p.offer ?: return null
      else -> return null
    }
    if (job?.isActive == true) return null
    _phase.value = UpdatePhase.Downloading(offer, 0)
    return scope.launch {
      val result = runCatching {
        withContext(Dispatchers.IO) {
          clearDownloads(keep = offer.asset.name)
          client.download(offer.asset, dir) { n -> _phase.value = UpdatePhase.Downloading(offer, n) }
        }
      }
      _phase.value = result.fold(
        onSuccess = { UpdatePhase.Ready(offer, it) },
        onFailure = { UpdatePhase.Failed(it.message ?: "下載失敗", offer) },
      )
    }.also { job = it }
  }

  /** Re-checks the file (it sat in storage since the download), then hands it to the system installer. */
  fun install(): InstallStart? {
    val ready = _phase.value as? UpdatePhase.Ready ?: return null
    try {
      Updates.checkFile(ready.file, ready.offer.asset)
    } catch (e: UpdateException) {
      ready.file.delete()
      _phase.value = UpdatePhase.Failed("${e.message}；請重新下載", ready.offer)
      return null
    }
    return installer.install(ready.file)
  }

  private fun clearDownloads(keep: String?) {
    dir.listFiles()?.filter { it.name != keep }?.forEach { it.delete() }
  }

  companion object {
    private const val LAST_CHECK = "last_update_check"

    fun create(context: Context, scope: CoroutineScope): Updater {
      val versionName = context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty()
      return Updater(
        client = UpdateClient(),
        current = Version.parse(versionName) ?: Version(0, 0, 0),
        dir = File(context.cacheDir, "updates"),
        prefs = context.getSharedPreferences("memelib_update", Context.MODE_PRIVATE),
        installer = SystemApkInstaller(context),
        notify = UpdateNotifier(context)::newVersion,
        scope = scope,
      )
    }
  }
}
