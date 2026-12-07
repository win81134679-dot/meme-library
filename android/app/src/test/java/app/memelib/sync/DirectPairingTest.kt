package app.memelib.sync

import app.memelib.model.DeviceId
import app.memelib.pair.DirectLink
import app.memelib.pair.PairToken
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import mockwebserver3.Dispatcher
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import mockwebserver3.RecordedRequest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.Inet4Address
import java.net.InetAddress
import java.util.concurrent.CopyOnWriteArrayList

class DirectPairingTest {
  private val phone = DeviceId.parse("phone-1")
  private val pcDevice = DeviceId.parse("01KC0PCPC000000000000000PC")
  private val token = "ab".repeat(32)
  private val servers = mutableListOf<MockWebServer>()

  /** A host that says it is [app] on `/status` and answers `/pair` with [pair] (status code, body). */
  private inner class Host(app: String = "meme", private val pair: Pair<Int, String>, private val retryAfter: String? = null) {
    val bodies = CopyOnWriteArrayList<String>()
    private val server = MockWebServer().also { servers += it }
    private val status = """{"app":"$app","protocol":1,"version":"0.1.0","device":"$pcDevice","paired":false,"head":null,"have_from_you":null}"""

    init {
      server.dispatcher = object : Dispatcher() {
        override fun dispatch(request: RecordedRequest): MockResponse = when (request.url.encodedPath) {
          "/status" -> MockResponse.Builder().code(200).body(status).build()
          "/pair" -> {
            bodies += request.body!!.utf8()
            MockResponse.Builder().code(pair.first).body(pair.second).apply { retryAfter?.let { addHeader("Retry-After", it) } }.build()
          }
          else -> MockResponse.Builder().code(404).build()
        }
      }
      server.start()
    }

    val addr get() = "${server.hostName}:${server.port}"
  }

  private val ok = 200 to """{"token":"$token","device":"$pcDevice"}"""
  private fun refused(code: String, message: String) = 403 to """{"error":"$code","message":"$message"}"""

  @After
  fun tearDown() = servers.forEach { it.close() }

  private val pairer = DirectPairing(phone, "Pixel 9")
  private val qr = PairToken.parse("example-pair-token-0123456789abcdefghijklmn")

  @Test
  fun aQrTokenIsTradedForADeviceTokenAndSentInTheWireShape() = runBlocking {
    val host = Host(pair = ok)
    val out = pairer.redeemQr(listOf("127.0.0.1:1", host.addr), qr)
    assertEquals(PairOutcome.Paired(host.addr, DirectLink.Paired(DeviceToken.parse(token), pcDevice)), out)
    val wire = Json.parseToJsonElement(javaClass.classLoader!!.getResource("vectors/wire.json")!!.readText()).jsonObject
    assertEquals(wire.getValue("pair_request_qr"), Json.parseToJsonElement(host.bodies.single()))
  }

  @Test
  fun anExpiredOrUsedQrTokenBecomesASentenceThatSaysWhatToDo() = runBlocking {
    val expired = pairer.redeemQr(listOf(Host(pair = refused("pair_token_expired", "配對 QR 碼過期了")).addr), qr) as PairOutcome.Refused
    assertEquals(PairRefusal.PAIR_TOKEN_EXPIRED, expired.refusal)
    assertTrue(expired.userMessage(), expired.userMessage().contains("過期") && expired.userMessage().contains("換一組"))

    val used = pairer.redeemQr(listOf(Host(pair = refused("pair_token_invalid", "不認得")).addr), qr) as PairOutcome.Refused
    assertEquals(PairRefusal.PAIR_TOKEN_INVALID, used.refusal)
    assertTrue(used.userMessage(), used.userMessage().contains("用過"))
  }

  @Test
  fun aCodePairingCarriesTheNameTheComputerSends() = runBlocking {
    val named = Host(pair = 200 to """{"token":"$token","device":"$pcDevice","name":"客廳電腦"}""")
    val out = pairer.pairWithCode(Pin.parse("042137"), listOf(named.addr)) as PairOutcome.Paired
    assertEquals("客廳電腦", out.name)
    val old = pairer.pairWithCode(Pin.parse("042137"), listOf(Host(pair = ok).addr)) as PairOutcome.Paired
    assertEquals("舊版電腦沒有 name", null, old.name)
  }

  private val throttled = 429 to """{"error":"too_many_attempts","message":"嘗試太多次，請 9 分鐘後再試"}"""

