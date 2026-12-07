package app.memelib.editor

import app.memelib.model.Change
import app.memelib.model.Op
import app.memelib.model.WireJson
import app.memelib.model.mid
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** The editor document against the desktop's contract: the examples in docs/資料形狀.md, which the Rust tests also parse. */
class EditDocTest {
  private val doc: String = javaClass.classLoader!!.getResourceAsStream("資料形狀.md")!!.readBytes().toString(Charsets.UTF_8)

  private fun blocks(fence: String): List<JsonElement> =
    Regex("```$fence\\n(.*?)```", RegexOption.DOT_MATCHES_ALL).findAll(doc).map { Json.parseToJsonElement(it.groupValues[1]) }.toList()

  /** Every key the document wrote comes back with the same value; extra keys may only be defaults the desktop also writes. */
  private fun assertCovers(expected: JsonElement, actual: JsonElement, path: String = "$") {
    if (expected is JsonObject) {
      val a = actual as? JsonObject ?: error("$path 應該是物件")
      expected.forEach { (k, v) -> assertCovers(v, a[k] ?: error("$path.$k 不見了"), "$path.$k") }
    } else if (expected is kotlinx.serialization.json.JsonArray) {
      val a = actual as kotlinx.serialization.json.JsonArray
      assertEquals("$path 的長度", expected.size, a.size)
      expected.zip(a).forEachIndexed { i, (e, x) -> assertCovers(e, x, "$path[$i]") }
    } else {
      assertEquals(path, expected, actual)
    }
  }

  @Test
  fun everyEditDocExampleInTheDataShapeDocParsesAndWritesBack() {
    val examples = blocks("jsonc")
    assertEquals("資料形狀.md〈編輯文件〉的範例數", 3, examples.size)
    for (e in examples) {
      val parsed = EditDoc.parse(e)
      val written = parsed.toJson()
      assertCovers(e, written)
      assertEquals("寫出去再讀回來一樣", parsed, EditDoc.parse(written))
    }
  }

  @Test
  fun aFullyWrittenExampleComesBackKeyForKey() {
    // The collage example spells out every field the desktop writes, so the phone's output must equal it exactly.
    val full = blocks("jsonc")[0]
    assertEquals(full, EditDoc.parse(full).toJson())
    val cells = (EditDoc.parse(full).base as Base.Collage).cells.filterNotNull()
    assertEquals(listOf(Fit.CONTAIN, Fit.COVER), cells.map { it.fit })
  }

  @Test
  fun aCellWrittenBeforeFitExistedReadsAsCoverAndWritesFitBack() {
    val old = blocks("jsonc")[2]
    val c = EditDoc.parse(old).base as Base.Collage
    assertEquals(listOf(Fit.COVER, Fit.COVER), c.cells.map { it!!.fit })
    val written = EditDoc.parse(old).toJson().jsonObject.getValue("base").jsonObject.getValue("cells")
    assertEquals("\"cover\"", (written as kotlinx.serialization.json.JsonArray)[0].jsonObject.getValue("fit").toString())
    refuses(old.toString().replace("\"zoom\"", "\"fit\":\"stretch\",\"zoom\""))
  }

  @Test
  fun newCellsShowTheWholePicture() {
    assertEquals(Fit.CONTAIN, Base.Collage.of(Layout.STACK3, listOf(mid(1))).cells[0]!!.fit)
  }

