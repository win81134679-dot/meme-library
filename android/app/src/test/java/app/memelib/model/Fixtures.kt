package app.memelib.model

fun dev(s: String) = DeviceId.parse(s)
fun tag(s: String) = TagId.parse(s)

/** A MemeId whose random part is [n], so tests can name pictures without randomness. */
fun mid(n: Int): MemeId = MemeId.parse(Ulid.encode(1_765_000_000_000, ByteArray(10).also { it[9] = n.toByte() }))

fun facts(
  id: MemeId,
  sha: String = "ab".repeat(32),
  kind: MediaKind = MediaKind.PNG,
  addedAt: Long = 1_765_000_000_000,
  width: Int = 640,
  height: Int = 480,
) = MemeFacts(
  id = id, sha256 = Sha256.parse(sha), phash = PHash.parse("f0f00000ffff1234"), kind = kind, width = width, height = height,
  bytes = 12_345, addedAt = Time(addedAt), source = Source.Drop("下班.png"), derivedFrom = null,
)

fun change(device: String, seq: Long, lamport: Long, op: Op) =
  Change(Seq(seq), dev(device), Lamport(lamport), Time(1_765_000_000_000 + lamport), op)

fun libWithMeme(): Pair<Library, MemeId> {
  val id = mid(7)
  val lib = Library()
  check(lib.apply(change("pc", 1, 1, facts(id))) == Applied.New)
  return lib to id
}
