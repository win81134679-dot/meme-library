//! S3 相容儲存桶的 [`Remote`]。請求自己用 SigV4 簽，HTTP 走 ureq。
//!
//! 邊界在這裡：ureq 與 S3 的 XML 只出現在這個檔案，往外只有 [`CloudError`] 與領域型別。

use std::time::Duration;

use super::sigv4::{self, Signer};
use super::{Addressing, CloudConfig, CloudError, ObjectInfo, ObjectKey, Remote, Result, Secret};
use crate::model::Time;

const MAX_BODY: u64 = 512 * 1024 * 1024;

/// 拆好的 `scheme://host[:port]`。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Endpoint {
    https: bool,
    host: String,
    port: Option<u16>,
}

impl Endpoint {
    fn parse(s: &str) -> Result<Endpoint> {
        let bad = |why: &str| CloudError::Config(format!("endpoint「{s}」{why}"));
        let (https, rest) = if let Some(r) = s.strip_prefix("https://") {
            (true, r)
        } else if let Some(r) = s.strip_prefix("http://") {
            (false, r)
        } else {
            return Err(bad("要以 https:// 或 http:// 開頭"));
        };
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        if rest.is_empty() || rest.contains(['/', '?', '#', '@', ' ']) {
            return Err(bad("只能是主機名稱加選擇性的埠，不能有路徑、查詢或帳密"));
        }
        let (host, port) = match rest.rsplit_once(':') {
            Some((h, p)) => (h, Some(p.parse::<u16>().map_err(|_| bad("的埠不是數字"))?)),
            None => (rest, None),
        };
        let host_ok = !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
        if !host_ok {
            return Err(bad("的主機名稱不合法"));
        }
        let port = port.filter(|&p| p != if https { 443 } else { 80 });
        Ok(Endpoint {
            https,
            host: host.to_ascii_lowercase(),
            port,
        })
    }

    /// 請求的 `Host` 標頭值：預設埠不寫，跟 HTTP 客戶端實際送的一致，簽章才對得上。
    fn host_header(&self, subdomain: Option<&str>) -> String {
        let host = match subdomain {
            Some(b) => format!("{b}.{}", self.host),
            None => self.host.clone(),
        };
        match self.port {
            Some(p) => format!("{host}:{p}"),
            None => host,
        }
    }

    fn scheme(&self) -> &'static str {
        if self.https { "https" } else { "http" }
    }
}

/// 設定檔在邊界上驗一次：endpoint 拆得開、欄位都有填。`S3Remote::new` 與 QR 解碼共用。
fn validate(config: &CloudConfig) -> Result<Endpoint> {
    let endpoint = Endpoint::parse(&config.endpoint)?;
    let field_ok =
        |s: &str| !s.is_empty() && !s.chars().any(|c| c.is_whitespace() || c.is_control());
    if !field_ok(&config.bucket)
        || config.bucket.contains('/')
        || !field_ok(&config.region)
        || !field_ok(&config.access_key)
        || config.secret.expose().is_empty()
    {
        return Err(CloudError::Config(
            "bucket、region、access_key、secret 都要填，且不能有空白或斜線".into(),
        ));
    }
    Ok(endpoint)
}

impl CloudConfig {
    pub fn validate(&self) -> Result<()> {
        validate(self).map(|_| ())
    }
}

pub struct S3Remote {
    endpoint: Endpoint,
    bucket: String,
    region: String,
    access_key: String,
    secret: Secret,
    addressing: Addressing,
    agent: ureq::Agent,
    clock: Box<dyn Fn() -> Time + Send + Sync>,
}

/// 已簽好、可以直接送出的請求。`get`／`put` 之類只剩傳輸。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

impl S3Remote {
    pub fn new(config: &CloudConfig) -> Result<S3Remote> {
        S3Remote::with_clock(config, Time::now)
    }

