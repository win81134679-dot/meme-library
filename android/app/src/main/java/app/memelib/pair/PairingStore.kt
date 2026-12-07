package app.memelib.pair

import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import app.memelib.cloud.Addressing
import app.memelib.cloud.CloudConfig
import app.memelib.cloud.Secret
import app.memelib.model.DeviceId
import app.memelib.model.Time
import app.memelib.model.WireJson
import app.memelib.sync.DeviceToken
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import java.security.KeyStore
import java.util.Base64
import java.util.UUID
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Turns a secret into text that is safe to leave in SharedPreferences, and back. */
interface SecretBox {
  fun seal(plain: String): String
  fun open(sealed: String): String
}

/**
 * AES-256-GCM with a fresh IV each time, the IV stored in front of the ciphertext. The app's key lives in the Android
 * Keystore and never leaves it; androidx.security:security-crypto is deprecated, so this wraps the Keystore directly.
 */
class AesGcmBox(private val key: () -> SecretKey) : SecretBox {
  override fun seal(plain: String): String {
    val cipher = Cipher.getInstance(TRANSFORM).apply { init(Cipher.ENCRYPT_MODE, key()) }
    return Base64.getEncoder().encodeToString(cipher.iv + cipher.doFinal(plain.toByteArray(Charsets.UTF_8)))
  }

