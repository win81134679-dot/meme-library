package app.memelib.ui

import app.memelib.model.MediaKind
import app.memelib.model.Meme
import app.memelib.model.OcrText
import app.memelib.model.Source
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId

fun formatSize(bytes: Long): String = when {
  bytes >= 1L shl 30 -> "%.1f GB".format(bytes / (1024.0 * 1024 * 1024))
  bytes >= 1L shl 20 -> "%.0f MB".format(bytes / (1024.0 * 1024))
  bytes >= 1L shl 10 -> "%.0f KB".format(bytes / 1024.0)
  else -> "$bytes B"
}

fun kindLabel(k: MediaKind): String = when (k) {
  MediaKind.PNG -> "PNG"
  MediaKind.JPEG -> "JPG"
  MediaKind.WEBP -> "WebP"
  MediaKind.GIF -> "GIF"
  MediaKind.MP4 -> "MP4"
}

fun sourceText(s: Source): String = when (s) {
  Source.Clipboard -> "從剪貼簿"
  is Source.Drop -> "拖進來的"
  is Source.ShareSheet -> if (s.fromApp.isBlank()) "從分享收進來" else "從 ${s.fromApp} 分享"
  is Source.File -> "從檔案"
  is Source.Url -> "從網址"
  Source.Editor -> "編輯器另存"
}

/** 今天 / 昨天 / M月d日 — headers that group the recent lists. */
fun dayLabel(ms: Long, nowMs: Long, zone: ZoneId = ZoneId.systemDefault()): String {
  val day = Instant.ofEpochMilli(ms).atZone(zone).toLocalDate()
  val today = Instant.ofEpochMilli(nowMs).atZone(zone).toLocalDate()
  return when (day) {
    today -> "今天"
    today.minusDays(1) -> "昨天"
    else -> "${day.monthValue} 月 ${day.dayOfMonth} 日"
  }
}

fun dayOf(ms: Long, zone: ZoneId = ZoneId.systemDefault()): LocalDate = Instant.ofEpochMilli(ms).atZone(zone).toLocalDate()

fun clockLabel(ms: Long, zone: ZoneId = ZoneId.systemDefault()): String {
  val t = Instant.ofEpochMilli(ms).atZone(zone)
  return "%02d:%02d".format(t.hour, t.minute)
}

/** A short name for a picture in lists: its first line of text, else its note, else a plain label. */
fun titleOf(m: Meme): String {
  val ocr = (m.ocr as? OcrText.Text)?.lines?.joinToString(" ") { it.text }
  return ocr?.takeIf { it.isNotBlank() } ?: m.note.takeIf { it.isNotBlank() } ?: "（沒有字的圖）"
}
