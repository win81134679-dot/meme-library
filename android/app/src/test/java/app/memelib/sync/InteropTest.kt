package app.memelib.sync

import android.content.Context
import androidx.room.Room
import androidx.test.core.app.ApplicationProvider
import app.memelib.data.Blobs
import app.memelib.data.MemeDatabase
import app.memelib.data.MemeStore
import app.memelib.model.MediaKind
import app.memelib.model.Meme
import app.memelib.model.MemeFacts
import app.memelib.model.MemeId
import app.memelib.model.Op
import app.memelib.model.PHash
import app.memelib.model.Sha256
import app.memelib.model.Source
import app.memelib.model.TagId
import app.memelib.model.Time
import app.memelib.model.Ulid
import app.memelib.model.WireJson
import app.memelib.editor.Aspect
import app.memelib.editor.Base
import app.memelib.editor.Cell
import app.memelib.editor.Crop
import app.memelib.editor.Fit
import app.memelib.editor.Layout
import app.memelib.editor.EditDoc
import app.memelib.editor.EditOp
import app.memelib.editor.EraseMask
import app.memelib.editor.FontId
import app.memelib.editor.LayerId
import app.memelib.editor.NRect
import app.memelib.editor.Pt
import app.memelib.editor.Rgba
import app.memelib.editor.Stroke
import app.memelib.editor.TextLayer
import app.memelib.editor.TextStyle
import app.memelib.model.Derived
import app.memelib.model.EditDocJson
import app.memelib.pair.PairToken
import app.memelib.pair.PairingPayload
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.net.HttpURLConnection
import java.net.ServerSocket
import java.net.URI
import java.util.concurrent.TimeUnit

