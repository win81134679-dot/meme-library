package app.memelib.update

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.io.IOException
import java.security.KeyFactory
import java.security.MessageDigest
import java.security.PublicKey
import java.security.Signature
import java.security.spec.X509EncodedKeySpec
import java.time.Instant
import java.time.ZoneId
import java.util.Base64
import java.util.concurrent.TimeUnit

/**
 * The update check, same rules as the desktop's `meme_core::update` (docs/更新機制.md): `update.json` and its `.sig`
 * from GitHub Releases, ECDSA P-256 over the exact bytes, verified with the key built into the app.
 */
object UpdateSource {
  /** `releases/latest` only ever points at the newest non-prerelease. */
  const val MANIFEST_URL = "https://github.com/win81134679-dot/meme-library/releases/latest/download/update.json"

  /**
   * The release key's public half (SubjectPublicKeyInfo DER, base64); the desktop has the same string. The private half
   * is signing/update-signing.pem: replacing it means no installed copy ever accepts an update again (CLAUDE.md).
   */
  const val RELEASE_KEY = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEnDiwuLeBeq0y4NDXgMzTu/cScOTEQeG/HfrxGRRGhcEqqfUUD0rd6/DAaQy0U9rMFUJsklh+r54fZbRe4mHTlg=="

  fun publicKey(spkiBase64: String = RELEASE_KEY): PublicKey =
    KeyFactory.getInstance("EC").generatePublic(X509EncodedKeySpec(Base64.getDecoder().decode(spkiBase64.trim())))
}

/** `x.y.z`, compared as numbers (0.1.10 > 0.1.9). */
data class Version(val major: Int, val minor: Int, val patch: Int) : Comparable<Version> {
  override fun compareTo(other: Version) = compareValuesBy(this, other, Version::major, Version::minor, Version::patch)
  override fun toString() = "$major.$minor.$patch"

  companion object {
    private val PATTERN = Regex("""(\d{1,9})\.(\d{1,9})\.(\d{1,9})""")

    fun parse(text: String): Version? =
      PATTERN.matchEntire(text)?.destructured?.let { (a, b, c) -> Version(a.toInt(), b.toInt(), c.toInt()) }
  }
}

sealed class UpdateException(message: String) : Exception(message) {
  class Network(detail: String) : UpdateException("連不上更新伺服器：$detail")
  class BadSignature : UpdateException("更新清單的簽章不對，不是梗圖庫發的，已略過")
  class Malformed(detail: String) : UpdateException("更新清單看不懂：$detail")
  class SizeMismatch(expected: Long, got: Long) : UpdateException("下載的檔案大小不對（應該 $expected 位元組，收到 $got），已刪除")
  class DigestMismatch : UpdateException("下載的檔案跟清單上的 SHA-256 不同，已刪除")
}

data class Asset(val name: String, val url: String, val size: Long, val sha256: String)

data class Manifest(
  val version: Version,
  val published: String,
  val notes: String,
  /** Installs older than this cannot take the update and have to reinstall from the download page. */
  val minVersion: Version?,
  val windows: Asset?,
  val android: Asset?,
)

data class Offer(val version: Version, val published: String, val notes: String, val asset: Asset)

sealed interface Verdict {
  data object UpToDate : Verdict
  data class Available(val offer: Offer) : Verdict
  data class ManualOnly(val version: Version) : Verdict
}

@Serializable
private class AssetWire(val name: String, val url: String, val size: Long, val sha256: String)

@Serializable
private class ManifestWire(
  val format: Int,
  val version: String,
  val published: String,
  val notes: String,
  @SerialName("min_version") val minVersion: String? = null,
  val windows: AssetWire? = null,
  val android: AssetWire? = null,
)

object Updates {
  private const val FORMAT = 1
  private val json = Json { ignoreUnknownKeys = true }
  private val SAFE_NAME = Regex("""[A-Za-z0-9_\-][A-Za-z0-9._\-]{0,127}""")
  private val HEX = Regex("""[0-9a-f]{64}""")

  /** Signature first (over the exact bytes), parse only if it holds. [signature] is the base64 of a DER signature. */
  fun verify(manifest: ByteArray, signature: ByteArray, key: PublicKey): Manifest {
    val der = try {
      Base64.getDecoder().decode(String(signature, Charsets.US_ASCII).trim())
    } catch (_: IllegalArgumentException) {
      throw UpdateException.BadSignature()
    }
    val ok = try {
      Signature.getInstance("SHA256withECDSA").run {
        initVerify(key)
        update(manifest)
        verify(der)
      }
    } catch (_: java.security.SignatureException) {
      false
    }
    if (!ok) throw UpdateException.BadSignature()
    return parse(manifest)
  }

  private fun parse(bytes: ByteArray): Manifest {
    val wire = try {
      json.decodeFromString(ManifestWire.serializer(), bytes.toString(Charsets.UTF_8))
    } catch (e: kotlinx.serialization.SerializationException) {
      throw UpdateException.Malformed(e.message ?: "JSON")
    } catch (e: IllegalArgumentException) {
      throw UpdateException.Malformed(e.message ?: "JSON")
    }
    if (wire.format != FORMAT) throw UpdateException.Malformed("清單格式 ${wire.format}，這版只認得 $FORMAT；請到下載頁手動更新")
    fun version(s: String) = Version.parse(s) ?: throw UpdateException.Malformed("版本要是 x.y.z：$s")
    fun asset(a: AssetWire?): Asset? = a?.let {
      if (!SAFE_NAME.matches(it.name)) throw UpdateException.Malformed("檔名不合規則：${it.name}")
      if (!HEX.matches(it.sha256)) throw UpdateException.Malformed("sha256 要是 64 個小寫十六進位字")
      if (it.size < 0) throw UpdateException.Malformed("大小不能是負的")
      Asset(it.name, it.url, it.size, it.sha256)
    }
    return Manifest(version(wire.version), wire.published, wire.notes, wire.minVersion?.let(::version), asset(wire.windows), asset(wire.android))
  }