  @Test
  fun tooManyAttemptsBecomesHowManyMinutesToWait() = runBlocking {
    val out = pairer.redeemQr(listOf(Host(pair = throttled, retryAfter = "540").addr), qr)
    assertEquals(PairOutcome.Throttled(540), out)
    assertEquals("嘗試太多次，請 9 分鐘後再試。", (out as PairOutcome.Throttled).userMessage())
    assertEquals("不到一分鐘也說 1 分鐘", "嘗試太多次，請 1 分鐘後再試。", PairOutcome.Throttled(20).userMessage())
    val noHeader = pairer.redeemQr(listOf(Host(pair = throttled).addr), qr) as PairOutcome.Throttled
    assertEquals(null, noHeader.retryAfterSeconds)
    assertTrue(noHeader.userMessage().contains("過幾分鐘"))
  }

  @Test
  fun aThrottledComputerIsWhatTheCodeScreenShowsOverANoPinOne() = runBlocking {
    val idle = Host(pair = refused("no_pin", "沒有等待中的號碼"))
    val busy = Host(pair = throttled, retryAfter = "120")
    assertEquals(PairOutcome.Throttled(120), pairer.pairWithCode(Pin.parse("042137"), listOf(idle.addr, busy.addr)))
  }

  @Test
  fun aQrCodeWhoseAddressesDoNotAnswerIsNotFound() = runBlocking {
    assertEquals(PairOutcome.NotFound, pairer.redeemQr(listOf("127.0.0.1:1"), qr))
  }

  @Test
  fun theCodeGoesOnlyToLibrariesAndAWrongCodeKeepsTheComputersCountOfTriesLeft() = runBlocking {
    val stranger = Host(app = "something-else", pair = ok)
    val pc = Host(pair = refused("wrong_pin", "配對碼不對（再錯 4 次就作廢）"))
    val out = pairer.pairWithCode(Pin.parse("042137"), listOf("127.0.0.1:1", stranger.addr, pc.addr)) as PairOutcome.Refused
    assertEquals(PairRefusal.WRONG_PIN, out.refusal)
    assertTrue(out.userMessage(), out.userMessage().contains("再錯 4 次"))
    assertTrue("不是梗圖庫的不送號碼", stranger.bodies.isEmpty())
    assertEquals(
      Json.parseToJsonElement("""{"pin":"042137","device":"phone-1","name":"Pixel 9"}"""),
      Json.parseToJsonElement(pc.bodies.single()),
    )
  }

  @Test
  fun aComputerWithoutAPendingCodeIsSkippedForTheOneThatHasIt() = runBlocking {
    val idle = Host(pair = refused("no_pin", "沒有等待中的配對碼"))
    val pc = Host(pair = ok)
    val out = pairer.pairWithCode(Pin.parse("042137"), listOf(idle.addr, pc.addr))
    assertEquals(pc.addr, (out as PairOutcome.Paired).addr)
  }

  @Test
  fun everyRefusalTheProtocolNamesHasItsOwnSentence() {
    val messages = PairRefusal.entries.filter { it != PairRefusal.OTHER }.map { PairOutcome.Refused(it, "x").userMessage() }
    assertEquals(messages.size, messages.toSet().size)
    assertTrue(PairOutcome.Refused(PairRefusal.PIN_BURNED, "x").userMessage().contains("作廢"))
    assertTrue(PairOutcome.Refused(PairRefusal.PIN_EXPIRED, "x").userMessage().contains("過期"))
    assertEquals(PairRefusal.OTHER, PairRefusal.of("future_code"))
  }

  @Test
  fun noLibraryOnTheNetworkIsNotFound() = runBlocking {
    assertEquals(PairOutcome.NotFound, pairer.pairWithCode(Pin.parse("042137"), listOf("127.0.0.1:1")))
  }

  @Test
  fun candidatesAreKnownAddressesThenTheVpnThenOtherPrivateNetworks() {
    fun v4(s: String) = InetAddress.getByName(s) as Inet4Address
    val got = LanCandidates.of(
      known = listOf("10.8.0.2:45790"),
      local = listOf(v4("192.168.31.20"), v4("8.8.8.8"), v4("192.168.25.4")),
    )
    assertEquals("10.8.0.2:45790", got.first())
    assertEquals("192.168.25.1:45790", got[1])
    assertEquals(1 + 253 + 253, got.size)
    assertTrue("不問自己", "192.168.25.4:45790" !in got && "192.168.31.20:45790" !in got)
    assertTrue("公網位址不掃", got.none { it.startsWith("8.8.8.") })
    assertTrue(got.indexOf("192.168.25.254:45790") < got.indexOf("192.168.31.1:45790"))
  }
}
