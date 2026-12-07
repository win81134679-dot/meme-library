package app.memelib.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.material3.Icon
import androidx.compose.ui.unit.dp
import app.memelib.Graph
import app.memelib.cloud.CloudError
import app.memelib.R
import app.memelib.data.MemeStore
import app.memelib.editor.EditorDeps
import app.memelib.editor.EditorRoute
import app.memelib.editor.EditorSaver
import app.memelib.editor.EditorState
import app.memelib.editor.Renderer
import app.memelib.share.Importer
import app.memelib.model.Filter
import app.memelib.model.Meme
import app.memelib.model.MemeId
import app.memelib.model.MemeSearch
import app.memelib.model.Op
import app.memelib.model.TagId
import app.memelib.model.Time
import app.memelib.pair.DirectLink
import app.memelib.pair.LastSync
import app.memelib.sync.SyncOutcome
import app.memelib.update.InstallStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

enum class Tab(val label: String, val icon: Int) {
  WALL("圖牆", R.drawable.ic_grid),
  RECENT("最近", R.drawable.ic_history),
  SETTINGS("設定", R.drawable.ic_settings),
}

/** What the screens ask the platform for; the Activity owns the intents. */
class Host(
  val pickImages: () -> Unit,
  val share: (List<Meme>) -> Unit,
  val copy: (Meme) -> Unit,
  val copyLink: (String) -> Unit = {},
  val toast: (String) -> Unit = {},
  /** Puts freshly drawn PNG bytes on the clipboard (the editor's "複製": nothing is added to the library). */
  val copyImage: (ByteArray) -> Unit = {},
  /** Copies the originals into the phone's gallery. */
  val saveToGallery: suspend (List<Meme>) -> Unit = {},
  /** Asks for the notification permission (Android 13+) so the update notification can show. */
  val requestNotifications: () -> Unit = {},
)

/** A request from outside the app (a notification, the share sheet) to show one picture, optionally straight in the editor. */
data class OpenRequest(val id: String, val edit: Boolean = false)

@Composable
fun AppShell(tab: Tab, onTab: (Tab) -> Unit, snackbar: SnackbarHostState = remember { SnackbarHostState() }, bar: Boolean = true, content: @Composable () -> Unit) {
  Scaffold(
    snackbarHost = { SnackbarHost(snackbar) },
    bottomBar = {
      if (bar) {
        NavigationBar {
          Tab.entries.forEach { t ->
            NavigationBarItem(
              selected = tab == t, onClick = { onTab(t) },
              icon = { Icon(painterResource(t.icon), null) }, label = { Text(t.label) },
            )
          }
        }
      }
    },
  ) { padding -> Box(Modifier.padding(padding).fillMaxSize()) { content() } }
}

@Composable
fun MemeRoot(
  graph: Graph, host: Host, openRequest: OpenRequest?, onOpenHandled: () -> Unit,
  openSettings: Boolean = false, onSettingsOpened: () -> Unit = {},
) {
  val store by produceState<MemeStore?>(null) { value = graph.store.await() }
  val s = store ?: return Box(Modifier.fillMaxSize())
  RootContent(s, graph, host, openRequest, onOpenHandled, openSettings, onSettingsOpened)
}

