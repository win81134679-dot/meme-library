package app.memelib.model

/** File kind from the leading bytes; the extension and the MIME type the sender claims are not trusted. */
fun sniffKind(b: ByteArray): MediaKind? {
  fun at(i: Int, vararg v: Int) = b.size >= i + v.size && v.indices.all { (b[i + it].toInt() and 0xFF) == v[it] }
  return when {
    at(0, 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A) -> MediaKind.PNG
    at(0, 0xFF, 0xD8, 0xFF) -> MediaKind.JPEG
    at(0, 0x47, 0x49, 0x46, 0x38) -> MediaKind.GIF
    at(0, 0x52, 0x49, 0x46, 0x46) && at(8, 0x57, 0x45, 0x42, 0x50) -> MediaKind.WEBP
    else -> null
  }
}
