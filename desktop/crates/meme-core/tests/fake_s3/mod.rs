//! 記憶體內的假 S3：PUT／GET／HEAD／LIST（ListObjectsV2）／DELETE，每個請求都驗 SigV4。
//! 驗的是「請求長相」而不是回放：從收到的方法、路徑、查詢、標頭重新算一次簽章，所以客戶端簽錯任何一個位元組都會 403。
//! 簽章用 `meme_core::cloud::sigv4`——跟客戶端同一套實作，正確性由那邊對 AWS 文件範例的測試擔保。

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Request, Response, StatusCode};
use meme_core::cloud::sigv4::{self, Signer};
use meme_core::cloud::{Addressing, CloudConfig, Secret};
use meme_core::model::Time;

pub const ACCESS_KEY: &str = "FAKEACCESSKEY0123456";
pub const SECRET: &str = "fake-secret-key-for-tests-only-0123456789";
pub const BUCKET: &str = "meme-box";
pub const REGION: &str = "auto";

struct Object {
    body: Vec<u8>,
    content_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub method: String,
    pub key: String,
    pub status: u16,
}

struct Shared {
    objects: Mutex<BTreeMap<String, Object>>,
    log: Mutex<Vec<Event>>,
    clock_skew_ms: AtomicI64,
    page_size: usize,
}

pub struct FakeS3 {
    addr: SocketAddr,
    shared: Arc<Shared>,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl FakeS3 {
    /// `page_size`：每頁最多回幾個 key，小一點才測得到 continuation token。
    pub fn start(page_size: usize) -> FakeS3 {
        let shared = Arc::new(Shared {
            objects: Mutex::new(BTreeMap::new()),
            log: Mutex::new(Vec::new()),
            clock_skew_ms: AtomicI64::new(0),
            page_size,
        });
        let (addr_tx, addr_rx) = std::sync::mpsc::channel();
        let (shutdown, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let state = shared.clone();
        let thread = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                addr_tx.send(listener.local_addr().unwrap()).unwrap();
                let app = Router::new().fallback(handle).with_state(state);
                axum::serve(listener, app)
                    .with_graceful_shutdown(async {
                        let _ = shutdown_rx.await;
                    })
                    .await
                    .unwrap();
            });
        });
        FakeS3 {
            addr: addr_rx.recv().unwrap(),
            shared,
            shutdown: Some(shutdown),
            thread: Some(thread),
        }
    }

    pub fn config(&self) -> CloudConfig {
        CloudConfig {
            endpoint: format!("http://{}", self.addr),
            bucket: BUCKET.into(),
            region: REGION.into(),
            access_key: ACCESS_KEY.into(),
            secret: Secret::new(SECRET),
            addressing: Addressing::Path,
        }
    }

    /// 讓伺服器的時鐘比真實時間快 `ms`，用來測預簽網址過期，不必真的等。
    pub fn skew_clock(&self, ms: i64) {
        self.shared.clock_skew_ms.store(ms, Ordering::SeqCst);
    }

    pub fn keys(&self) -> Vec<String> {
        self.shared
            .objects
            .lock()
            .unwrap()
            .keys()
            .cloned()
            .collect()
    }

    pub fn body(&self, key: &str) -> Option<Vec<u8>> {
        self.shared
            .objects
            .lock()
            .unwrap()
            .get(key)
            .map(|o| o.body.clone())
    }

    pub fn content_type(&self, key: &str) -> Option<String> {
        self.shared
            .objects
            .lock()
            .unwrap()
            .get(key)
            .map(|o| o.content_type.clone())
    }

    pub fn events(&self) -> Vec<Event> {
        self.shared.log.lock().unwrap().clone()
    }

    /// 成功的請求裡，方法是 `method`、key 以 `prefix` 開頭的有幾個。
    pub fn count(&self, method: &str, prefix: &str) -> usize {
        self.events()
            .iter()
            .filter(|e| e.method == method && e.key.starts_with(prefix) && e.status < 300)
            .count()
    }

    pub fn rejected(&self) -> Vec<Event> {
        self.events()
            .into_iter()
            .filter(|e| e.status >= 400 && e.status != 404)
            .collect()
    }
}

impl Drop for FakeS3 {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn xml_error(status: u16, code: &str, message: &str) -> Response<Body> {
    Response::builder()
        .status(status)
        .header("content-type", "application/xml")
        .body(Body::from(format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Error><Code>{code}</Code><Message>{message}</Message></Error>"
        )))
        .unwrap()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn split_query(raw: &str) -> Vec<(String, String)> {
    raw.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (
                sigv4::percent_decode(k).unwrap_or_default(),
                sigv4::percent_decode(v).unwrap_or_default(),
            )
        })
        .collect()
}

fn header<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name).and_then(|v| v.to_str().ok())
}

struct Auth {
    ok: bool,
    problem: Option<Response<Body>>,
}

fn deny(status: u16, code: &str, msg: &str) -> Auth {
    Auth {
        ok: false,
        problem: Some(xml_error(status, code, msg)),
    }
}