    /// 測試用：換掉簽章用的時鐘。
    pub fn with_clock(
        config: &CloudConfig,
        clock: impl Fn() -> Time + Send + Sync + 'static,
    ) -> Result<S3Remote> {
        let endpoint = validate(config)?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(120)))
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .provider(ureq::tls::TlsProvider::NativeTls)
                    .build(),
            )
            .build()
            .into();
        Ok(S3Remote {
            endpoint,
            bucket: config.bucket.clone(),
            region: config.region.clone(),
            access_key: config.access_key.clone(),
            secret: config.secret.clone(),
            addressing: config.addressing,
            agent,
            clock: Box::new(clock),
        })
    }

    fn signer(&self) -> Signer<'_> {
        Signer {
            access_key: &self.access_key,
            secret: self.secret.expose(),
            region: &self.region,
            service: "s3",
        }
    }

    fn host_and_path(&self, key: Option<&ObjectKey>) -> (String, String) {
        match self.addressing {
            Addressing::Path => {
                let path = match key {
                    Some(k) => format!("/{}/{}", self.bucket, k),
                    None => format!("/{}", self.bucket),
                };
                (self.endpoint.host_header(None), path)
            }
            Addressing::VirtualHost => {
                let path = match key {
                    Some(k) => format!("/{k}"),
                    None => "/".to_string(),
                };
                (self.endpoint.host_header(Some(&self.bucket)), path)
            }
        }
    }

    /// 簽好一個請求但不送出；測試與預簽共用同一條路。
    pub fn prepare(
        &self,
        method: &'static str,
        key: Option<&ObjectKey>,
        query: &[(String, String)],
        body: &[u8],
        at: Time,
    ) -> Prepared {
        let (host, path) = self.host_and_path(key);
        let date = sigv4::amz_date(at);
        let payload_hash = sigv4::sha256_hex(body);
        let signed = [
            ("host".to_string(), host.clone()),
            ("x-amz-content-sha256".to_string(), payload_hash.clone()),
            ("x-amz-date".to_string(), date.clone()),
        ];
        let (canonical, signed_headers) =
            sigv4::canonical_request(method, &path, query, &signed, &payload_hash);
        let authorization = self
            .signer()
            .authorization(&date, &signed_headers, &canonical);
        let mut url = format!(
            "{}://{host}{}",
            self.endpoint.scheme(),
            sigv4::uri_encode(&path, false)
        );
        if !query.is_empty() {
            url.push('?');
            url.push_str(&sigv4::canonical_query(query));
        }
        Prepared {
            method,
            url,
            headers: vec![
                ("x-amz-content-sha256".into(), payload_hash),
                ("x-amz-date".into(), date),
                ("authorization".into(), authorization),
            ],
        }
    }

    /// 固定時間的預簽，給測試驗證範例向量；正式用 [`Remote::presign_get`]。
    pub fn presign_get_at(&self, key: &ObjectKey, ttl: Duration, at: Time) -> Result<String> {
        let secs = ttl.as_secs();
        let (host, path) = self.host_and_path(Some(key));
        let query = sigv4::presign_query(&self.signer(), "GET", &host, &path, &[], at, secs)
            .ok_or(CloudError::PresignTtl(secs))?;
        Ok(format!(
            "{}://{host}{}?{query}",
            self.endpoint.scheme(),
            sigv4::uri_encode(&path, false)
        ))
    }

    fn send(&self, prepared: &Prepared, body: Option<(&[u8], &str)>) -> Result<Reply> {
        let transport = |e: ureq::Error| CloudError::Transport(e.to_string());
        let mut headers = prepared.headers.clone();
        if let Some((_, ct)) = body {
            headers.push(("content-type".into(), ct.into()));
        }
        let resp = match (prepared.method, body) {
            ("PUT", Some((bytes, _))) => {
                let mut req = self.agent.put(&prepared.url);
                for (k, v) in &headers {
                    req = req.header(k, v);
                }
                req.send(bytes).map_err(transport)?
            }
            (method, _) => {
                let mut req = match method {
                    "GET" => self.agent.get(&prepared.url),
                    "HEAD" => self.agent.head(&prepared.url),
                    "DELETE" => self.agent.delete(&prepared.url),
                    other => unreachable!("沒有 {other} 這個動作"),
                };
                for (k, v) in &headers {
                    req = req.header(k, v);
                }
                req.call().map_err(transport)?
            }
        };
        let status = resp.status().as_u16();
        let content_length = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok());
        let (_, mut body) = resp.into_parts();
        let bytes = if prepared.method == "HEAD" {
            Vec::new()
        } else {
            body.with_config()
                .limit(MAX_BODY)
                .read_to_vec()
                .map_err(transport)?
        };
        Ok(Reply {
            status,
            content_length,
            body: bytes,
        })
    }

    fn call(
        &self,
        method: &'static str,
        key: Option<&ObjectKey>,
        query: &[(String, String)],
        body: Option<(&[u8], &str)>,
    ) -> Result<Reply> {
        let payload = body.map_or(&[][..], |(b, _)| b);
        let prepared = self.prepare(method, key, query, payload, (self.clock)());
        self.send(&prepared, body)
    }
}

struct Reply {
    status: u16,
    content_length: Option<u64>,
    body: Vec<u8>,
}

impl Reply {
    fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// 這個 key 不存在。`NoSuchBucket` 也是 404，但那是設定錯了，不能當成「沒有這個檔」。
    fn key_is_absent(&self) -> bool {
        self.status == 404
            && !String::from_utf8_lossy(&self.body).contains("<Code>NoSuchBucket</Code>")
    }