  /** The same numbers as the desktop's `edit::tests` for `Cell::placement` and `Cell::dragged`. */
  @Test
  fun containFitsInsideCoverFillsAndDragsFollowTheFinger() {
    val contain = Cell.placed(mid(1))
    fun place(c: Cell): List<Float> {
      val s = c.scale(200f, 100f, 400f, 100f)
      val at = c.offset(200f, 100f, 400f * s, 100f * s)
      return listOf(at.x, at.y, 400f * s, 100f * s)
    }
    assertEquals("整張塞進去、上下置中", listOf(0f, 25f, 200f, 50f), place(contain))
    assertEquals("蓋滿、左右各裁一半", listOf(-100f, 0f, 400f, 100f), place(contain.copy(fit = Fit.COVER)))
    assertEquals(listOf(0f, 0f, 200f, 50f), place(contain.copy(pan = Pt(-1f, -1f))))
    assertEquals("放大後 pan 1 露出右邊", listOf(-200f, 0f, 400f, 100f), place(contain.copy(zoom = 2f, pan = Pt(1f, 0f))))
    assertEquals("往下拖 25 就貼齊下緣", Pt(0f, 1f), contain.dragged(200f, 100f, 400f, 100f, 0f, 25f))
    assertEquals("拖過頭停在邊緣", 1f, contain.dragged(200f, 100f, 400f, 100f, 0f, 999f).y)
    assertEquals("一樣寬時左右拖不動", 0f, contain.dragged(200f, 100f, 400f, 100f, 30f, 0f).x)
    assertEquals("蓋滿時往右拖 100 露出左緣", -1f, contain.copy(fit = Fit.COVER).dragged(200f, 100f, 400f, 100f, 100f, 0f).x)
  }

  @Test
  fun theExampleChangesThatCarryAnEditDocReadBack() {
    val changes = blocks("json").map { WireJson.decodeFromJsonElement(Change.serializer(), it) }
    val derived = changes.mapNotNull { (it.op as? Op.AddMeme)?.derivedFrom }
    assertEquals(1, derived.size)
    val d = EditDoc.parse(derived[0].editDoc.json)
    assertEquals(derived[0].from, d.base.primary)
    val layer = d.scene().layers.single()
    assertEquals(FrameRange(24, 48), layer.frames)
    assertEquals(Rgba.parse("#ffd60aff"), layer.color)
    assertEquals(Speed.DOUBLE, d.scene().speed)
    assertEquals(app.memelib.model.Source.Editor, (changes[1].op as Op.AddMeme).source)
  }

  @Test
  fun theSecondExampleFoldsToTheLayerItsUpdateLeft() {
    val scene = EditDoc.parse(blocks("jsonc")[1]).scene()
    assertEquals(1, scene.raster.size)
    val l = scene.layers.single()
    assertEquals(FontId.SERIF, l.font)
    assertEquals(TextStyle.PLAIN, l.style)
    assertEquals(0.15f, l.pos.y)
    assertEquals("省略的 shadow 讀成 false", false, l.shadow)
  }

  @Test
  fun aDocumentWrittenHereUsesTheDesktopsTagsAndFieldNames() {
    val d = EditDoc.of(
      Base.Single(mid(7)),
      listOf(
        EditOp.CropOp(Crop(quarterTurns = 1, rect = NRect(0f, 0.25f, 1f, 0.5f), aspect = Aspect.WIDE)),
        EditOp.AddText(TextLayer(LayerId(0), "準時下班", color = Rgba.parse("#FFD60A"))),
        EditOp.Erase(EraseMask(strokes = listOf(Stroke(0.02f, listOf(Pt(0.2f, 0.7f)))))),
        EditOp.RaiseText(LayerId(0)),
        EditOp.SetSpeed(Speed.HALF),
      ),
    )
    val expected = Json.parseToJsonElement(
      """{"base":{"type":"single","meme":"${mid(7)}"},"ops":[
        {"type":"crop","flip_h":false,"flip_v":false,"quarter_turns":1,"angle":0.0,"rect":{"x":0.0,"y":0.25,"w":1.0,"h":0.5},"aspect":"16:9"},
        {"type":"add_text","id":0,"text":"準時下班","font":"black","size":0.08,"color":"#ffd60aff","style":"outline","shadow":false,
         "align":"center","pos":{"x":0.5,"y":0.5},"scale":1.0,"rotation":0.0,"frames":null},
        {"type":"erase","rects":[],"strokes":[{"radius":0.02,"points":[{"x":0.2,"y":0.7}]}]},
        {"type":"raise_text","id":0},
        {"type":"speed","speed":"0.5x"}]}""",
    )
    assertEquals(expected, d.toJson())
  }

  private fun refuses(json: String) {
    assertThrows(EditError::class.java) { EditDoc.parse(Json.parseToJsonElement(json)) }
  }

