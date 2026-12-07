package app.memelib.model

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class WireTest {
  /** The `json` examples in docs/資料形狀.md, the same ones the Rust tests parse; `jsonc` blocks are editor documents. */
  private fun examples(): List<JsonElement> {
    val doc = javaClass.classLoader!!.getResourceAsStream("資料形狀.md")!!.readBytes().toString(Charsets.UTF_8)
    return Regex("```json\\n(.*?)```", RegexOption.DOT_MATCHES_ALL).findAll(doc).map { Json.parseToJsonElement(it.groupValues[1]) }.toList()
  }

  private fun decode(e: JsonElement): Change = WireJson.decodeFromJsonElement(Change.serializer(), e)

  @Test
  fun everyExampleInTheDataShapeDocParsesAndWritesBackIdentically() {
    val all = examples()
    assertEquals("資料形狀.md 的 Change 範例數", 5, all.size)
    for (e in all) {
      val change = decode(e)
      assertEquals("寫回去的 JSON 要和文件一樣", e, WireJson.encodeToJsonElement(Change.serializer(), change))
    }
  }

  @Test
  fun theExamplesReplayIntoTheLibraryTheDocDescribes() {
    val lib = Library()
    examples().map(::decode).forEach(lib::apply)
    val m = lib.meme(MemeId.parse("01KC0000000000000000000007"))!!
    assertTrue(tag("加班") in m.tags)
    assertEquals(1, m.useCount)
    assertTrue(m.trashed)
    assertEquals(1, lib.visible().size)
    assertEquals(1, lib.trash().size)
  }

  @Test
  fun everyOpSurvivesARoundTrip() {
    val id = mid(42)
    val derived = facts(mid(43)).copy(
      source = Source.Url("https://example.com/a.png"),
      derivedFrom = Derived(id, EditDocJson(Json.parseToJsonElement("""{"ops":[{"text":"加班"}]}"""))),
    )
    val ops = listOf(
      facts(id), derived, facts(mid(44)).copy(source = Source.Clipboard), facts(mid(45)).copy(source = Source.ShareSheet("Chrome")),
      facts(mid(46)).copy(source = Source.File("D:/x.png"), kind = MediaKind.WEBP),
      Op.SetNote(id, "週五下午"), Op.TagAdd(id, tag("加班")), Op.TagRemove(id, tag("心累")), Op.SetFavorite(id, true),
      Op.Used(id, Time(5)), Op.Delete(id), Op.Restore(id),
    )
    ops.forEachIndexed { i, op ->
      val c = change("phone-1", i + 1L, 10L + i, op)
      val json = WireJson.encodeToString(Change.serializer(), c)
      assertEquals("來回後要相同：$json", c, WireJson.decodeFromString(Change.serializer(), json))
    }
  }

  @Test
  fun idsAreStringsAndTheOpTagIsCalledType() {
    val c = change("pc", 1, 1, facts(mid(7)))
    val json = WireJson.encodeToJsonElement(Change.serializer(), c).jsonObject
    val op = json.getValue("op").jsonObject
    assertEquals(JsonPrimitive("add_meme"), op["type"])
    assertEquals("phash 是字串，Kotlin 才不會失真", JsonPrimitive("f0f00000ffff1234"), op["phash"])
    assertEquals(JsonPrimitive("drop"), op["source"]!!.jsonObject["type"])
    assertTrue("derived_from 是明確的 null，不是缺欄位", op.containsKey("derived_from"))
    assertEquals(JsonPrimitive(1), json["seq"])
  }

  @Test
  fun badValuesAreRefusedAtTheEdge() {
    val good = WireJson.encodeToString(Change.serializer(), change("pc", 1, 1, facts(mid(7))))
    val badSha = good.replace("ab".repeat(32), "xyz")
    assertThrows(Exception::class.java) { WireJson.decodeFromString(Change.serializer(), badSha) }
    val badDevice = good.replace("\"device\":\"pc\"", "\"device\":\"pc/1\"")
    assertThrows(Exception::class.java) { WireJson.decodeFromString(Change.serializer(), badDevice) }
    val badTag = WireJson.encodeToString(Change.serializer(), change("pc", 2, 2, Op.TagAdd(mid(7), tag("x")))).replace("\"x\"", "\" # \"")
    assertThrows(Exception::class.java) { WireJson.decodeFromString(Change.serializer(), badTag) }
  }

  @Test
  fun unknownFieldsAreIgnoredSoANewerPeerStillParses() {
    val json = WireJson.encodeToString(Change.serializer(), change("pc", 1, 1, Op.SetNote(mid(7), "a")))
      .replace("\"seq\":1", "\"seq\":1,\"future_field\":[1,2]")
    assertEquals("a", ((WireJson.decodeFromString(Change.serializer(), json)).op as Op.SetNote).note)
  }

  @Test
  fun ocrTextWritesTheThreeStatesTheDesktopUses() {
    fun enc(o: OcrText) = WireJson.encodeToString(OcrText.serializer(), o)
    assertEquals("""{"state":"not_run"}""", enc(OcrText.NotRun))
    assertEquals("""{"state":"empty"}""", enc(OcrText.Empty))
    val text = OcrText.Text(listOf(OcrLine("下班", OcrRect(0f, 1.5f, 20f, 10f))))
    val json = enc(text)
    assertEquals("""{"state":"text","lines":[{"text":"下班","rect":{"x":0.0,"y":1.5,"w":20.0,"h":10.0}}]}""", json)
    assertEquals(text, WireJson.decodeFromString(OcrText.serializer(), json))
    assertEquals(OcrText.Empty, WireJson.decodeFromString(OcrText.serializer(), """{"state":"empty"}"""))
    assertFalse("空的 lines 不會變成 Text", WireJson.decodeFromString(OcrText.serializer(), """{"state":"text","lines":[]}""") is OcrText.Text)
  }

  @Test
  fun newtypesRejectBadInputAndNormalize() {
    assertThrows(ParseError::class.java) { TagId.parse("") }
    assertThrows(ParseError::class.java) { TagId.parse(" # ") }
    assertEquals("加班 心累", tag("  #加班   心累 ").name)
    assertThrows(ParseError::class.java) { MemeId.parse("not a ulid") }
    assertThrows(ParseError::class.java) { DeviceId.parse("pc/1") }
    assertThrows(ParseError::class.java) { DeviceId.parse("") }
    assertThrows(ParseError::class.java) { PHash.parse("123") }
    assertEquals(2, PHash(0b1011).distance(PHash(0b0001)))
    assertEquals("0f", Sha256.parse("0f".repeat(32)).shard)
    assertEquals("ff".repeat(8), PHash(-1L).toString())
  }

  @Test
  fun generatedIdsParseBack() {
    repeat(50) {
      assertEquals(26, MemeId.generate().value.length)
      MemeId.parse(MemeId.generate().value)
      DeviceId.parse(DeviceId.generate().value)
    }
  }
}