    fn into_error(self) -> CloudError {
        let text = String::from_utf8_lossy(&self.body);
        CloudError::Http {
            status: self.status,
            code: xml_first(&text, "Code").unwrap_or_default(),
            message: xml_first(&text, "Message").unwrap_or_default(),
        }
    }
}

impl Remote for S3Remote {
    fn put(&self, key: &ObjectKey, body: &[u8], content_type: &str) -> Result<()> {
        let reply = self.call("PUT", Some(key), &[], Some((body, content_type)))?;
        if reply.ok() {
            Ok(())
        } else {
            Err(reply.into_error())
        }
    }

    fn get(&self, key: &ObjectKey) -> Result<Option<Vec<u8>>> {
        let reply = self.call("GET", Some(key), &[], None)?;
        if reply.key_is_absent() {
            Ok(None)
        } else if reply.ok() {
            Ok(Some(reply.body))
        } else {
            Err(reply.into_error())
        }
    }

    fn head(&self, key: &ObjectKey) -> Result<Option<u64>> {
        let reply = self.call("HEAD", Some(key), &[], None)?;
        match reply.status {
            404 => Ok(None),
            _ if reply.ok() => {
                Ok(Some(reply.content_length.ok_or_else(|| {
                    CloudError::BadResponse("HEAD 沒有 Content-Length".into())
                })?))
            }
            status => Err(CloudError::Http {
                status,
                code: String::new(),
                message: "HEAD 沒有內文，看不到錯誤碼".into(),
            }),
        }
    }

    fn list(&self, prefix: &str) -> Result<Vec<ObjectInfo>> {
        let mut out = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let mut query = vec![
                ("list-type".to_string(), "2".to_string()),
                ("prefix".to_string(), prefix.to_string()),
            ];
            if let Some(t) = &token {
                query.push(("continuation-token".into(), t.clone()));
            }
            let reply = self.call("GET", None, &query, None)?;
            if !reply.ok() {
                return Err(reply.into_error());
            }
            let xml = String::from_utf8(reply.body)
                .map_err(|_| CloudError::BadResponse("清單不是 UTF-8".into()))?;
            for block in xml_blocks(&xml, "Contents") {
                let key = xml_first(block, "Key")
                    .ok_or_else(|| CloudError::BadResponse("清單項目沒有 Key".into()))?;
                let size = xml_first(block, "Size")
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| CloudError::BadResponse(format!("{key} 沒有合法的 Size")))?;
                out.push(ObjectInfo {
                    key: ObjectKey::new(key).map_err(|e| CloudError::BadResponse(e.to_string()))?,
                    size,
                });
            }
            if xml_first(&xml, "IsTruncated").as_deref() == Some("true") {
                token = Some(xml_first(&xml, "NextContinuationToken").ok_or_else(|| {
                    CloudError::BadResponse("清單說還有下一頁卻沒給 token".into())
                })?);
            } else {
                return Ok(out);
            }
        }
    }

    fn delete(&self, key: &ObjectKey) -> Result<()> {
        let reply = self.call("DELETE", Some(key), &[], None)?;
        if reply.ok() || reply.key_is_absent() {
            Ok(())
        } else {
            Err(reply.into_error())
        }
    }

    fn presign_get(&self, key: &ObjectKey, ttl: Duration) -> Result<String> {
        self.presign_get_at(key, ttl, (self.clock)())
    }
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// 第一個 `<tag>…</tag>` 的內文（已還原跳脫）。S3 的回應是扁平的，不值得拉一個 XML 剖析器。
fn xml_first(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&format!("</{tag}>"))? + start;
    Some(xml_unescape(&xml[start..end]))
}

