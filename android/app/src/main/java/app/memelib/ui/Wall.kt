package app.memelib.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.staggeredgrid.LazyVerticalStaggeredGrid
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridCells
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridItemSpan
import androidx.compose.foundation.lazy.staggeredgrid.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import app.memelib.R
import app.memelib.model.Filter
import app.memelib.model.Meme
import app.memelib.model.MemeId
import app.memelib.model.TagId

/**
 * What the wall shows above the grid: how many pictures and which computer it syncs with. [remote] are the pictures whose
 * original is still on the computer; [offline] means no computer and no cloud could be reached on the latest rounds.
 */
data class WallStatus(
  val count: Int,
  val pairedName: String? = null,
  val remote: Set<MemeId> = emptySet(),
  val offline: Boolean = false,
)

class WallActions(
  val onSearch: () -> Unit = {},
  val onStatusClick: () -> Unit = {},
  val onFilter: (Filter?) -> Unit = {},
  val onOpen: (Meme) -> Unit = {},
  val onToggleSelect: (Meme) -> Unit = {},
  val onClearSelection: () -> Unit = {},
  val onAdd: () -> Unit = {},
  val onShareSelected: () -> Unit = {},
  val onTagSelected: () -> Unit = {},
  val onFavoriteSelected: () -> Unit = {},
  val onCollageSelected: () -> Unit = {},
  val onSaveSelected: () -> Unit = {},
  val onDeleteSelected: () -> Unit = {},
)

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun WallScreen(
  memes: List<Meme>,
  tags: List<Pair<TagId, Int>>,
  filter: Filter?,
  selection: Set<MemeId>,
  status: WallStatus,
  actions: WallActions,
  modifier: Modifier = Modifier,
  /** Opens with the selection's ⋮ menu already showing (screenshots). */
  selectionMenuOpen: Boolean = false,
) {
  val selecting = selection.isNotEmpty()
  Box(modifier.fillMaxSize()) {
    Column(Modifier.fillMaxSize()) {
      if (selecting) SelectionBar(selection.size, actions, selectionMenuOpen) else SearchPill(status, actions)
      if (!selecting && status.offline) OfflineBanner(status)
      if (!selecting) FilterRow(tags, filter, actions.onFilter)
      if (!selecting && !status.offline) StatusLine(status)
      if (memes.isEmpty()) {
        if (filter != null) {
          EmptyState("沒有符合的圖", action = "清除篩選", onAction = { actions.onFilter(null) })
        } else {
          EmptyState("還沒有梗圖", "按右下角的「收圖」，或在別的 App 長按圖片分享到「梗圖庫」。")
        }
      } else {
        LazyVerticalStaggeredGrid(
          columns = StaggeredGridCells.Fixed(2),
          modifier = Modifier.fillMaxSize(),
          contentPadding = PaddingValues(start = 12.dp, end = 12.dp, top = 4.dp, bottom = 96.dp),
          horizontalArrangement = Arrangement.spacedBy(8.dp),
          verticalItemSpacing = 8.dp,
        ) {
          items(memes, key = { it.id.value }) { m ->
            MemeTile(
              m,
              Modifier.combinedClickable(
                onClick = { if (selecting) actions.onToggleSelect(m) else actions.onOpen(m) },
                onLongClick = { actions.onToggleSelect(m) },
              ),
              selected = if (selecting) m.id in selection else null,
              remote = m.id in status.remote,
              faded = status.offline && m.id in status.remote,
            )
          }
        }
      }
    }
    if (!selecting) {
      ExtendedFloatingActionButton(
        onClick = actions.onAdd,
        modifier = Modifier.align(Alignment.BottomEnd).padding(16.dp),
        icon = { Ico(R.drawable.ic_add, null) },
        text = { Text("收圖") },
      )
    }
  }
}