fn authenticate(
    now: Time,
    method: &str,
    path: &str,
    query: &[(String, String)],
    headers: &HeaderMap,
    body: &[u8],
) -> Auth {
    let signer_for = |access: &str, region: &str, service: &str| -> Option<Signer<'static>> {
        (access == ACCESS_KEY && region == REGION && service == "s3").then_some(Signer {
            access_key: ACCESS_KEY,
            secret: SECRET,
            region: REGION,
            service: "s3",
        })
    };
    let collect_headers = |names: &str| -> Option<Vec<(String, String)>> {
        names
            .split(';')
            .map(|n| header(headers, n).map(|v| (n.to_string(), v.to_string())))
            .collect()
    };
    let parse_credential = |c: &str| -> Option<(String, String, String, String)> {
        let mut it = c.split('/');
        let (ak, date, region, service, tail) =
            (it.next()?, it.next()?, it.next()?, it.next()?, it.next()?);
        (tail == "aws4_request" && it.next().is_none())
            .then(|| (ak.into(), date.into(), region.into(), service.into()))
    };

    if let Some(auth) = header(headers, "authorization") {
        let Some(rest) = auth.strip_prefix("AWS4-HMAC-SHA256 ") else {
            return deny(400, "AuthorizationHeaderMalformed", "algorithm");
        };
        let mut credential = None;
        let mut signed = None;
        let mut signature = None;
        for part in rest.split(',') {
            let part = part.trim();
            if let Some(v) = part.strip_prefix("Credential=") {
                credential = Some(v);
            } else if let Some(v) = part.strip_prefix("SignedHeaders=") {
                signed = Some(v);
            } else if let Some(v) = part.strip_prefix("Signature=") {
                signature = Some(v);
            }
        }
        let (Some(credential), Some(signed), Some(signature)) = (credential, signed, signature)
        else {
            return deny(400, "AuthorizationHeaderMalformed", "fields");
        };
        let Some((ak, date8, region, service)) = parse_credential(credential) else {
            return deny(400, "AuthorizationHeaderMalformed", "credential");
        };
        let Some(signer) = signer_for(&ak, &region, &service) else {
            return deny(403, "InvalidAccessKeyId", "unknown access key or scope");
        };
        let Some(amz) = header(headers, "x-amz-date") else {
            return deny(400, "AccessDenied", "x-amz-date missing");
        };
        let Some(sent_at) = sigv4::parse_amz_date(amz) else {
            return deny(400, "AccessDenied", "x-amz-date malformed");
        };
        if amz[..8] != date8 || (sent_at.0 - now.0).abs() > 900_000 {
            return deny(403, "RequestTimeTooSkewed", "date out of range");
        }
        let Some(signed_headers) = collect_headers(signed) else {
            return deny(400, "AccessDenied", "signed header missing from request");
        };
        let payload_hash = header(headers, "x-amz-content-sha256").unwrap_or("");
        let (canonical, _) =
            sigv4::canonical_request(method, path, query, &signed_headers, payload_hash);
        if signer.signature(amz, &canonical) != signature {
            return deny(403, "SignatureDoesNotMatch", "signature differs");
        }
        if payload_hash != sigv4::UNSIGNED_PAYLOAD && payload_hash != sigv4::sha256_hex(body) {
            return deny(400, "XAmzContentSHA256Mismatch", "body hash differs");
        }
        return Auth {
            ok: true,
            problem: None,
        };
    }

    let get = |name: &str| {
        query
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    let Some(signature) = get("X-Amz-Signature") else {
        return deny(403, "AccessDenied", "Access Denied");
    };
    if get("X-Amz-Algorithm") != Some("AWS4-HMAC-SHA256") || !matches!(method, "GET" | "HEAD") {
        return deny(
            400,
            "AuthorizationQueryParametersError",
            "algorithm or method",
        );
    }
    let (Some(credential), Some(amz), Some(expires), Some(signed)) = (
        get("X-Amz-Credential"),
        get("X-Amz-Date"),
        get("X-Amz-Expires"),
        get("X-Amz-SignedHeaders"),
    ) else {
        return deny(
            400,
            "AuthorizationQueryParametersError",
            "missing parameter",
        );
    };
    let (Some((ak, date8, region, service)), Some(sent_at), Ok(expires)) = (
        parse_credential(credential),
        sigv4::parse_amz_date(amz),
        expires.parse::<i64>(),
    ) else {
        return deny(
            400,
            "AuthorizationQueryParametersError",
            "malformed parameter",
        );
    };
    if !(1..=604_800).contains(&expires) || amz[..8] != date8 {
        return deny(400, "AuthorizationQueryParametersError", "expires or date");
    }
    let Some(signer) = signer_for(&ak, &region, &service) else {
        return deny(403, "InvalidAccessKeyId", "unknown access key or scope");
    };
    let Some(signed_headers) = collect_headers(signed) else {
        return deny(400, "AccessDenied", "signed header missing from request");
    };
    let unsigned_query: Vec<(String, String)> = query
        .iter()
        .filter(|(k, _)| k != "X-Amz-Signature")
        .cloned()
        .collect();
    let (canonical, _) = sigv4::canonical_request(
        method,
        path,
        &unsigned_query,
        &signed_headers,
        sigv4::UNSIGNED_PAYLOAD,
    );
    if signer.signature(amz, &canonical) != signature {
        return deny(403, "SignatureDoesNotMatch", "signature differs");
    }
    if now.0 > sent_at.0 + expires * 1000 {
        return deny(403, "AccessDenied", "Request has expired");
    }
    if sent_at.0 - now.0 > 900_000 {
        return deny(403, "AccessDenied", "Request is not yet valid");
    }
    Auth {
        ok: true,
        problem: None,
    }
}