fn xml_blocks<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        let after = &rest[i + open.len()..];
        let Some(j) = after.find(&close) else { break };
        out.push(&after[..j]);
        rest = &after[j + close.len()..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(endpoint: &str, addressing: Addressing) -> CloudConfig {
        CloudConfig {
            endpoint: endpoint.into(),
            bucket: "examplebucket".into(),
            region: "us-east-1".into(),
            access_key: "AKIAIOSFODNN7EXAMPLE".into(),
            secret: Secret::new("wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY"),
            addressing,
        }
    }

    #[test]
    fn presigned_url_matches_the_aws_documented_example() {
        // https://docs.aws.amazon.com/AmazonS3/latest/developerguide/sigv4-query-string-auth.html 〈An Example〉
        let remote =
            S3Remote::new(&config("https://s3.amazonaws.com", Addressing::VirtualHost)).unwrap();
        let at = sigv4::parse_amz_date("20130524T000000Z").unwrap();
        let url = remote
            .presign_get_at(
                &ObjectKey::new("test.txt").unwrap(),
                Duration::from_secs(86_400),
                at,
            )
            .unwrap();
        assert_eq!(
            url,
            "https://examplebucket.s3.amazonaws.com/test.txt?X-Amz-Algorithm=AWS4-HMAC-SHA256&\
             X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request&\
             X-Amz-Date=20130524T000000Z&X-Amz-Expires=86400&X-Amz-SignedHeaders=host&\
             X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"
        );
    }

    #[test]
    fn presign_is_deterministic_and_path_style_puts_the_bucket_in_the_path() {
        let remote = S3Remote::new(&config(
            "https://acct.r2.cloudflarestorage.com",
            Addressing::Path,
        ))
        .unwrap();
        let key = ObjectKey::new("blobs/ab").unwrap();
        let a = remote
            .presign_get_at(&key, Duration::from_secs(60), Time(1_000_000))
            .unwrap();
        let b = remote
            .presign_get_at(&key, Duration::from_secs(60), Time(1_000_000))
            .unwrap();
        assert_eq!(a, b);
        assert!(a.starts_with(
            "https://acct.r2.cloudflarestorage.com/examplebucket/blobs/ab?X-Amz-Algorithm="
        ));
        let c = remote
            .presign_get_at(&key, Duration::from_secs(61), Time(1_000_000))
            .unwrap();
        assert_ne!(a, c);
    }

    #[test]
    fn presign_ttl_outside_seven_days_is_an_error() {
        let remote = S3Remote::new(&config("https://s3.amazonaws.com", Addressing::Path)).unwrap();
        let key = ObjectKey::new("k").unwrap();
        let week = Duration::from_secs(604_800);
        assert!(remote.presign_get_at(&key, week, Time(0)).is_ok());
        assert!(matches!(
            remote.presign_get_at(&key, week + Duration::from_secs(1), Time(0)),
            Err(CloudError::PresignTtl(604_801))
        ));
        assert!(matches!(
            remote.presign_get_at(&key, Duration::from_millis(500), Time(0)),
            Err(CloudError::PresignTtl(0))
        ));
    }

    #[test]
    fn prepared_request_signs_the_url_it_will_send() {
        let remote = S3Remote::new(&config("http://127.0.0.1:9000", Addressing::Path)).unwrap();
        let key = ObjectKey::new("inbox/d1/blobs/x y").unwrap();
        let p = remote.prepare("GET", Some(&key), &[], b"", Time(1_369_353_600_000));
        assert_eq!(
            p.url,
            "http://127.0.0.1:9000/examplebucket/inbox/d1/blobs/x%20y"
        );
        let auth = &p
            .headers
            .iter()
            .find(|(k, _)| k == "authorization")
            .unwrap()
            .1;
        assert!(auth.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request,\
             SignedHeaders=host;x-amz-content-sha256;x-amz-date,Signature="
        ));
    }

    #[test]
    fn endpoint_parsing_rejects_what_cannot_be_signed_consistently() {
        for ok in [
            "https://s3.amazonaws.com",
            "http://localhost:9000/",
            "https://a.b.c:443",
        ] {
            assert!(Endpoint::parse(ok).is_ok(), "{ok}");
        }
        for bad in [
            "s3.amazonaws.com",
            "https://",
            "https://h/path",
            "https://h:x",
            "ftp://h",
            "https://u@h",
        ] {
            assert!(Endpoint::parse(bad).is_err(), "{bad}");
        }
        assert_eq!(
            Endpoint::parse("https://h:443").unwrap().host_header(None),
            "h"
        );
        assert_eq!(
            Endpoint::parse("http://h:9000")
                .unwrap()
                .host_header(Some("b")),
            "b.h:9000"
        );
    }

    #[test]
    fn debug_output_hides_the_secret() {
        let cfg = config("https://s3.amazonaws.com", Addressing::Path);
        let shown = format!("{cfg:?}");
        assert!(!shown.contains("wJalr"));
        assert!(shown.contains("Secret(***)"));
    }

    #[test]
    fn list_xml_is_unescaped_and_split() {
        let xml = "<ListBucketResult><IsTruncated>false</IsTruncated>\
            <Contents><Key>a&amp;b</Key><Size>3</Size></Contents>\
            <Contents><Key>c</Key><Size>0</Size></Contents></ListBucketResult>";
        let blocks = xml_blocks(xml, "Contents");
        assert_eq!(blocks.len(), 2);
        assert_eq!(xml_first(blocks[0], "Key").as_deref(), Some("a&b"));
    }
}