@Composable
private fun SearchPill(status: WallStatus, actions: WallActions) {
  Row(
    Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp).height(56.dp).clip(CircleShape)
      .background(MaterialTheme.colorScheme.surfaceContainerHigh).clickable(onClick = actions.onSearch).padding(start = 16.dp, end = 8.dp),
    verticalAlignment = Alignment.CenterVertically,
  ) {
    Ico(R.drawable.ic_search, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
    Text("搜尋圖裡的字", Modifier.weight(1f).padding(start = 16.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
    val paired = status.pairedName != null && !status.offline
    Box(
      Modifier.size(40.dp).clip(CircleShape)
        .background(if (paired) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceContainerHighest)
        .clickable(onClick = actions.onStatusClick),
      contentAlignment = Alignment.Center,
    ) {
      Ico(
        R.drawable.ic_desktop, if (paired) "已連著電腦" else if (status.offline) "連不到電腦" else "還沒配對電腦",
        tint = if (paired) MaterialTheme.colorScheme.onPrimaryContainer else MaterialTheme.colorScheme.onSurfaceVariant,
      )
    }
  }
}

@Composable
fun FilterRow(tags: List<Pair<TagId, Int>>, filter: Filter?, onFilter: (Filter?) -> Unit) {
  LazyRow(contentPadding = PaddingValues(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
    item {
      Pill("收藏", filter == Filter.Favorites, { onFilter(if (filter == Filter.Favorites) null else Filter.Favorites) }, icon = R.drawable.ic_star)
    }
    items(tags.take(8), key = { it.first.name }) { (tag, _) ->
      val f = Filter.Tag(tag)
      Pill("#${tag.name}", filter == f, { onFilter(if (filter == f) null else f) })
    }
  }
}

/** "連不到電腦（VPN 沒開？）" with how many pictures still work: everything whose original is on the phone. */
@Composable
private fun OfflineBanner(status: WallStatus) {
  Row(
    Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp).clip(MaterialTheme.shapes.large)
      .background(MaterialTheme.colorScheme.surfaceContainerHigh).padding(horizontal = 16.dp, vertical = 12.dp),
    verticalAlignment = Alignment.CenterVertically,
  ) {
    Ico(R.drawable.ic_cloud, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
    Text(
      "連不到電腦（VPN 沒開？）。已存在手機的 ${status.count - status.remote.size} 張照常能搜、能分享。",
      Modifier.padding(start = 12.dp), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
  }
}

@Composable
private fun StatusLine(status: WallStatus) {
  Row(Modifier.padding(horizontal = 16.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
    Dot(if (status.pairedName != null) MaterialTheme.colorScheme.tertiary else MaterialTheme.colorScheme.outline)
    val text = if (status.pairedName != null) "已和「${status.pairedName}」同步 · ${status.count} 張" else "還沒配對電腦 · ${status.count} 張存在這支手機"
    Text(text, Modifier.padding(start = 8.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
  }
}

@Composable
private fun SelectionBar(count: Int, a: WallActions, menuOpen: Boolean) {
  var menu by remember { mutableStateOf(menuOpen) }
  Row(
    Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.primaryContainer).padding(horizontal = 4.dp, vertical = 8.dp),
    verticalAlignment = Alignment.CenterVertically,
  ) {
    IconButton(a.onClearSelection) { Ico(R.drawable.ic_close, "取消選取") }
    Text("已選 $count", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge, color = MaterialTheme.colorScheme.onPrimaryContainer)
    IconButton(a.onTagSelected) { Ico(R.drawable.ic_tag, "加標籤") }
    IconButton(a.onShareSelected) { Ico(R.drawable.ic_share, "分享") }
    Box {
      IconButton({ menu = true }) { Ico(R.drawable.ic_more, "更多") }
      DropdownMenu(menu, { menu = false }) {
        DropdownMenuItem(
          text = { Text("拼成一張") }, leadingIcon = { Ico(R.drawable.ic_collage, null) },
          onClick = { menu = false; a.onCollageSelected() },
        )
        DropdownMenuItem(
          text = { Text("加到收藏") }, leadingIcon = { Ico(R.drawable.ic_star, null) },
          onClick = { menu = false; a.onFavoriteSelected() },
        )
        DropdownMenuItem(
          text = { Text("存到手機相簿") }, leadingIcon = { Ico(R.drawable.ic_import, null) },
          onClick = { menu = false; a.onSaveSelected() },
        )
        DropdownMenuItem(
          text = { Text("刪除", color = MaterialTheme.colorScheme.error) },
          leadingIcon = { Ico(R.drawable.ic_trash, null, tint = MaterialTheme.colorScheme.error) },
          onClick = { menu = false; a.onDeleteSelected() },
        )
      }
    }
  }
}
