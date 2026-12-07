//! AWS Signature Version 4，只做 S3 要用的部分：標頭簽章與預簽網址。
//!
//! 規格是 S3 開發者指南的〈Signature Calculations for the Authorization Header〉與
//! 〈Authenticating Requests: Using Query Parameters〉；測試用文件裡的範例向量逐字驗證。
//! 這一層不碰網路與時鐘：時間由呼叫端傳進來。

use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

use crate::model::Time;

pub const ALGORITHM: &str = "AWS4-HMAC-SHA256";
pub const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";
/// 預簽網址最長 7 天（文件：X-Amz-Expires 最小 1、最大 604800）。
pub const MAX_PRESIGN_SECS: u64 = 604_800;

pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC 接受任何長度的金鑰");
    mac.update(msg);
    mac.finalize().into_bytes().into()
}

/// 文件的 UriEncode：除了 `A-Za-z0-9-._~` 每個位元組都編成 `%XX`（大寫）。`/` 只在 `encode_slash` 時編。
pub fn uri_encode(input: &str, encode_slash: bool) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            b'/' if !encode_slash => out.push('/'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// 收請求那一側用：`%XX` 還原成位元組。`+` 不當空白（S3 的路徑與簽章都不這樣用）。
pub fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let h = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `20130524T000000Z`。
pub fn amz_date(t: Time) -> String {
    let secs = t.0.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

pub fn parse_amz_date(s: &str) -> Option<Time> {
    let b = s.as_bytes();
    if b.len() != 16 || b[8] != b'T' || b[15] != b'Z' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let part = s.get(r)?;
        if part.bytes().all(|c| c.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let (y, mo, d) = (num(0..4)?, num(4..6)?, num(6..8)?);
    let (h, mi, se) = (num(9..11)?, num(11..13)?, num(13..15)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let days = days_from_civil(y, mo, d);
    Some(Time((days * 86_400 + h * 3600 + mi * 60 + se) * 1000))
}

// Howard Hinnant 的 civil-date 演算法。
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 簽章需要的身分與範圍。借用呼叫端的字串，不複製祕密。
#[derive(Clone, Copy)]
pub struct Signer<'a> {
    pub access_key: &'a str,
    pub secret: &'a str,
    pub region: &'a str,
    pub service: &'a str,
}

impl Signer<'_> {
    fn scope(&self, date8: &str) -> String {
        format!("{date8}/{}/{}/aws4_request", self.region, self.service)
    }

    pub fn credential(&self, date8: &str) -> String {
        format!("{}/{}", self.access_key, self.scope(date8))
    }

    fn signing_key(&self, date8: &str) -> [u8; 32] {
        let k_date = hmac_sha256(format!("AWS4{}", self.secret).as_bytes(), date8.as_bytes());
        let k_region = hmac_sha256(&k_date, self.region.as_bytes());
        let k_service = hmac_sha256(&k_region, self.service.as_bytes());
        hmac_sha256(&k_service, b"aws4_request")
    }

    pub fn string_to_sign(&self, amz_date: &str, canonical_request: &str) -> String {
        format!(
            "{ALGORITHM}\n{amz_date}\n{}\n{}",
            self.scope(&amz_date[..8]),
            sha256_hex(canonical_request.as_bytes())
        )
    }

    pub fn signature(&self, amz_date: &str, canonical_request: &str) -> String {
        let sts = self.string_to_sign(amz_date, canonical_request);
        hex(&hmac_sha256(
            &self.signing_key(&amz_date[..8]),
            sts.as_bytes(),
        ))
    }

    /// `Authorization` 標頭的值（文件範例的格式：逗號後沒有空白以外的東西）。
    pub fn authorization(
        &self,
        amz_date: &str,
        signed_headers: &str,
        canonical_request: &str,
    ) -> String {
        format!(
            "{ALGORITHM} Credential={},SignedHeaders={signed_headers},Signature={}",
            self.credential(&amz_date[..8]),
            self.signature(amz_date, canonical_request)
        )
    }
}

/// 查詢參數：名稱與值各自編碼，編碼後排序，`k=v` 用 `&` 接起來。網址與簽章用同一份，才不會兩邊對不上。
pub fn canonical_query(query: &[(String, String)]) -> String {
    let mut q: Vec<(String, String)> = query
        .iter()
        .map(|(k, v)| (uri_encode(k, true), uri_encode(v, true)))
        .collect();
    q.sort();
    q.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// 文件的 CanonicalRequest。`path` 與 `query` 都是**未編碼**的原值，這裡才編；S3 的路徑只編一次、不正規化。
/// 回傳（canonical request，SignedHeaders）。
pub fn canonical_request(
    method: &str,
    path: &str,
    query: &[(String, String)],
    headers: &[(String, String)],
    payload_hash: &str,
) -> (String, String) {
    let uri = if path.is_empty() {
        "/".to_string()
    } else {
        uri_encode(path, false)
    };
    let query = canonical_query(query);

    let mut h: Vec<(String, String)> = headers
        .iter()
        .map(|(k, v)| {
            (
                k.to_ascii_lowercase(),
                v.split_whitespace().collect::<Vec<_>>().join(" "),
            )
        })
        .collect();
    h.sort();
    let canonical_headers: String = h.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let signed = h
        .iter()
        .map(|(k, _)| k.as_str())
        .collect::<Vec<_>>()
        .join(";");
    (
        format!("{method}\n{uri}\n{query}\n{canonical_headers}\n{signed}\n{payload_hash}"),
        signed,
    )
}

/// 預簽網址的查詢字串（含最後的 `X-Amz-Signature`）。只簽 `host`，載荷是 `UNSIGNED-PAYLOAD`。
/// `expires_secs` 超出 1..=604800 回 `None`，由呼叫端轉成自己的錯誤。
pub fn presign_query(
    signer: &Signer<'_>,
    method: &str,
    host: &str,
    path: &str,
    extra_query: &[(String, String)],
    at: Time,
    expires_secs: u64,
) -> Option<String> {
    if !(1..=MAX_PRESIGN_SECS).contains(&expires_secs) {
        return None;
    }
    let date = amz_date(at);
    let mut query: Vec<(String, String)> = vec![
        ("X-Amz-Algorithm".into(), ALGORITHM.into()),
        ("X-Amz-Credential".into(), signer.credential(&date[..8])),
        ("X-Amz-Date".into(), date.clone()),
        ("X-Amz-Expires".into(), expires_secs.to_string()),
        ("X-Amz-SignedHeaders".into(), "host".into()),
    ];
    query.extend(extra_query.iter().cloned());
    let headers = [("host".to_string(), host.to_string())];
    let (canonical, _) = canonical_request(method, path, &query, &headers, UNSIGNED_PAYLOAD);
    let signature = signer.signature(&date, &canonical);
    let encoded = canonical_query(&query);
    Some(format!("{encoded}&X-Amz-Signature={signature}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // 來源：https://docs.aws.amazon.com/AmazonS3/latest/developerguide/sig-v4-header-based-auth.html
    // 〈Examples: Signature Calculations〉與
    // https://docs.aws.amazon.com/AmazonS3/latest/developerguide/sigv4-query-string-auth.html 〈An Example〉。
    // 2026-12-07 從文件原文逐字抄入；金鑰是文件的範例金鑰。
    const AK: &str = "AKIAIOSFODNN7EXAMPLE";
    const SK: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
    const EMPTY_SHA: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    const DATE: &str = "20130524T000000Z";

    fn signer() -> Signer<'static> {
        Signer {
            access_key: AK,
            secret: SK,
            region: "us-east-1",
            service: "s3",
        }
    }

    fn h(k: &str, v: &str) -> (String, String) {
        (k.to_string(), v.to_string())
    }

    #[test]
    fn doc_example_get_object_with_range() {
        let headers = [
            h("Host", "examplebucket.s3.amazonaws.com"),
            h("Range", "bytes=0-9"),
            h("x-amz-content-sha256", EMPTY_SHA),
            h("x-amz-date", DATE),
        ];
        let (canonical, signed) = canonical_request("GET", "/test.txt", &[], &headers, EMPTY_SHA);
        assert_eq!(signed, "host;range;x-amz-content-sha256;x-amz-date");
        assert_eq!(
            canonical,
            format!(
                "GET\n/test.txt\n\nhost:examplebucket.s3.amazonaws.com\nrange:bytes=0-9\n\
                 x-amz-content-sha256:{EMPTY_SHA}\nx-amz-date:{DATE}\n\n\
                 host;range;x-amz-content-sha256;x-amz-date\n{EMPTY_SHA}"
            )
        );
        assert_eq!(
            signer().string_to_sign(DATE, &canonical),
            "AWS4-HMAC-SHA256\n20130524T000000Z\n20130524/us-east-1/s3/aws4_request\n\
             7344ae5b7ee6c3e7e6b0fe0640412a37625d1fbfff95c48bbb2dc43964946972"
        );
        assert_eq!(
            signer().authorization(DATE, &signed, &canonical),
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request,\
             SignedHeaders=host;range;x-amz-content-sha256;x-amz-date,\
             Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }

    #[test]
    fn doc_example_put_object_with_dollar_in_key() {
        let body_hash = sha256_hex(b"Welcome to Amazon S3.");
        assert_eq!(
            body_hash,
            "44ce7dd67c959e0d3524ffac1771dfbba87d2b6b4b4e99e42034a8b803f8b072"
        );
        let headers = [
            h("date", "Fri, 24 May 2013 00:00:00 GMT"),
            h("host", "examplebucket.s3.amazonaws.com"),
            h("x-amz-content-sha256", &body_hash),
            h("x-amz-date", DATE),
            h("x-amz-storage-class", "REDUCED_REDUNDANCY"),
        ];
        let (canonical, signed) =
            canonical_request("PUT", "/test$file.text", &[], &headers, &body_hash);
        assert!(
            canonical.starts_with("PUT\n/test%24file.text\n\ndate:Fri, 24 May 2013 00:00:00 GMT\n")
        );
        assert_eq!(
            signer().string_to_sign(DATE, &canonical),
            "AWS4-HMAC-SHA256\n20130524T000000Z\n20130524/us-east-1/s3/aws4_request\n\
             9e0e90d9c76de8fa5b200d8c849cd5b8dc7a3be3951ddb7f6a76b4158342019d"
        );
        assert_eq!(
            signer().authorization(DATE, &signed, &canonical),
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request,\
             SignedHeaders=date;host;x-amz-content-sha256;x-amz-date;x-amz-storage-class,\
             Signature=98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd"
        );
    }

    #[test]
    fn doc_example_get_bucket_lifecycle_subresource_has_empty_value() {
        let headers = [
            h("host", "examplebucket.s3.amazonaws.com"),
            h("x-amz-content-sha256", EMPTY_SHA),
            h("x-amz-date", DATE),
        ];
        let query = [h("lifecycle", "")];
        let (canonical, signed) = canonical_request("GET", "/", &query, &headers, EMPTY_SHA);
        assert!(canonical.starts_with("GET\n/\nlifecycle=\nhost:"));
        assert_eq!(
            signer().string_to_sign(DATE, &canonical),
            "AWS4-HMAC-SHA256\n20130524T000000Z\n20130524/us-east-1/s3/aws4_request\n\
             9766c798316ff2757b517bc739a67f6213b4ab36dd5da2f94eaebf79c77395ca"
        );
        assert_eq!(
            signer().authorization(DATE, &signed, &canonical),
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request,\
             SignedHeaders=host;x-amz-content-sha256;x-amz-date,\
             Signature=fea454ca298b7da1c68078a5d1bdbfbbe0d65c699e0f91ac7a200a0136783543"
        );
    }

    #[test]
    fn doc_example_get_bucket_list_objects_sorts_query() {
        let headers = [
            h("host", "examplebucket.s3.amazonaws.com"),
            h("x-amz-content-sha256", EMPTY_SHA),
            h("x-amz-date", DATE),
        ];
        let query = [h("prefix", "J"), h("max-keys", "2")];
        let (canonical, signed) = canonical_request("GET", "/", &query, &headers, EMPTY_SHA);
        assert!(canonical.starts_with("GET\n/\nmax-keys=2&prefix=J\nhost:"));
        assert_eq!(
            signer().string_to_sign(DATE, &canonical),
            "AWS4-HMAC-SHA256\n20130524T000000Z\n20130524/us-east-1/s3/aws4_request\n\
             df57d21db20da04d7fa30298dd4488ba3a2b47ca3a489c74750e0f1e7df1b9b7"
        );
        assert_eq!(
            signer().authorization(DATE, &signed, &canonical),
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request,\
             SignedHeaders=host;x-amz-content-sha256;x-amz-date,\
             Signature=34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7"
        );
    }

    #[test]
    fn doc_example_presigned_url() {
        let at = parse_amz_date(DATE).unwrap();
        let q = presign_query(
            &signer(),
            "GET",
            "examplebucket.s3.amazonaws.com",
            "/test.txt",
            &[],
            at,
            86_400,
        )
        .unwrap();
        assert_eq!(
            q,
            "X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2F\
             us-east-1%2Fs3%2Faws4_request&X-Amz-Date=20130524T000000Z&X-Amz-Expires=86400&\
             X-Amz-SignedHeaders=host&X-Amz-Signature=\
             aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"
        );
    }

    #[test]
    fn presign_rejects_lifetimes_outside_one_second_to_seven_days() {
        let s = signer();
        let go = |secs| presign_query(&s, "GET", "h", "/k", &[], Time(0), secs);
        assert!(go(0).is_none());
        assert!(go(1).is_some());
        assert!(go(604_800).is_some());
        assert!(go(604_801).is_none());
    }

    #[test]
    fn amz_date_round_trips_including_leap_day_and_pre_epoch() {
        for s in [
            "20130524T000000Z",
            "20240229T235959Z",
            "19691231T235959Z",
            "20261207T031500Z",
        ] {
            let t = parse_amz_date(s).unwrap();
            assert_eq!(amz_date(t), s);
        }
        assert_eq!(
            parse_amz_date("20130524T000000Z"),
            Some(Time(1_369_353_600_000))
        );
        assert_eq!(parse_amz_date("2013-05-24"), None);
        assert_eq!(parse_amz_date("20131324T000000Z"), None);
    }

    #[test]
    fn uri_encode_follows_the_documented_rules() {
        assert_eq!(uri_encode("a b/c~d.e-f_g", false), "a%20b/c~d.e-f_g");
        assert_eq!(uri_encode("a/b", true), "a%2Fb");
        assert_eq!(uri_encode("梗", false), "%E6%A2%97");
        assert_eq!(percent_decode("a%20b%E6%A2%97").as_deref(), Some("a b梗"));
        assert_eq!(percent_decode("%zz"), None);
    }
}