/**
 * The Kotlin client against a real `meme serve`: redeem a `meme pair-qr` code, pair with the PIN from `meme pair-pin`, pull,
 * push (one picture carries an editor document the desktop must accept), upload and download originals, then compare the
 * phone's library with `meme dump` line by line.
 *
 * Skipped unless `-Pmeme.interop=<config json>` is given; `tools/android_interop.py` builds that file and runs this.
 * The config is a JSON file because the test JVM reads its own arguments in the ANSI code page and the paths are Chinese.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class InteropTest {
  private val context = ApplicationProvider.getApplicationContext<Context>()
  private var server: Process? = null
  private val log = StringBuilder()

  private class Cfg(val exe: File, val work: File, val pcImages: File, val phoneImages: File)

  private fun config(): Cfg? {
    val path = System.getProperty("meme.interop") ?: return null
    val o = WireJson.parseToJsonElement(File(path).readText(Charsets.UTF_8)).jsonObject
    fun f(k: String) = File(o.getValue(k).jsonPrimitive.content)
    return Cfg(f("exe"), f("work"), f("pc_images"), f("phone_images"))
  }

  private fun note(line: String) {
    log.appendLine(line)
    println(line)
  }

  private fun meme(cfg: Cfg, vararg args: String): String {
    val p = ProcessBuilder(cfg.exe.path, *args).redirectErrorStream(false).start()
    val out = p.inputStream.readBytes().toString(Charsets.UTF_8)
    val err = p.errorStream.readBytes().toString(Charsets.UTF_8)
    check(p.waitFor(60, TimeUnit.SECONDS)) { "meme ${args.first()} 沒有結束" }
    check(p.exitValue() == 0) { "meme ${args.joinToString(" ")} 失敗（${p.exitValue()}）：$err" }
    return out
  }

  private fun freePort(): Int = ServerSocket(0).use { it.localPort }

  private fun waitUntilUp(addr: String) {
    repeat(200) {
      try {
        val c = URI("http://$addr/status").toURL().openConnection() as HttpURLConnection
        c.connectTimeout = 200
        if (c.responseCode == 200) return
      } catch (_: Exception) {
      }
      Thread.sleep(50)
    }
    error("meme serve 沒有起來")
  }

  @After
  fun stopServer() {
    server?.let {
      it.destroy()
      if (!it.waitFor(5, TimeUnit.SECONDS)) it.destroyForcibly().waitFor()
    }
  }

  /** The same line `meme dump` prints for a picture (meme-core `sync::dump`). */
  private fun dumpLine(m: Meme, blobs: Blobs): JsonElement = JsonObject(
    linkedMapOf(
      "facts" to WireJson.encodeToJsonElement(Op.AddMeme.serializer(), m.facts),
      "note" to JsonPrimitive(m.note),
      "tags" to kotlinx.serialization.json.JsonArray(m.tags.map { JsonPrimitive(it.name) }),
      "favorite" to JsonPrimitive(m.favorite),
      "use_count" to JsonPrimitive(m.useCount),
      "last_used_at" to (m.lastUsedAt?.let { JsonPrimitive(it.ms) } ?: JsonNull),
      "deleted_at" to (m.deletedAt?.let { JsonPrimitive(it.ms) } ?: JsonNull),
      "blob" to JsonPrimitive(blobs.original(m).isFile),
    ),
  )

  private fun pngSize(bytes: ByteArray): Pair<Int, Int> {
    fun int(at: Int) = (0..3).fold(0) { acc, i -> (acc shl 8) or (bytes[at + i].toInt() and 0xff) }
    return int(16) to int(20)
  }

  /** An editor document written by the phone; the desktop parses `edit_doc` strictly, so the push fails if the shape is off. */
  private fun editedFrom(source: MemeId): Derived {
    val doc = EditDoc.of(
      Base.Single(source),
      listOf(
        EditOp.CropOp(Crop(quarterTurns = 1, angle = -7.5f, rect = NRect(0.1f, 0.2f, 0.8f, 0.45f), aspect = Aspect.WIDE)),
        EditOp.Erase(EraseMask(rects = listOf(NRect(0.1f, 0.05f, 0.8f, 0.15f)), strokes = listOf(Stroke(0.02f, listOf(Pt(0.2f, 0.7f), Pt(0.4f, 0.72f)))))),
        EditOp.AddText(TextLayer(LayerId(0), "我已經下班了", color = Rgba.parse("#FFD60A"), pos = Pt(0.5f, 0.85f), shadow = true)),
        EditOp.UpdateText(TextLayer(LayerId(0), "我已經下班了", font = FontId.ROUND, style = TextStyle.BOX, pos = Pt(0.5f, 0.8f), scale = 1.3f, rotation = -6f)),
        EditOp.RaiseText(LayerId(0)),
      ),
    )
    return Derived(source, EditDocJson(doc.toJson()))
  }

  /** A collage with one whole picture and one filled, moved cell: the desktop must take `fit` and write it back unchanged. */
  private fun collageDoc(a: MemeId, b: MemeId): EditDoc = EditDoc.of(
    Base.Collage(
      Layout.BIG_LEFT, width = 1080, height = 1080, gap = 12, bg = Rgba.BLACK,
      cells = listOf(Cell.placed(a), Cell(b, fit = Fit.COVER, zoom = 1.5f, pan = Pt(-1f, 0.5f)), Cell.placed(a).copy(zoom = 2f, pan = Pt(0f, 1f))),
    ),
    listOf(EditOp.AddText(TextLayer(LayerId(0), "整張都在", pos = Pt(0.5f, 0.9f)))),
  )

  @Test
  fun aPhoneSyncsWithTheRealDesktopServerUntilBothLibrariesMatch() = runBlocking {
    val cfg = config()
    assumeTrue("沒給 -Pmeme.interop，跳過（用 tools/android_interop.py 跑）", cfg != null)
    cfg!!
    val lib = File(cfg.work, "pc-lib").apply { deleteRecursively() }
    val phoneFiles = File(cfg.work, "phone-files").apply { deleteRecursively() }

    meme(cfg, "init", "--library", lib.path)
    note("meme add：" + meme(cfg, "add", cfg.pcImages.path, "--library", lib.path).trim().lines().last())
    val firstId = WireJson.parseToJsonElement(meme(cfg, "dump", "--library", lib.path).lines()[1])
      .jsonObject.getValue("facts").jsonObject.getValue("id").jsonPrimitive.content
    meme(cfg, "tag", firstId, "電腦標籤", "--library", lib.path)
    meme(cfg, "note", firstId, "電腦寫的備註", "--library", lib.path)

    val port = freePort()
    val addr = "127.0.0.1:$port"
    server = ProcessBuilder(cfg.exe.path, "serve", "--library", lib.path, "--bind", "127.0.0.1", "--port", port.toString())
      .redirectErrorStream(true).redirectOutput(File(cfg.work, "serve.log")).start()
    waitUntilUp(addr)
    val pin = meme(cfg, "pair-pin", "--library", lib.path).lines().first().trim()

    val db = Room.inMemoryDatabaseBuilder(context, MemeDatabase::class.java).allowMainThreadQueries().build()
    try {
      val store = MemeStore.open(db)
      val blobs = Blobs(phoneFiles)
      val pairer = DirectPairing(store.deviceId, "InteropTest")

      val unknownQr = pairer.redeemQr(listOf(addr), PairToken.parse("interop-unknown-pair-token-0123456789")) as PairOutcome.Refused
      assertEquals(PairRefusal.PAIR_TOKEN_INVALID, unknownQr.refusal)
      note("不認得的 QR 權杖：${unknownQr.refusal.code} → ${unknownQr.userMessage()}")
      val qrText = meme(cfg, "pair-qr", "--library", lib.path, "--addr", addr).lines().first().trim()
      val qr = PairingPayload.decode(qrText, System.currentTimeMillis())
      val viaQr = pairer.redeemQr(qr.addrs, qr.pairToken) as PairOutcome.Paired
      assertEquals(qr.pcName, viaQr.name)
      assertTrue(DirectClient(addr).peer(viaQr.link.token).status().paired)
      note("QR 兌換成功（meme pair-qr）：電腦 ${viaQr.link.pcDevice}、名稱 ${viaQr.name}")
      val usedAgain = pairer.redeemQr(qr.addrs, qr.pairToken) as PairOutcome.Refused
      assertEquals(PairRefusal.PAIR_TOKEN_INVALID, usedAgain.refusal)
      note("同一張 QR 再兌換：${usedAgain.refusal.code}")
      val wrongDigits = if (pin == "000000") "000001" else "000000"
      val wrong = pairer.pairWithCode(Pin.parse(wrongDigits), listOf(addr)) as PairOutcome.Refused
      assertEquals(PairRefusal.WRONG_PIN, wrong.refusal)
      note("錯的 6 碼：${wrong.refusal.code} → ${wrong.userMessage()}")
      val paired = pairer.pairWithCode(Pin.parse(pin), listOf(addr)) as PairOutcome.Paired
      note("6 碼配對成功：電腦 ${paired.link.pcDevice}、名稱 ${paired.name}（QR 換到的權杖隨之作廢）")
      assertEquals(qr.pcName, paired.name)
      val peer = DirectClient(addr).peer(paired.link.token)
      val sync = DirectSync(store, blobs)

      val first = sync.run(peer)
      note("第一輪：$first")
      assertTrue(first.pulledNew > 0)

      val pcMemes = store.memes.value
      val firstMeme = pcMemes.first { it.id.value == firstId }
      assertEquals("電腦寫的備註", firstMeme.note)
      assertEquals(listOf(TagId.parse("電腦標籤")), firstMeme.tags)

      val phonePictures = cfg.phoneImages.listFiles { f -> f.name.endsWith(".png") }!!.sortedBy { it.name }
      val collage = collageDoc(firstMeme.id, pcMemes[1].id)
      val collageIds = mutableListOf<MemeId>()
      for ((i, file) in phonePictures.withIndex()) {
        val bytes = file.readBytes()
        val sha = Sha256.of(bytes)
        blobs.writeAtomically(blobs.original(sha, MediaKind.PNG), bytes)
        val (w, h) = pngSize(bytes)
        val id = MemeId.parse(Ulid.generate())
        if (i == 1) collageIds += id
        store.record(
          MemeFacts(
            id = id, sha256 = sha, phash = PHash.parse("0000000000000000"), kind = MediaKind.PNG,
            width = w, height = h, bytes = bytes.size.toLong(), addedAt = Time(System.currentTimeMillis()),
            source = if (i <= 1) Source.Editor else Source.ShareSheet("InteropTest"),
            derivedFrom = when (i) {
              0 -> editedFrom(firstMeme.id)
              1 -> Derived(collage.base.primary, EditDocJson(collage.toJson()))
              else -> null
            },
          ),
        )
      }
      store.record(Op.TagAdd(firstMeme.id, TagId.parse("手機標籤")))
      store.record(Op.SetNote(pcMemes[1].id, "手機寫的備註"))
      store.record(Op.SetFavorite(pcMemes[2].id, true))
      store.record(Op.Used(pcMemes[2].id, Time(System.currentTimeMillis())))
      store.record(Op.Delete(pcMemes[3].id))

      val second = sync.run(peer)
      note("第二輪（手機改過）：$second")
      assertEquals(phonePictures.size + 5, second.pushed)
      assertEquals(phonePictures.size, second.blobsUp)

      val third = sync.run(peer, fetchBlobs = true)
      note("第三輪（拉全部原圖）：$third")
      assertEquals(pcMemes.size, third.blobsDown)

      val again = sync.run(peer, fetchBlobs = true)
      note("第四輪（沒有新東西）：$again")
      assertEquals(DirectReport(paired.link.pcDevice), again.copy(pulledDuplicate = 0))

      val desktop = meme(cfg, "dump", "--library", lib.path).trimEnd('\n').lines()
      val header = WireJson.parseToJsonElement(desktop.first()).jsonObject
      val phoneHeader = JsonObject(
        linkedMapOf(
          "changes" to JsonPrimitive(store.changes().size),
          "memes" to JsonPrimitive(store.memes.value.size),
          "pending" to JsonPrimitive(store.pendingIds().size),
        ),
      )
      note("電腦 dump 表頭：$header")
      note("手機 dump 表頭：$phoneHeader")
      assertEquals(header, phoneHeader)
      val phoneLines = store.memes.value.sortedBy { it.id }.map { dumpLine(it, blobs) }
      val desktopLines = desktop.drop(1).map { WireJson.parseToJsonElement(it) }
      for ((i, pair) in desktopLines.zip(phoneLines).withIndex()) assertEquals("第 ${i + 1} 張", pair.first, pair.second)
      assertEquals(desktopLines.size, phoneLines.size)
      val collageLine = desktopLines.single {
        it.jsonObject.getValue("facts").jsonObject.getValue("id").jsonPrimitive.content == collageIds.single().value
      }
      val desktopDoc = collageLine.jsonObject.getValue("facts").jsonObject.getValue("derived_from").jsonObject.getValue("edit_doc")
      assertEquals("電腦寫回來的拼圖文件，手機讀得懂且跟送出去的一樣", collage, EditDoc.parse(desktopDoc))
      val fits = (EditDoc.parse(desktopDoc).base as Base.Collage).cells.map { it?.fit }
      note("拼圖文件（含 fit）經電腦解析再寫出，手機讀回一樣：$fits")
      assertEquals(listOf(Fit.CONTAIN, Fit.COVER, Fit.CONTAIN), fits)
      val desktopBlobs = desktopLines.count { it.jsonObject.getValue("blob").jsonPrimitive.content == "true" }
      val phoneBlobs = File(phoneFiles, "blobs").walkTopDown().count { it.isFile && !it.name.endsWith(".part") }
      note("原圖：電腦 dump 的 blob:true $desktopBlobs 張；手機 blobs\\ 底下 $phoneBlobs 個檔；圖共 ${phoneLines.size} 張")
      assertEquals(phoneLines.size, desktopBlobs)
      assertEquals(phoneLines.size, phoneBlobs)
      note("兩邊 dump 逐張相同：${phoneLines.size} 張")
    } finally {
      db.close()
      File(cfg.work, "interop-report.txt").writeText(log.toString(), Charsets.UTF_8)
    }
  }

  /**
   * Nobody presses "sync": AutoSync wired the way the app wires it (local changes kick it, being in front runs it on a
   * timer) has to carry a phone edit to the real computer and a `meme tag` on the computer back to the phone in seconds.
   */
  @Test
  fun autoSyncCarriesEditsBothWaysWithoutAnyoneAsking() = runBlocking {
    val cfg = config()
    assumeTrue("沒給 -Pmeme.interop，跳過（用 tools/android_interop.py 跑）", cfg != null)
    cfg!!
    val lib = File(cfg.work, "auto-lib").apply { deleteRecursively() }
    val phoneFiles = File(cfg.work, "auto-phone").apply { deleteRecursively() }
    meme(cfg, "init", "--library", lib.path)
    meme(cfg, "add", cfg.pcImages.path, "--library", lib.path)
    val port = freePort()
    val addr = "127.0.0.1:$port"
    server = ProcessBuilder(cfg.exe.path, "serve", "--library", lib.path, "--bind", "127.0.0.1", "--port", port.toString())
      .redirectErrorStream(true).redirectOutput(File(cfg.work, "auto-serve.log")).start()
    waitUntilUp(addr)
    val pin = meme(cfg, "pair-pin", "--library", lib.path).lines().first().trim()

    val db = Room.inMemoryDatabaseBuilder(context, MemeDatabase::class.java).allowMainThreadQueries().build()
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    try {
      val store = MemeStore.open(db)
      val blobs = Blobs(phoneFiles)
      val paired = DirectPairing(store.deviceId, "InteropTest").pairWithCode(Pin.parse(pin), listOf(addr)) as PairOutcome.Paired
      val peer = DirectClient(addr).peer(paired.link.token)
      var rounds = 0
      val auto = AutoSync(scope, round = { DirectSync(store, blobs).run(peer); rounds++; true }, debounceMs = 300, fastEveryMs = 1_000)
      scope.launch { store.recorded.drop(1).collect { auto.localChanged() } }

      suspend fun waitFor(what: String, ok: suspend () -> Boolean): Long {
        val start = System.currentTimeMillis()
        while (!ok()) {
          check(System.currentTimeMillis() - start < 10_000) { "10 秒內沒有做到：$what" }
          delay(100)
        }
        return System.currentTimeMillis() - start
      }

      auto.foreground(true)
      val pcCount = meme(cfg, "dump", "--library", lib.path).trimEnd('\n').lines().size - 1
      val tOpen = waitFor("打開 App 就拉到電腦的圖") { store.memes.value.size == pcCount }
      note("自動同步：打開後 $tOpen ms 拉到電腦的 $pcCount 張")
      val target = store.memes.value.first()

      store.record(Op.TagAdd(target.id, TagId.parse("手機自動")))
      val tUp = waitFor("手機加的標籤到電腦") {
        meme(cfg, "dump", "--library", lib.path).lines().any { it.contains(target.id.value) && it.contains("手機自動") }
      }
      note("自動同步：手機加標籤 $tUp ms 後電腦的 dump 看得到")

      meme(cfg, "tag", target.id.value, "電腦自動", "--library", lib.path)
      val tDown = waitFor("電腦加的標籤到手機") { store.find(target.id)!!.tags.contains(TagId.parse("電腦自動")) }
      note("自動同步：電腦 meme tag $tDown ms 後手機看得到（前景每 1 秒一輪），共 $rounds 輪")

      auto.foreground(false)
      delay(300)
      val parked = rounds
      delay(2_500)
      assertEquals("離開前景就不再定時同步", parked, rounds)
    } finally {
      scope.cancel()
      db.close()
      File(cfg.work, "auto-report.txt").writeText(log.toString(), Charsets.UTF_8)
    }
  }
}