  private val single = """{"type":"single","meme":"${mid(1)}"}"""

  @Test
  fun refusesWhatTheDesktopRefuses() {
    refuses("""{"base":$single,"ops":[{"type":"crop","flip_h":false,"flip_v":false,"quarter_turns":4,"angle":0.0,"rect":{"x":0,"y":0,"w":1,"h":1}}]}""")
    refuses("""{"base":$single,"ops":[{"type":"crop","flip_h":false,"flip_v":false,"quarter_turns":0,"angle":46.0,"rect":{"x":0,"y":0,"w":1,"h":1}}]}""")
    refuses("""{"base":$single,"ops":[{"type":"crop","flip_h":false,"flip_v":false,"quarter_turns":0,"angle":0.0,"rect":{"x":0.5,"y":0,"w":0.6,"h":1}}]}""")
    refuses("""{"base":$single,"ops":[{"type":"remove_text","id":3}]}""")
    refuses("""{"base":$single,"ops":[{"type":"erase","rects":[],"strokes":[]}]}""")
    refuses("""{"base":$single,"ops":[{"type":"spin"}]}""")
    val layer = """"id":0,"text":"a","font":"black","size":0.08,"color":"#fff","style":"outline","align":"center","pos":{"x":0.5,"y":0.5},"scale":1.0,"rotation":0.0"""
    refuses("""{"base":$single,"ops":[{"type":"add_text",$layer}]}""")
    val ok = layer.replace("#fff", "#ffffff")
    refuses("""{"base":$single,"ops":[{"type":"add_text",$ok},{"type":"add_text",$ok}]}""")
    refuses("""{"base":$single,"ops":[{"type":"add_text",${ok.replace("0.08", "2.0")}}]}""")
    refuses("""{"base":{"type":"collage","layout":"grid4","width":1080,"height":1080,"gap":6,"bg":"#ffffffff","cells":[{"meme":"${mid(1)}","zoom":1.0,"pan":{"x":0.0,"y":0.0}}]},"ops":[]}""")
    refuses("""{"base":{"type":"collage","layout":"side2","width":1080,"height":1080,"gap":6,"bg":"#ffffffff","cells":[null,null]},"ops":[]}""")
    refuses("""{"base":{"type":"collage","layout":"side2","width":1080,"height":1080,"gap":6,"bg":"#ffffffff","cells":[{"meme":"${mid(1)}","zoom":9.0,"pan":{"x":0.0,"y":0.0}},null]},"ops":[]}""")
    refuses("""{"base":{"type":"collage","layout":"side2","width":1080,"height":1080,"gap":200,"bg":"#ffffffff","cells":[{"meme":"${mid(1)}","zoom":1.0,"pan":{"x":0.0,"y":0.0}},null]},"ops":[]}""")
  }

  @Test
  fun coloursReadBothFormsAndWriteEightDigits() {
    assertEquals("#ffd60aff", Rgba.parse("#FFD60A").toString())
    assertEquals("#11223344", Rgba.parse("#11223344").toString())
    assertEquals(0x44, Rgba.parse("#11223344").a)
    assertEquals(Rgba.BLACK, Rgba.parse("#ffd60aff").contrast())
    assertEquals(Rgba.WHITE, Rgba.parse("#3b6fd8ff").contrast())
    assertThrows(EditError::class.java) { Rgba.parse("ffd60a") }
  }

  @Test
  fun collageLayoutsHaveTheDesktopsCellCountsAndAStableOrder() {
    assertEquals(listOf(2, 2, 3, 4, 3, 3), Layout.entries.map { it.slots.size })
    val c = Base.Collage.of(Layout.STACK3, listOf(mid(1), mid(2)))
    assertEquals(listOf(mid(1), mid(2)), c.memes)
    assertEquals(null, c.cells[2])
    val shrunk = c.withLayout(Layout.SIDE2)
    assertEquals(listOf(mid(1), mid(2)), shrunk.cells.map { it?.meme })
    assertNotNull(shrunk.cells[1])
    assertTrue(Base.Collage.of(Layout.GRID4, listOf(mid(3))).primary == mid(3))
  }
}
