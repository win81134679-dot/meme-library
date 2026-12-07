package app.memelib

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

enum class CachePolicy { THUMBS_ONLY, ALL }
enum class ThemeMode { SYSTEM, LIGHT, DARK }

data class SettingsData(
  val cachePolicy: CachePolicy = CachePolicy.THUMBS_ONLY,
  val ocrEnabled: Boolean = true,
  val theme: ThemeMode = ThemeMode.SYSTEM,
  /** Newest first. */
  val recentSearches: List<String> = emptyList(),
)

class Settings(context: Context) {
  private val prefs = context.getSharedPreferences("memelib", Context.MODE_PRIVATE)
  private val _data = MutableStateFlow(read())
  val data: StateFlow<SettingsData> get() = _data

  fun setCachePolicy(p: CachePolicy) = write { prefs.edit().putString("cache", p.name).apply() }
  fun setOcrEnabled(on: Boolean) = write { prefs.edit().putBoolean("ocr", on).apply() }
  fun setTheme(t: ThemeMode) = write { prefs.edit().putString("theme", t.name).apply() }

  fun rememberSearch(query: String) {
    val q = query.trim()
    if (q.isEmpty()) return
    val list = (listOf(q) + _data.value.recentSearches.filter { it != q }).take(MAX_RECENT)
    write { prefs.edit().putString("recent", list.joinToString("\n")).apply() }
  }

  fun clearSearches() = write { prefs.edit().remove("recent").apply() }

  private fun write(block: () -> Unit) {
    block()
    _data.value = read()
  }

  private fun read() = SettingsData(
    cachePolicy = enumOr(prefs.getString("cache", null), CachePolicy.THUMBS_ONLY),
    ocrEnabled = prefs.getBoolean("ocr", true),
    theme = enumOr(prefs.getString("theme", null), ThemeMode.SYSTEM),
    recentSearches = prefs.getString("recent", "")!!.split("\n").filter { it.isNotBlank() },
  )

  private inline fun <reified E : Enum<E>> enumOr(name: String?, default: E): E =
    enumValues<E>().firstOrNull { it.name == name } ?: default

  private companion object {
    const val MAX_RECENT = 8
  }
}