async fn handle(State(s): State<Arc<Shared>>, req: Request<Body>) -> Response<Body> {
    let (parts, body) = req.into_parts();
    let body = axum::body::to_bytes(body, 256 * 1024 * 1024)
        .await
        .unwrap_or_default();
    let method = parts.method.as_str().to_string();
    let raw_path = parts.uri.path().to_string();
    let path = sigv4::percent_decode(&raw_path).unwrap_or_default();
    let query = split_query(parts.uri.query().unwrap_or(""));
    let now = Time(Time::now().0 + s.clock_skew_ms.load(Ordering::SeqCst));

    let key_for_log = path
        .strip_prefix(&format!("/{BUCKET}/"))
        .unwrap_or("")
        .to_string();
    let response = respond(&s, now, &method, &path, &query, &parts.headers, &body);
    s.log.lock().unwrap().push(Event {
        method,
        key: key_for_log,
        status: response.status().as_u16(),
    });
    response
}

fn respond(
    s: &Shared,
    now: Time,
    method: &str,
    path: &str,
    query: &[(String, String)],
    headers: &HeaderMap,
    body: &[u8],
) -> Response<Body> {
    let auth = authenticate(now, method, path, query, headers, body);
    if !auth.ok {
        return auth.problem.expect("沒過就有理由");
    }
    let Some(rest) = path.strip_prefix(&format!("/{BUCKET}")) else {
        return xml_error(404, "NoSuchBucket", "no such bucket");
    };
    let key = rest.strip_prefix('/').unwrap_or(rest);

    if key.is_empty() {
        return if method == "GET" && query.iter().any(|(k, v)| k == "list-type" && v == "2") {
            list(s, query)
        } else {
            xml_error(501, "NotImplemented", "only ListObjectsV2")
        };
    }
    let mut objects = s.objects.lock().unwrap();
    match method {
        "PUT" => {
            objects.insert(
                key.to_string(),
                Object {
                    body: body.to_vec(),
                    content_type: header(headers, "content-type")
                        .unwrap_or("binary/octet-stream")
                        .to_string(),
                },
            );
            Response::builder()
                .status(StatusCode::OK)
                .header("etag", format!("\"{}\"", sigv4::sha256_hex(body)))
                .body(Body::empty())
                .unwrap()
        }
        "GET" | "HEAD" => match objects.get(key) {
            None if method == "HEAD" => {
                Response::builder().status(404).body(Body::empty()).unwrap()
            }
            None => xml_error(404, "NoSuchKey", "The specified key does not exist."),
            Some(o) => {
                let b = Response::builder()
                    .status(200)
                    .header("content-type", &o.content_type)
                    .header("content-length", o.body.len());
                if method == "HEAD" {
                    b.body(Body::empty()).unwrap()
                } else {
                    b.body(Body::from(o.body.clone())).unwrap()
                }
            }
        },
        "DELETE" => {
            objects.remove(key);
            Response::builder().status(204).body(Body::empty()).unwrap()
        }
        _ => xml_error(405, "MethodNotAllowed", "method"),
    }
}

fn list(s: &Shared, query: &[(String, String)]) -> Response<Body> {
    let get = |name: &str| {
        query
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    let prefix = get("prefix").unwrap_or("");
    let after = get("continuation-token").unwrap_or("");
    let objects = s.objects.lock().unwrap();
    let matching: Vec<(&String, &Object)> = objects
        .iter()
        .filter(|(k, _)| k.starts_with(prefix) && k.as_str() > after)
        .collect();
    let page = &matching[..matching.len().min(s.page_size)];
    let truncated = matching.len() > page.len();
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><ListBucketResult><Name>{BUCKET}</Name><Prefix>{}</Prefix>\
         <KeyCount>{}</KeyCount><IsTruncated>{truncated}</IsTruncated>",
        escape(prefix),
        page.len()
    );
    for (k, o) in page {
        xml.push_str(&format!(
            "<Contents><Key>{}</Key><Size>{}</Size></Contents>",
            escape(k),
            o.body.len()
        ));
    }
    if truncated {
        xml.push_str(&format!(
            "<NextContinuationToken>{}</NextContinuationToken>",
            escape(page.last().unwrap().0)
        ));
    }
    xml.push_str("</ListBucketResult>");
    Response::builder()
        .status(200)
        .header("content-type", "application/xml")
        .body(Body::from(xml))
        .unwrap()
}
