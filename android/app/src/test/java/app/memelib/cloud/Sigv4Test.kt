package app.memelib.cloud

import app.memelib.cloud.Sigv4.Signer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The five examples from the S3 developer guide ("Examples: Signature Calculations" and "An Example" for query-string
 * auth), the same ones `sigv4.rs` is checked against, with the guide's example key.
 */
class Sigv4Test {
  private val signer = Signer("AKIAIOSFODNN7EXAMPLE", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", "us-east-1")
  private val emptySha = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
  private val date = "20130524T000000Z"

  @Test
  fun getObjectWithRange() {
    val headers = listOf(
      "Host" to "examplebucket.s3.amazonaws.com", "Range" to "bytes=0-9", "x-amz-content-sha256" to emptySha, "x-amz-date" to date,
    )
    val c = Sigv4.canonicalRequest("GET", "/test.txt", emptyList(), headers, emptySha)
    assertEquals("host;range;x-amz-content-sha256;x-amz-date", c.signedHeaders)
    assertEquals(
      "AWS4-HMAC-SHA256\n20130524T000000Z\n20130524/us-east-1/s3/aws4_request\n7344ae5b7ee6c3e7e6b0fe0640412a37625d1fbfff95c48bbb2dc43964946972",
      signer.stringToSign(date, c.text),
    )
    assertEquals(
      "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request," +
        "SignedHeaders=host;range;x-amz-content-sha256;x-amz-date," +
        "Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41",
      signer.authorization(date, c.signedHeaders, c.text),
    )
  }

  @Test
  fun putObjectWithDollarInKey() {
    val body = Sigv4.sha256Hex("Welcome to Amazon S3.".toByteArray())
    assertEquals("44ce7dd67c959e0d3524ffac1771dfbba87d2b6b4b4e99e42034a8b803f8b072", body)
    val headers = listOf(
      "date" to "Fri, 24 May 2013 00:00:00 GMT", "host" to "examplebucket.s3.amazonaws.com",
      "x-amz-content-sha256" to body, "x-amz-date" to date, "x-amz-storage-class" to "REDUCED_REDUNDANCY",
    )
    val c = Sigv4.canonicalRequest("PUT", "/test\$file.text", emptyList(), headers, body)
    assertTrue(c.text.startsWith("PUT\n/test%24file.text\n\ndate:Fri, 24 May 2013 00:00:00 GMT\n"))
    assertEquals(
      "AWS4-HMAC-SHA256\n20130524T000000Z\n20130524/us-east-1/s3/aws4_request\n9e0e90d9c76de8fa5b200d8c849cd5b8dc7a3be3951ddb7f6a76b4158342019d",
      signer.stringToSign(date, c.text),
    )
    assertEquals(
      "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request," +
        "SignedHeaders=date;host;x-amz-content-sha256;x-amz-date;x-amz-storage-class," +
        "Signature=98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd",
      signer.authorization(date, c.signedHeaders, c.text),
    )
  }

  @Test
  fun getBucketLifecycleSubresourceHasEmptyValue() {
    val headers = listOf("host" to "examplebucket.s3.amazonaws.com", "x-amz-content-sha256" to emptySha, "x-amz-date" to date)
    val c = Sigv4.canonicalRequest("GET", "/", listOf("lifecycle" to ""), headers, emptySha)
    assertTrue(c.text.startsWith("GET\n/\nlifecycle=\nhost:"))
    assertEquals(
      "AWS4-HMAC-SHA256\n20130524T000000Z\n20130524/us-east-1/s3/aws4_request\n9766c798316ff2757b517bc739a67f6213b4ab36dd5da2f94eaebf79c77395ca",
      signer.stringToSign(date, c.text),
    )
    assertEquals(
      "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request," +
        "SignedHeaders=host;x-amz-content-sha256;x-amz-date," +
        "Signature=fea454ca298b7da1c68078a5d1bdbfbbe0d65c699e0f91ac7a200a0136783543",
      signer.authorization(date, c.signedHeaders, c.text),
    )
  }

  @Test
  fun getBucketListObjectsSortsTheQuery() {
    val headers = listOf("host" to "examplebucket.s3.amazonaws.com", "x-amz-content-sha256" to emptySha, "x-amz-date" to date)
    val c = Sigv4.canonicalRequest("GET", "/", listOf("prefix" to "J", "max-keys" to "2"), headers, emptySha)
    assertTrue(c.text.startsWith("GET\n/\nmax-keys=2&prefix=J\nhost:"))
    assertEquals(
      "AWS4-HMAC-SHA256\n20130524T000000Z\n20130524/us-east-1/s3/aws4_request\ndf57d21db20da04d7fa30298dd4488ba3a2b47ca3a489c74750e0f1e7df1b9b7",
      signer.stringToSign(date, c.text),
    )
    assertEquals(
      "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request," +
        "SignedHeaders=host;x-amz-content-sha256;x-amz-date," +
        "Signature=34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7",
      signer.authorization(date, c.signedHeaders, c.text),
    )
  }

  @Test
  fun presignedUrl() {
    val at = Sigv4.parseAmzDate(date)!!
    assertEquals(1_369_353_600_000L, at)
    val q = Sigv4.presignQuery(signer, "GET", "examplebucket.s3.amazonaws.com", "/test.txt", emptyList(), at, 86_400)
    assertEquals(
      "X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request&" +
        "X-Amz-Date=20130524T000000Z&X-Amz-Expires=86400&X-Amz-SignedHeaders=host&" +
        "X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404",
      q,
    )
  }

  @Test
  fun presignLifetimeMustBeBetweenOneSecondAndSevenDays() {
    fun go(secs: Long) = Sigv4.presignQuery(signer, "GET", "h", "/k", emptyList(), 0, secs)
    assertNull(go(0))
    assertTrue(go(1) != null)
    assertTrue(go(604_800) != null)
    assertNull(go(604_801))
  }

  @Test
  fun presignedUrlChangesWithEveryInput() {
    val a = Sigv4.presignQuery(signer, "GET", "h", "/k", emptyList(), 1_000_000, 60)
    assertEquals(a, Sigv4.presignQuery(signer, "GET", "h", "/k", emptyList(), 1_000_000, 60))
    assertNotEquals(a, Sigv4.presignQuery(signer, "GET", "h", "/k", emptyList(), 1_000_000, 61))
    assertNotEquals(a, Sigv4.presignQuery(signer, "GET", "h", "/other", emptyList(), 1_000_000, 60))
    assertNotEquals(a, Sigv4.presignQuery(Signer(signer.accessKey, "another-secret", "us-east-1"), "GET", "h", "/k", emptyList(), 1_000_000, 60))
  }

  @Test
  fun amzDateRoundTripsIncludingLeapDayAndBeforeTheEpoch() {
    for (s in listOf("20130524T000000Z", "20240229T235959Z", "19691231T235959Z", "20261207T031500Z")) {
      assertEquals(s, Sigv4.amzDate(Sigv4.parseAmzDate(s)!!))
    }
    assertNull(Sigv4.parseAmzDate("2013-05-24"))
    assertNull(Sigv4.parseAmzDate("20131324T000000Z"))
  }

  @Test
  fun uriEncodeFollowsTheDocumentedRules() {
    assertEquals("a%20b/c~d.e-f_g", Sigv4.uriEncode("a b/c~d.e-f_g", false))
    assertEquals("a%2Fb", Sigv4.uriEncode("a/b", true))
    assertEquals("%E6%A2%97", Sigv4.uriEncode("梗", false))
    assertEquals("a%2Bb%26c", Sigv4.uriEncode("a+b&c", false))
  }

  @Test
  fun aSignatureDependsOnTheSecret() {
    val c = Sigv4.canonicalRequest("GET", "/", emptyList(), listOf("host" to "h"), emptySha)
    assertNotEquals(signer.signature(date, c.text), Signer(signer.accessKey, "wrong", "us-east-1").signature(date, c.text))
  }
}
