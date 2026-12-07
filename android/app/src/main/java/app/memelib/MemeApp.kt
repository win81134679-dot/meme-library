package app.memelib

import android.app.Application
import android.content.Context
import android.os.Build
import androidx.room.Room
import app.memelib.pair.AesGcmBox
import app.memelib.pair.PairingStore
import app.memelib.data.Blobs
import app.memelib.data.MemeDatabase
import app.memelib.data.MemeStore
import app.memelib.editor.FontBook
import app.memelib.ocr.MlKitOcrEngine
import app.memelib.ocr.OcrRunner
import app.memelib.share.Importer
import app.memelib.sync.AutoSync
import app.memelib.sync.PhoneSync
import app.memelib.sync.SyncOutcome
import app.memelib.update.Updater
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/** Everything the screens and the share Activity need, built once per process. */
class Graph(app: Application) {
  val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
  val blobs = Blobs(app.filesDir)
  val settings = Settings(app)
  /** The editor's faces, loaded on first use. */
  val fonts: FontBook by lazy { FontBook(app.assets) }
  private val db = Room.databaseBuilder(app, MemeDatabase::class.java, "library.db").build()
  val store: Deferred<MemeStore> = scope.async { MemeStore.open(db) }
  val pairing = PairingStore(app.getSharedPreferences("memelib_pair", Context.MODE_PRIVATE), AesGcmBox.keystore())
  val sync = PhoneSync(
    store = { store.await() }, blobs = blobs, pairing = pairing, deviceName = Build.MODEL,
    fetchAllOriginals = { settings.data.value.cachePolicy == CachePolicy.ALL },
  )
  val updater = Updater.create(app, scope)
  private val ocrLock = Mutex()
  private val ocrEngine = MlKitOcrEngine()

  /** Rounds with every paired computer after each change made here, on opening the app, and every 15 s while it is open. */
  val autoSync = AutoSync(scope, round = {
    val outcomes = sync.syncAll().values
    if (outcomes.any { (it is SyncOutcome.Direct && it.report.pulledNew > 0) || (it is SyncOutcome.Cloud && it.pulled.applied > 0) }) {
      scheduleOcr()
    }
    outcomes.any { it is SyncOutcome.Direct }
  })

  init {
    scope.launch { store.await().recorded.drop(1).collect { autoSync.localChanged() } }
  }

  suspend fun importer() = Importer(store.await(), blobs)

  /** Background OCR over pictures that have not been read yet; a second request while one is running just waits its turn. */
  fun scheduleOcr() {
    scope.launch {
      if (!settings.data.value.ocrEnabled) return@launch
      ocrLock.withLock { OcrRunner(store.await(), blobs, ocrEngine).runPending() }
    }
  }
}

class MemeApp : Application() {
  lateinit var graph: Graph
    private set

  override fun onCreate() {
    super.onCreate()
    graph = Graph(this)
    graph.scheduleOcr()
  }
}