  fun judge(m: Manifest, current: Version): Verdict = when {
    m.version <= current -> Verdict.UpToDate
    m.minVersion != null && current < m.minVersion -> Verdict.ManualOnly(m.version)
    m.android == null -> Verdict.UpToDate
    else -> Verdict.Available(Offer(m.version, m.published, m.notes, m.android))
  }

  /** Automatic checks run at most once per calendar day in the phone's own time zone; the button ignores this. */
  fun due(lastMs: Long?, nowMs: Long, zone: ZoneId = ZoneId.systemDefault()): Boolean =
    lastMs == null || Instant.ofEpochMilli(lastMs).atZone(zone).toLocalDate() != Instant.ofEpochMilli(nowMs).atZone(zone).toLocalDate()

  fun sha256Hex(file: File): String {
    val md = MessageDigest.getInstance("SHA-256")
    file.inputStream().use { input ->
      val buf = ByteArray(64 * 1024)
      while (true) {
        val n = input.read(buf)
        if (n < 0) break
        md.update(buf, 0, n)
      }
    }
    return md.digest().joinToString("") { "%02x".format(it) }
  }

  /** The file is exactly what the signed manifest describes. */
  fun checkFile(file: File, asset: Asset) {
    if (file.length() != asset.size) throw UpdateException.SizeMismatch(asset.size, file.length())
    if (sha256Hex(file) != asset.sha256) throw UpdateException.DigestMismatch()
  }
}

/** Network half: fetch-and-verify, and downloads that only land when size and digest match. Blocking; call off the main thread. */
class UpdateClient(
  private val manifestUrl: String = UpdateSource.MANIFEST_URL,
  private val key: PublicKey = UpdateSource.publicKey(),
  private val http: OkHttpClient = defaultHttp(),
) {
  fun fetch(): Manifest {
    val manifest = get(manifestUrl, MANIFEST_LIMIT)
    val signature = get("$manifestUrl.sig", SIGNATURE_LIMIT)
    return Updates.verify(manifest, signature, key)
  }

  private fun get(url: String, limit: Long): ByteArray = try {
    http.newCall(Request.Builder().url(url).build()).execute().use { resp ->
      if (!resp.isSuccessful) throw UpdateException.Network("伺服器回 HTTP ${resp.code}")
      val body = resp.body.source()
      if (body.request(limit + 1)) throw UpdateException.Malformed("清單太大")
      body.readByteArray()
    }
  } catch (e: IOException) {
    throw UpdateException.Network(e.message ?: e.javaClass.simpleName)
  }

  /**
   * Downloads to `dir/<name>`: writes `.part` while hashing, renames only when size and SHA-256 match; on any failure
   * the partial file is gone. A file already there that checks out is reused without touching the network.
   */
  fun download(asset: Asset, dir: File, progress: (Long) -> Unit = {}): File {
    dir.mkdirs()
    val target = File(dir, asset.name)
    if (target.isFile) {
      if (runCatching { Updates.checkFile(target, asset) }.isSuccess) {
        progress(asset.size)
        return target
      }
      target.delete()
    }
    val part = File(dir, "${asset.name}.part")
    try {
      fetchTo(asset, part, progress)
    } catch (e: Exception) {
      part.delete()
      throw e
    }
    if (!part.renameTo(target)) {
      part.delete()
      throw UpdateException.Network("存不下下載的檔案")
    }
    return target
  }

  private fun fetchTo(asset: Asset, part: File, progress: (Long) -> Unit) {
    val md = MessageDigest.getInstance("SHA-256")
    var got = 0L
    try {
      http.newCall(Request.Builder().url(asset.url).build()).execute().use { resp ->
        if (!resp.isSuccessful) throw UpdateException.Network("伺服器回 HTTP ${resp.code}")
        val input = resp.body.byteStream()
        part.outputStream().use { out ->
          val buf = ByteArray(64 * 1024)
          while (true) {
            val n = input.read(buf)
            if (n < 0) break
            got += n
            if (got > asset.size) throw UpdateException.SizeMismatch(asset.size, got)
            md.update(buf, 0, n)
            out.write(buf, 0, n)
            progress(got)
          }
          out.fd.sync()
        }
      }
    } catch (e: IOException) {
      throw UpdateException.Network(e.message ?: e.javaClass.simpleName)
    }
    if (got != asset.size) throw UpdateException.SizeMismatch(asset.size, got)
    if (md.digest().joinToString("") { "%02x".format(it) } != asset.sha256) throw UpdateException.DigestMismatch()
  }

  companion object {
    private const val MANIFEST_LIMIT = 256L * 1024
    private const val SIGNATURE_LIMIT = 4L * 1024

    fun defaultHttp(): OkHttpClient = OkHttpClient.Builder()
      .connectTimeout(10, TimeUnit.SECONDS).readTimeout(60, TimeUnit.SECONDS)
      .build()
  }
}