@Composable
private fun RootContent(
  store: MemeStore, graph: Graph, host: Host, openRequest: OpenRequest?, onOpenHandled: () -> Unit,
  openSettings: Boolean, onSettingsOpened: () -> Unit,
) {
  val memes by store.memes.collectAsState()
  val settings by graph.settings.data.collectAsState()
  val pcs by graph.pairing.state.collectAsState()
  val syncing by graph.sync.running.collectAsState()
  val cloudUsable = pcs.any { it.cloudUsable }
  val scope = rememberCoroutineScope()
  val snackbar = remember { SnackbarHostState() }

  var tab by rememberSaveable { mutableStateOf(Tab.WALL) }
  var searching by rememberSaveable { mutableStateOf(false) }
  var query by rememberSaveable { mutableStateOf("") }
  var detailId by rememberSaveable { mutableStateOf<String?>(null) }
  var detailList by rememberSaveable { mutableStateOf<List<String>>(emptyList()) }
  /** One picture opens the editor on it; several open it on a collage of them ("拼成一張"). */
  var editIds by rememberSaveable { mutableStateOf<List<String>>(emptyList()) }
  var pairing by rememberSaveable { mutableStateOf<PairMode?>(null) }
  var recentTab by rememberSaveable { mutableStateOf(RecentTab.USED) }
  var filter by remember { mutableStateOf<Filter?>(null) }
  var selection by remember { mutableStateOf<Set<MemeId>>(emptySet()) }
  var tagTargets by remember { mutableStateOf<List<MemeId>?>(null) }
  val update by graph.updater.phase.collectAsState()
  LaunchedEffect(openSettings) {
    if (openSettings) {
      tab = Tab.SETTINGS
      onSettingsOpened()
    }
  }

  val visible = remember(memes) { memes.filter { !it.trashed } }
  val remote by produceState(emptySet<MemeId>(), visible, syncing, pcs.isEmpty()) {
    value = if (pcs.isEmpty()) emptySet() else withContext(Dispatchers.IO) { visible.filter { !graph.blobs.original(it).isFile }.map { it.id }.toSet() }
  }
  val offline = pcs.isNotEmpty() && pcs.all { (it.lastSync as? LastSync.Failed)?.unreachable == true }
  val pairedName = pcs.maxByOrNull { it.lastSyncAtMs ?: -1 }?.name?.let { if (pcs.size > 1) "$it 等 ${pcs.size} 台電腦" else it }
  val tags = remember(memes) { MemeSearch.tagCounts(memes) }
  val nowMs = System.currentTimeMillis()

  fun open(m: Meme, from: List<Meme>) {
    detailList = from.map { it.id.value }
    detailId = m.id.value
  }

  fun record(op: Op) {
    scope.launch { store.record(op) }
  }

  fun delete(list: List<Meme>) {
    scope.launch {
      list.forEach { store.record(Op.Delete(it.id)) }
      val r = snackbar.showSnackbar(
        if (list.size == 1) "已放進回收區" else "已把 ${list.size} 張放進回收區", actionLabel = "復原", withDismissAction = true,
      )
      if (r == SnackbarResult.ActionPerformed) list.forEach { store.record(Op.Restore(it.id)) }
    }
  }

  /** A picture whose original is not on the phone is downloaded first (computer, else cloud), so the receiving app gets the original bytes. */
  suspend fun withOriginals(list: List<Meme>) {
    val canFetch = cloudUsable || pcs.any { it.direct is DirectLink.Paired }
    if (!canFetch || list.all { graph.blobs.original(it).isFile }) return
    host.toast("下載原圖…")
    val failed = graph.sync.ensureOriginals(list)
    if (failed.isNotEmpty()) host.toast("有 ${failed.size} 張原圖還拿不到：電腦連不到，雲端上也還沒有")
  }

  /** The editor works on the original, so a picture still on the computer is fetched first. */
  suspend fun startEditing(m: Meme) {
    withOriginals(listOf(m))
    if (graph.blobs.original(m).isFile) editIds = listOf(m.id.value) else host.toast("這張的原圖還不在手機上：連上電腦或雲端後再編輯")
  }

  suspend fun startCollage(list: List<Meme>) {
    val picked = list.take(4)
    withOriginals(picked)
    val ready = picked.filter { graph.blobs.original(it).isFile }
    when {
      ready.isEmpty() -> host.toast("選的圖原圖都還不在手機上：連上電腦或雲端後再拼")
      else -> {
        if (list.size > 4) host.toast("拼圖最多 4 格，用了前 4 張")
        else if (ready.size < picked.size) host.toast("有 ${picked.size - ready.size} 張原圖拿不到，先拼其他的")
        editIds = ready.map { it.id.value }
      }
    }
  }

  LaunchedEffect(openRequest) {
    if (openRequest != null) {
      MemeId.parse(openRequest.id).let { id ->
        store.find(id)?.let { m ->
          detailList = listOf(id.value)
          detailId = id.value
          searching = false
          if (openRequest.edit) startEditing(m)
        }
      }
      onOpenHandled()
    }
  }

  fun shareOut(list: List<Meme>) {
    scope.launch {
      withOriginals(list)
      host.share(list)
      list.forEach { record(Op.Used(it.id, Time(System.currentTimeMillis()))) }
    }
  }

  fun copyLink(m: Meme) {
    scope.launch {
      try {
        host.copyLink(graph.sync.shareLink(m))
        host.toast("已複製分享連結，7 天內有效")
      } catch (_: CloudError.NotInCloud) {
        host.toast("這張還沒放上雲端：電腦收進圖庫並同步後才有連結")
      } catch (e: CloudError) {
        host.toast(e.userMessage())
      }
    }
  }

  BackHandler(selection.isNotEmpty()) { selection = emptySet() }
  BackHandler(detailId != null) { detailId = null }
  BackHandler(pairing != null) { pairing = null }
  BackHandler(searching && detailId == null) { searching = false; query = ""; filter = null }

  val editing = remember(editIds, memes) { editIds.mapNotNull { id -> memes.firstOrNull { it.id.value == id } } }
  when {
    editing.isNotEmpty() -> {
      val start = remember(editIds) {
        if (editing.size == 1) EditorSaver.start(editing[0], store::find) { graph.blobs.original(it).isFile } else EditorState.collage(editing.map { it.id })
      }
      val renderer = remember { Renderer(graph.fonts) { id -> store.find(id)?.let { graph.blobs.original(it) }?.takeIf { it.isFile }?.readBytes() } }
      val deps = EditorDeps(
        fonts = graph.fonts,
        renderer = renderer,
        saver = remember(renderer) { EditorSaver(store, Importer(store, graph.blobs), renderer) },
        library = visible,
        lookup = store::find,
        ensureOriginal = { m -> withOriginals(listOf(m)); graph.blobs.original(m).isFile },
        copy = { bytes -> host.copyImage(bytes) },
        toast = host.toast,
        allTags = tags.map { it.first },
      )
      EditorRoute(
        start, deps,
        onClose = { editIds = emptyList() },
        onSaved = { m, share ->
          editIds = emptyList()
          detailList = listOf(m.id.value)
          detailId = m.id.value
          graph.scheduleOcr()
          if (share) shareOut(listOf(m)) else host.toast("已另存成新的一張，原圖沒有改")
          if (pcs.isNotEmpty()) scope.launch { graph.sync.syncAll() }
        },
      )
    }
    pairing != null -> PairFlow(graph, pairing!!) { pairing = null }
    detailId != null -> {
      val list = remember(detailList, memes) {
        val byId = memes.associateBy { it.id.value }
        detailList.mapNotNull { byId[it] }
      }
      if (list.none { it.id.value == detailId }) {
        detailId = null
      } else {
        DetailScreen(
          memes = list, startId = MemeId.parse(detailId!!), ocrEnabled = settings.ocrEnabled, nowMs = nowMs, cloudAvailable = cloudUsable,
          actions = DetailActions(
            onBack = { detailId = null },
            onFavorite = { m, on -> record(Op.SetFavorite(m.id, on)) },
            onShare = { shareOut(listOf(it)) },
            onEdit = { m -> scope.launch { startEditing(m) } },
            onCopy = { m -> scope.launch { withOriginals(listOf(m)); host.copy(m); record(Op.Used(m.id, Time(System.currentTimeMillis()))) } },
            onShareLink = ::copyLink,
            onDelete = { m -> detailId = null; delete(listOf(m)) },
            onRestore = { m -> record(Op.Restore(m.id)) },
            onAddTag = { m -> tagTargets = listOf(m.id) },
            onRemoveTag = { m, t -> record(Op.TagRemove(m.id, t)) },
            onNote = { m, text -> record(Op.SetNote(m.id, text)) },
            onPage = { detailId = it.value },
          ),
        )
      }
    }
    searching -> {
      val base = remember(visible, query) { MemeSearch.search(visible, query, null) }
      val hits = remember(visible, query, filter) { MemeSearch.search(visible, query, filter) }
      SearchScreen(
        query = query, filter = filter, hits = hits, counts = SearchCounts.of(base), tags = tags, recent = settings.recentSearches,
        actions = SearchActions(
          onQuery = { query = it },
          onFilter = { filter = it },
          onBack = { searching = false; query = ""; filter = null },
          onOpen = { m -> graph.settings.rememberSearch(query); open(m, hits.map { it.meme }) },
          onSubmit = { graph.settings.rememberSearch(it) },
          onClearRecent = { graph.settings.clearSearches() },
        ),
      )
    }
    else -> AppShell(tab, { tab = it; selection = emptySet() }, snackbar) {
      when (tab) {
        Tab.WALL -> {
          val shown = remember(visible, filter) { visible.filter { filter?.accepts(it) ?: true } }
          WallScreen(
            memes = shown, tags = tags, filter = filter, selection = selection, status = WallStatus(visible.size, pairedName, remote, offline),
            actions = WallActions(
              onSearch = { searching = true },
              onStatusClick = { tab = Tab.SETTINGS },
              onFilter = { filter = it },
              onOpen = { m ->
                if (offline && m.id in remote) {
                  scope.launch { snackbar.showSnackbar("這張的原圖還在電腦上，連上電腦後再點一次就會下載", actionLabel = "知道了") }
                } else {
                  open(m, shown)
                }
              },
              onToggleSelect = { m -> selection = if (m.id in selection) selection - m.id else selection + m.id },
              onClearSelection = { selection = emptySet() },
              onAdd = host.pickImages,
              onShareSelected = { shareOut(shown.filter { it.id in selection }); selection = emptySet() },
              onTagSelected = { tagTargets = selection.toList() },
              onFavoriteSelected = { selection.forEach { record(Op.SetFavorite(it, true)) }; selection = emptySet() },
              onCollageSelected = {
                val list = shown.filter { it.id in selection }
                selection = emptySet()
                scope.launch { startCollage(list) }
              },
              onSaveSelected = {
                val list = shown.filter { it.id in selection }
                selection = emptySet()
                scope.launch { withOriginals(list); host.saveToGallery(list) }
              },
              onDeleteSelected = { delete(shown.filter { it.id in selection }); selection = emptySet() },
            ),
          )
        }
        Tab.RECENT -> RecentScreen(
          memes, recentTab, nowMs,
          RecentActions(
            onTab = { recentTab = it },
            onOpen = { m -> open(m, listOf(m)) },
            onShare = { shareOut(listOf(it)) },
            onRestore = { record(Op.Restore(it.id)) },
          ),
        )
        Tab.SETTINGS -> {
          val storage by produceState(StorageInfo(0, 0, 0, 0), visible) {
            value = withContext(Dispatchers.IO) {
              StorageInfo(graph.blobs.thumbsSize(), graph.blobs.originalsSize(), visible.sumOf { it.facts.bytes }, visible.size)
            }
          }
          SettingsScreen(
            settings, storage,
            SettingsActions(
              onCachePolicy = graph.settings::setCachePolicy,
              onOcr = { on -> graph.settings.setOcrEnabled(on); if (on) graph.scheduleOcr() },
              onTheme = graph.settings::setTheme,
              onPair = { pairing = PairMode.SCAN },
              onPairCode = { pairing = PairMode.CODE },
              onSync = { key -> scope.launch { graph.sync.syncOne(key).also { if (it is SyncOutcome.Cloud || it is SyncOutcome.Direct) graph.scheduleOcr() } } },
              onCloudEnabled = graph.pairing::setCloudEnabled,
              onUnpair = { key ->
                scope.launch {
                  val name = graph.pairing.find(key)?.name
                  if (graph.sync.forget(key) && name != null) host.toast("已解除和「$name」的配對，手機上的圖都留著")
                }
              },
            ),
            pcs = pcs.map { it.toPairInfo(nowMs) },
            syncing = syncing,
            about = AboutInfo(graph.updater.current.toString(), update),
            updateActions = UpdateActions(
              onCheck = { host.requestNotifications(); graph.updater.check(manual = true) },
              onDownload = { graph.updater.download() },
              onInstall = {
                if (graph.updater.install() == InstallStart.NEEDS_PERMISSION) {
                  host.toast("請允許「梗圖庫」安裝不明應用程式，回來再按一次「安裝」")
                }
              },
            ),
          )
        }
      }
    }
  }

  tagTargets?.let { ids ->
    TagDialog(
      subtitle = if (ids.size == 1) "替這張圖加一個標籤" else "替選的 ${ids.size} 張圖加一個標籤",
      suggestions = tags.map { it.first },
      onConfirm = { t: TagId ->
        ids.forEach { record(Op.TagAdd(it, t)) }
        tagTargets = null
        selection = emptySet()
      },
      onDismiss = { tagTargets = null },
    )
  }
}