  override fun open(sealed: String): String {
    val bytes = Base64.getDecoder().decode(sealed)
    require(bytes.size > IV_BYTES) { "密文太短" }
    val cipher = Cipher.getInstance(TRANSFORM).apply {
      init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(TAG_BITS, bytes, 0, IV_BYTES))
    }
    return String(cipher.doFinal(bytes, IV_BYTES, bytes.size - IV_BYTES), Charsets.UTF_8)
  }

  companion object {
    private const val TRANSFORM = "AES/GCM/NoPadding"
    private const val IV_BYTES = 12
    private const val TAG_BITS = 128
    private const val ALIAS = "memelib.pairing.v1"

    /** The app's real box: the key is created on first use inside the Keystore. */
    fun keystore(): AesGcmBox = AesGcmBox(::keystoreKey)

    private fun keystoreKey(): SecretKey {
      val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
      (ks.getEntry(ALIAS, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
      val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
      gen.init(
        KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
          .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
          .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
          .setKeySize(256)
          .build(),
      )
      return gen.generateKey()
    }
  }
}

/** How this phone talks to the computer directly (docs/協定.md §3). */
sealed interface DirectLink {
  /** No address, or the QR code's pair_token ran out before the computer was reached: pair again with a code to sync directly. */
  data object None : DirectLink

  /** A QR code was scanned while the computer was out of reach; its pair_token is redeemed the first time an address answers. */
  data class Pending(val pairToken: PairToken, val expiresAt: Time) : DirectLink {
    override fun toString() = "Pending(***)"
  }

  data class Paired(val token: DeviceToken, val pcDevice: DeviceId) : DirectLink {
    override fun toString() = "Paired($pcDevice)"
  }
}

/**
 * This phone's own handle for one paired computer. A QR code carries no computer device id and a cloud-only pairing never
 * learns one, so the phone names each pairing itself; the key stays the same when that computer is paired again.
 */
@JvmInline
value class PcKey(val value: String) {
  companion object {
    fun generate() = PcKey(UUID.randomUUID().toString())
  }
}

@Serializable
enum class Route {
  @SerialName("direct") DIRECT,
  @SerialName("cloud") CLOUD,
}

/** How the last round with one computer ended: when it last went through and which way, or why the latest one did not. */
sealed interface LastSync {
  data class Ok(val atMs: Long, val via: Route) : LastSync
  /** [unreachable]: neither the computer nor its cloud could be reached at all (no VPN, no network), as opposed to refused. */
  data class Failed(val message: String, val lastOk: Ok?, val unreachable: Boolean = false) : LastSync
}

/** What the settings page says about the direct (VPN/LAN) link to one computer. */
sealed interface DirectState {
  data object Paired : DirectState
  /** A QR code scanned away from the computer, redeemed the first time an address answers before [expiresAt]. */
  data class AwaitingQr(val expiresAt: Time) : DirectState
  /** The computer has addresses but this phone holds no token for them: the six-digit code adds the direct link. */
  data object NeedsCode : DirectState
  /** Paired from a QR code that only carried cloud settings. */
  data object CloudOnly : DirectState
}

/** A computer this phone is paired with, as the rest of the app sees it. */
class PairedPc(
  val key: PcKey,
  val name: String,
  val addrs: List<String>,
  val direct: DirectLink,
  val cloud: CloudConfig?,
  /** The user can switch the cloud off without losing the settings. */
  val cloudEnabled: Boolean,
  val pairedAtMs: Long,
  val lastSync: LastSync?,
) {
  val cloudUsable: Boolean get() = cloud != null && cloudEnabled
  val lastSyncAtMs: Long? get() = when (val s = lastSync) {
    is LastSync.Ok -> s.atMs
    is LastSync.Failed -> s.lastOk?.atMs
    null -> null
  }

  fun directState(nowMs: Long): DirectState = when (val d = direct) {
    is DirectLink.Paired -> DirectState.Paired
    is DirectLink.Pending if d.expiresAt.ms > nowMs -> DirectState.AwaitingQr(d.expiresAt)
    else -> if (addrs.isEmpty()) DirectState.CloudOnly else DirectState.NeedsCode
  }

  override fun toString() = "PairedPc(${key.value}, $name, ${addrs.size} addrs, direct=$direct, cloud=${cloud != null})"
}

/** On disk: every secret is sealed; everything else is readable. */
@Serializable
private class Stored(
  val key: String,
  val name: String,
  val addrs: List<String>,
  val direct: StoredDirect? = null,
  val cloud: StoredCloud? = null,
  @SerialName("cloud_enabled") val cloudEnabled: Boolean = true,
  @SerialName("paired_at") val pairedAt: Long,
  @SerialName("last_sync_at") val lastSyncAt: Long? = null,
  @SerialName("last_route") val lastRoute: Route? = null,
  @SerialName("last_error") val lastError: String? = null,
  @SerialName("last_unreachable") val lastUnreachable: Boolean = false,
)

/** Exactly one of the two shapes: a pair_token still to redeem, or the device token it was traded for. */
@Serializable
private class StoredDirect(
  @SerialName("pair_token_sealed") val pairTokenSealed: String? = null,
  @SerialName("expires_at") val expiresAt: Long? = null,
  @SerialName("device_token_sealed") val deviceTokenSealed: String? = null,
  @SerialName("pc_device") val pcDevice: String? = null,
)

@Serializable
private class StoredCloud(
  val endpoint: String,
  val bucket: String,
  val region: String,
  @SerialName("access_key") val accessKey: String,
  @SerialName("secret_sealed") val secretSealed: String,
  val addressing: Addressing,
)

/**
 * Remembers every computer this phone is paired with, how to reach each directly and how to reach its cloud mailbox.
 * An entry that cannot be opened with the current key (app data restored onto another phone) counts as not paired and
 * is dropped on its own; the others stay.
 */
class PairingStore(private val prefs: SharedPreferences, private val box: SecretBox) {
  private val _state = MutableStateFlow(load())
  val state: StateFlow<List<PairedPc>> get() = _state

  fun find(key: PcKey): PairedPc? = _state.value.firstOrNull { it.key == key }

  /**
   * A scanned QR code. [direct] is what came of trying its pair_token on the computer just now. A computer already in the
   * list (same device id, a shared address, or the same bucket) is paired again in place: new settings, sync history
   * from scratch, same [PcKey]. Any other computer is added next to the ones already paired.
   */
  fun pair(payload: PairingPayload, direct: DirectLink, nowMs: Long): PairedPc {
    val cloud = payload.cloud
    val current = readAll()
    val match = current.firstOrNull { s ->
      (direct is DirectLink.Paired && s.direct?.pcDevice == direct.pcDevice.value) ||
        s.addrs.any { it in payload.addrs } ||
        (cloud != null && s.cloud?.endpoint == cloud.endpoint && s.cloud.bucket == cloud.bucket)
    }
    val stored = Stored(
      key = match?.key ?: PcKey.generate().value,
      name = payload.pcName,
      addrs = payload.addrs,
      direct = seal(direct),
      cloud = cloud?.let { StoredCloud(it.endpoint, it.bucket, it.region, it.accessKey, box.seal(it.secret.expose()), it.addressing) },
      cloudEnabled = cloud != null,
      pairedAt = nowMs,
    )
    return put(current, stored)
  }

  /**
   * A six-digit code accepted by the computer at [addr]. When that is a computer already paired (same device id, or an
   * address it was known by), its cloud settings stay; otherwise it is added. [name] is what the computer calls itself;
   * without one (older computers) a new pairing is called "<address> 的電腦".
   */
  fun pairWithCode(addr: String, link: DirectLink.Paired, nowMs: Long, name: String? = null): PairedPc {
    val current = readAll()
    val match = current.firstOrNull { addr in it.addrs || it.direct?.pcDevice == link.pcDevice.value }
    val stored = match?.with(name = name ?: match.name, addrs = listOf(addr) + match.addrs.filter { it != addr }, direct = seal(link))
      ?: Stored(
        key = PcKey.generate().value, name = name ?: "$addr 的電腦", addrs = listOf(addr), direct = seal(link),
        cloud = null, cloudEnabled = false, pairedAt = nowMs,
      )
    return put(current, stored)
  }

  fun setDirect(key: PcKey, link: DirectLink) = update(key) { with(direct = seal(link)) }
  fun setCloudEnabled(key: PcKey, on: Boolean) = update(key) { with(cloudEnabled = on) }
  fun markSynced(key: PcKey, nowMs: Long, via: Route) = update(key) { with(lastSyncAt = nowMs, lastRoute = via, lastError = null, lastUnreachable = false) }
  fun markFailed(key: PcKey, message: String, unreachable: Boolean = false) = update(key) { with(lastError = message, lastUnreachable = unreachable) }

  /** Forgets one computer: its device token, any pair_token still waiting and its cloud settings. Returns false when it was not paired. */
  fun remove(key: PcKey): Boolean {
    val current = readAll()
    if (current.none { it.key == key.value }) return false
    writeAll(current.filter { it.key != key.value })
    return true
  }

  private fun seal(link: DirectLink): StoredDirect? = when (link) {
    DirectLink.None -> null
    is DirectLink.Pending -> StoredDirect(pairTokenSealed = box.seal(link.pairToken.expose()), expiresAt = link.expiresAt.ms)
    is DirectLink.Paired -> StoredDirect(deviceTokenSealed = box.seal(link.token.expose()), pcDevice = link.pcDevice.value)
  }

  private fun open(d: StoredDirect?): DirectLink = when {
    d?.deviceTokenSealed != null && d.pcDevice != null ->
      DirectLink.Paired(DeviceToken.parse(box.open(d.deviceTokenSealed)), DeviceId.parse(d.pcDevice))
    d?.pairTokenSealed != null && d.expiresAt != null -> DirectLink.Pending(PairToken.parse(box.open(d.pairTokenSealed)), Time(d.expiresAt))
    else -> DirectLink.None
  }

  private fun put(current: List<Stored>, stored: Stored): PairedPc {
    val i = current.indexOfFirst { it.key == stored.key }
    writeAll(if (i < 0) current + stored else current.toMutableList().also { it[i] = stored })
    return find(PcKey(stored.key))!!
  }

  private fun update(key: PcKey, change: Stored.() -> Stored) {
    val current = readAll()
    val i = current.indexOfFirst { it.key == key.value }
    if (i < 0) return
    writeAll(current.toMutableList().also { it[i] = it[i].change() })
  }

  private fun Stored.with(
    name: String = this.name,
    addrs: List<String> = this.addrs,
    direct: StoredDirect? = this.direct,
    cloudEnabled: Boolean = this.cloudEnabled,
    lastSyncAt: Long? = this.lastSyncAt,
    lastRoute: Route? = this.lastRoute,
    lastError: String? = this.lastError,
    lastUnreachable: Boolean = this.lastUnreachable,
  ) = Stored(key, name, addrs, direct, cloud, cloudEnabled, pairedAt, lastSyncAt, lastRoute, lastError, lastUnreachable)

  private fun writeAll(all: List<Stored>) {
    prefs.edit().putString(KEY, WireJson.encodeToString(ListSerializer(Stored.serializer()), all)).apply()
    _state.value = load()
  }

  private fun readAll(): List<Stored> =
    prefs.getString(KEY, null)?.let { runCatching { WireJson.decodeFromString(ListSerializer(Stored.serializer()), it) }.getOrNull() }.orEmpty()

  private fun load(): List<PairedPc> {
    val all = readAll()
    val opened = all.mapNotNull { s -> runCatching { open(s) }.getOrNull()?.let { s to it } }
    if (opened.size != all.size) {
      prefs.edit().putString(KEY, WireJson.encodeToString(ListSerializer(Stored.serializer()), opened.map { it.first })).apply()
    }
    return opened.map { it.second }
  }

  private fun open(s: Stored): PairedPc {
    val ok = s.lastSyncAt?.let { LastSync.Ok(it, s.lastRoute ?: Route.DIRECT) }
    return PairedPc(
      key = PcKey(s.key),
      name = s.name,
      addrs = s.addrs,
      direct = open(s.direct),
      cloud = s.cloud?.let { CloudConfig(it.endpoint, it.bucket, it.region, it.accessKey, Secret(box.open(it.secretSealed)), it.addressing) },
      cloudEnabled = s.cloudEnabled,
      pairedAtMs = s.pairedAt,
      lastSync = s.lastError?.let { LastSync.Failed(it, ok, s.lastUnreachable) } ?: ok,
    )
  }

  private companion object {
    const val KEY = "computers"
  }
}
