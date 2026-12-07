package app.memelib.sync

import android.content.Context
import androidx.room.Room
import androidx.test.core.app.ApplicationProvider
import app.memelib.data.MemeDatabase
import app.memelib.data.MemeStore
import app.memelib.model.Applied
import app.memelib.model.Change
import app.memelib.model.Library
import app.memelib.model.Meme
import app.memelib.model.MemeId
import app.memelib.model.WireJson
import app.memelib.pair.PairToken
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.KSerializer
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File

/**
 * docs/vectors is the contract with the desktop (`meme-core/tests/sync_vectors.rs` runs the same files): the change
 * vectors through both the in-memory [Library] and the Room [MemeStore], and every wire example through the protocol types.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class SyncVectorsTest {
  private val context = ApplicationProvider.getApplicationContext<Context>()
  private val dir = File(javaClass.classLoader!!.getResource("vectors")!!.toURI())

  private fun json(file: String): JsonObject = WireJson.parseToJsonElement(File(dir, file).readText(Charsets.UTF_8)).jsonObject

  private fun summary(m: Meme): JsonElement = JsonObject(
    mapOf(
      "id" to JsonPrimitive(m.id.value),
      "sha256" to JsonPrimitive(m.sha256.hex),
      "note" to JsonPrimitive(m.note),
      "tags" to JsonArray(m.tags.map { JsonPrimitive(it.name) }),
      "favorite" to JsonPrimitive(m.favorite),
      "use_count" to JsonPrimitive(m.useCount),
      "last_used_at" to (m.lastUsedAt?.let { JsonPrimitive(it.ms) } ?: JsonNull),
      "deleted_at" to (m.deletedAt?.let { JsonPrimitive(it.ms) } ?: JsonNull),
    ),
  )

  private fun results(r: List<Applied>) = JsonArray(r.map { JsonPrimitive(if (it == Applied.New) "new" else "duplicate") })
  private fun ids(r: List<MemeId>) = JsonArray(r.map { JsonPrimitive(it.value) })

  @Test
  fun everyChangeVectorGivesTheExpectedLibraryInMemoryAndInRoom() = runBlocking {
    val files = dir.listFiles()!!.map { it.name }.filter { it.endsWith(".json") && !it.startsWith("pairing-") && it != "wire.json" }.sorted()
    assertTrue("向量檔一個都沒讀到", files.size >= 10)
    for (name in files) {
      val v = json(name)
      val changes = WireJson.decodeFromJsonElement(ListSerializer(Change.serializer()), v.getValue("changes"))
      val expect = v.getValue("expect").jsonObject

      val lib = Library()
      assertEquals("$name results（記憶體）", expect.getValue("results"), results(changes.map(lib::apply)))
      assertEquals("$name memes（記憶體）", expect.getValue("memes"), JsonArray(lib.all().sortedBy { it.id }.map(::summary)))
      assertEquals("$name pending（記憶體）", expect.getValue("pending"), ids(lib.pending()))

      val db = Room.inMemoryDatabaseBuilder(context, MemeDatabase::class.java).allowMainThreadQueries().build()
      try {
        val store = MemeStore.open(db)
        assertEquals("$name results（Room）", expect.getValue("results"), results(changes.map { store.apply(it) }))
        assertEquals("$name memes（Room）", expect.getValue("memes"), JsonArray(store.memes.value.sortedBy { it.id }.map(::summary)))
        assertEquals("$name pending（Room）", expect.getValue("pending"), ids(store.pendingIds()))
      } finally {
        db.close()
      }
    }
  }

  private fun <T> roundTrip(key: String, serializer: KSerializer<T>) {
    val wire = json("wire.json").getValue(key)
    val decoded = WireJson.decodeFromJsonElement(serializer, wire)
    assertEquals(key, wire, WireJson.encodeToJsonElement(serializer, decoded))
  }

  @Test
  fun everyWireExampleDecodesAndEncodesBackToTheSameJson() {
    roundTrip("status_public", Status.serializer())
    roundTrip("status_paired", Status.serializer())
    roundTrip("pair_response", PairResponse.serializer())
    roundTrip("page", Page.serializer())
    roundTrip("push_request", PushRequest.serializer())
    roundTrip("push_response", PushResponse.serializer())
    roundTrip("missing_blobs", MissingBlobs.serializer())
    roundTrip("error", ErrorBody.serializer())
  }

  @Test
  fun bothPairRequestsAreBuiltInTheWireShape() {
    val wire = json("wire.json")
    val pin = wire.getValue("pair_request").jsonObject
    val qr = wire.getValue("pair_request_qr").jsonObject
    fun device(o: JsonObject) = app.memelib.model.DeviceId.parse(o.getValue("device").jsonPrimitive.content)
    fun name(o: JsonObject) = o.getValue("name").jsonPrimitive.content

    val byPin = PairRequest.of(PairSecret.Code(Pin.parse(pin.getValue("pin").jsonPrimitive.content)), device(pin), name(pin))
    assertEquals(pin, WireJson.encodeToJsonElement(PairRequest.serializer(), byPin))
    val byQr = PairRequest.of(PairSecret.Qr(PairToken.parse(qr.getValue("pair_token").jsonPrimitive.content)), device(qr), name(qr))
    assertEquals(qr, WireJson.encodeToJsonElement(PairRequest.serializer(), byQr))
  }

  @Test
  fun theStatusOfAPairedPhoneTellsWhereToPushFrom() {
    val st = WireJson.decodeFromJsonElement(Status.serializer(), json("wire.json").getValue("status_paired"))
    assertEquals(LogPos(1234), st.head)
    assertEquals(17L, st.haveFromYou!!.value)
    val pub = WireJson.decodeFromJsonElement(Status.serializer(), json("wire.json").getValue("status_public"))
    assertEquals(null, pub.head)
    assertEquals(null, pub.haveFromYou)
  }
}
