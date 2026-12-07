//! 主機的 HTTP 外殼：解析請求、驗權杖、把 `meme_core::sync` 的結果轉成 JSON 或 HTTP 狀態碼。

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, QueryRejection};
use axum::extract::{ConnectInfo, DefaultBodyLimit, FromRequestParts, Path, Query, State};
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, RETRY_AFTER,
};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use meme_core::model::{DeviceId, Sha256, Time};
use meme_core::store::Store;
use meme_core::sync::{self, ErrorBody, LogPos, PairRequest, PairResponse, PushRequest, SyncError};
use meme_core::token::{self, DeviceToken, PairError};
use serde::Deserialize;

use crate::throttle::PairThrottle;

/// `POST /changes` 的 body 上限：500 筆 `Change` 正常不到 1 MiB，編輯文件大的留餘裕。
pub const CHANGES_BODY_MAX: usize = 8 * 1024 * 1024;
/// `PUT /blob` 的 body 上限。v1 只收圖片（GIF 最大的也在這以內），M8 的 mp4 要另外調。
pub const BLOB_BODY_MAX: usize = 64 * 1024 * 1024;

pub type Log = Box<dyn Fn(&str) + Send + Sync>;

/// 用戶端帶來新的 `Change` 或原圖時呼叫：GUI 拿它叫醒畫面重讀，不必等滑鼠動。
pub type Wake = Box<dyn Fn() + Send + Sync>;

pub struct Host {
    store: Mutex<Store>,
    log: Log,
    wake: Wake,
    throttle: Mutex<PairThrottle>,
}

impl Host {
    pub fn new(store: Store, log: Log) -> Arc<Host> {
        Host::with_wake(store, log, Box::new(|| {}))
    }

    pub fn with_wake(store: Store, log: Log, wake: Wake) -> Arc<Host> {
        Arc::new(Host {
            store: Mutex::new(store),
            log,
            wake,
            throttle: Mutex::new(PairThrottle::default()),
        })
    }

    fn throttle(&self) -> std::sync::MutexGuard<'_, PairThrottle> {
        self.throttle.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub fn router(host: Arc<Host>) -> Router {
    Router::new()
        .route("/status", get(status))
        .route("/pair", post(pair))
        .route(
            "/changes",
            get(pull)
                .post(push)
                .layer(DefaultBodyLimit::max(CHANGES_BODY_MAX)),
        )
        .route(
            "/blob/{sha}",
            get(get_blob)
                .put(put_blob)
                .layer(DefaultBodyLimit::max(BLOB_BODY_MAX)),
        )
        .route("/thumb/{sha}", get(get_thumb))
        .route("/blobs/missing", get(missing))
        .with_state(host)
}

/// 每個 listener 一個 task，直到行程結束（或測試丟掉 runtime）。
pub async fn serve(
    listeners: Vec<tokio::net::TcpListener>,
    host: Arc<Host>,
) -> std::io::Result<()> {
    let mut tasks = Vec::new();
    for listener in listeners {
        let app = router(host.clone()).into_make_service_with_connect_info::<SocketAddr>();
        tasks.push(tokio::spawn(
            async move { axum::serve(listener, app).await },
        ));
    }
    for t in tasks {
        t.await.map_err(std::io::Error::other)??;
    }
    Ok(())
}

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl ApiError {
    fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> ApiError {
        ApiError {
            status,
            code,
            message: message.into(),
        }
    }

    fn internal(host: &Host, detail: impl std::fmt::Display) -> ApiError {
        (host.log)(&format!("internal error: {detail}"));
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "電腦端出錯了，請看電腦上的紀錄",
        )
    }

    fn from_sync(host: &Host, e: SyncError) -> ApiError {
        let m = e.to_string();
        match e {
            SyncError::Unauthorized => ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized", m),
            SyncError::Forbidden(_) => ApiError::new(StatusCode::FORBIDDEN, "forbidden", m),
            SyncError::BadRequest(_) => ApiError::new(StatusCode::BAD_REQUEST, "bad_request", m),
            SyncError::TooMany { .. } => {
                ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_many", m)
            }
            SyncError::NotFound => ApiError::new(StatusCode::NOT_FOUND, "not_found", m),
            SyncError::HashMismatch { .. } => {
                ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "hash_mismatch", m)
            }
            SyncError::Protocol(_) | SyncError::Transport(_) | SyncError::Store(_) => {
                ApiError::internal(host, m)
            }
        }
    }

    fn bad_body(e: impl std::fmt::Display, status: StatusCode) -> ApiError {
        if status == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::new(status, "too_large", format!("body 太大：{e}"))
        } else {
            ApiError::new(
                StatusCode::BAD_REQUEST,
                "bad_request",
                format!("body 不合法：{e}"),
            )
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = ErrorBody {
            error: self.code.into(),
            message: self.message,
        };
        (self.status, axum::Json(body)).into_response()
    }
}

type ApiResult<T> = Result<T, ApiError>;

/// 在 blocking 執行緒上拿著庫做事：rusqlite 是同步的，一次只有一個請求碰庫。
async fn with_store<T, F>(host: &Arc<Host>, f: F) -> ApiResult<T>
where
    T: Send + 'static,
    F: FnOnce(&mut Store) -> Result<T, SyncError> + Send + 'static,
{
    let h = host.clone();
    let joined = tokio::task::spawn_blocking(move || {
        let mut store = h
            .store
            .lock()
            .map_err(|_| SyncError::Protocol("庫的鎖壞了".into()))?;
        f(&mut store)
    })
    .await;
    match joined {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(ApiError::from_sync(host, e)),
        Err(e) => Err(ApiError::internal(host, e)),
    }
}

fn client_ip(parts: &Parts) -> String {
    parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map_or_else(|| "?".into(), |c| c.0.ip().to_string())
}

fn bearer(headers: &HeaderMap) -> Option<DeviceToken> {
    headers
        .get(AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")?
        .parse()
        .ok()
}

async fn lookup(host: &Arc<Host>, token: Option<DeviceToken>) -> ApiResult<Option<DeviceId>> {
    match token {
        Some(t) => with_store(host, move |s| Ok(token::device_for_token(s, &t)?)).await,
        None => Ok(None),
    }
}

/// 帶了有效權杖的請求者。沒有就 401，並記一行 `unpaired device from <ip>`。
pub struct Authed(pub DeviceId);

impl FromRequestParts<Arc<Host>> for Authed {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, host: &Arc<Host>) -> ApiResult<Authed> {
        match lookup(host, bearer(&parts.headers)).await? {
            Some(device) => Ok(Authed(device)),
            None => {
                (host.log)(&format!("unpaired device from {}", client_ip(parts)));
                Err(ApiError::new(
                    StatusCode::UNAUTHORIZED,
                    "unauthorized",
                    SyncError::Unauthorized.to_string(),
                ))
            }
        }
    }
}

async fn status(State(host): State<Arc<Host>>, headers: HeaderMap) -> ApiResult<Response> {
    let asker = lookup(&host, bearer(&headers)).await?;
    let st = with_store(&host, move |s| sync::host_status(s, asker.as_ref())).await?;
    Ok(axum::Json(st).into_response())
}

async fn pair(
    State(host): State<Arc<Host>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<Response> {
    let ip = addr.ip();
    let throttled = host.throttle().wait(ip, Instant::now());
    if let Some(wait) = throttled {
        (host.log)(&format!("pair throttled from {ip}"));
        let secs = wait.as_secs().max(1);
        let body = ErrorBody {
            error: "too_many_attempts".into(),
            message: format!(
                "這個位址配對失敗太多次，請 {} 分鐘後再試",
                secs.div_ceil(60)
            ),
        };
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            [(RETRY_AFTER, secs.to_string())],
            axum::Json(body),
        )
            .into_response());
    }
    let body = body.map_err(|e| ApiError::bad_body(&e, e.status()))?;
    let req: PairRequest = serde_json::from_slice(&body)
        .map_err(|e| ApiError::bad_body(e, StatusCode::BAD_REQUEST))?;
    let secret = req
        .secret()
        .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, "bad_request", format!("{e}")))?;
    let device = req.device.clone();
    let result = tokio::task::spawn_blocking({
        let h = host.clone();
        move || -> Result<PairResponse, PairError> {
            let mut store = h.store.lock().map_err(|_| {
                PairError::Store(meme_core::store::StoreError::Corrupt("庫的鎖壞了".into()))
            })?;
            let token = token::redeem(&mut store, &secret, &req.device, &req.name, Time::now())?;
            Ok(PairResponse {
                token: token.to_string(),
                device: store.device().clone(),
                name: Some(store.display_name()?),
            })
        }
    })
    .await
    .map_err(|e| ApiError::internal(&host, e))?;
    match result {
        Ok(resp) => {
            host.throttle().succeeded(ip);
            (host.log)(&format!("paired {device} from {ip}"));
            Ok(axum::Json(resp).into_response())
        }
        Err(PairError::Store(e)) => Err(ApiError::internal(&host, e)),
        Err(e) => {
            // 只算真的在猜的：沒有等待中的 PIN、過期這些回應不透露任何東西，手機把 6 碼送給網段上找到的每一台電腦時也會碰到。
            if matches!(
                e,
                PairError::Wrong { .. } | PairError::Burned | PairError::UnknownPairToken
            ) {
                host.throttle().failed(ip, Instant::now());
            }
            (host.log)(&format!("pair refused from {ip}: {}", e.code()));
            Err(ApiError::new(
                StatusCode::FORBIDDEN,
                e.code(),
                e.to_string(),
            ))
        }
    }
}

#[derive(Deserialize)]
struct PullQuery {
    since: u64,
    limit: Option<usize>,
}

async fn pull(
    State(host): State<Arc<Host>>,
    Authed(who): Authed,
    q: Result<Query<PullQuery>, QueryRejection>,
) -> ApiResult<Response> {
    let Query(q) =
        q.map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, "bad_request", e.body_text()))?;
    if q.since > sync::MAX_COUNTER {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "bad_request",
            format!("since 不能超過 {}", sync::MAX_COUNTER),
        ));
    }
    let limit = q.limit.unwrap_or(sync::PAGE_MAX);
    let page = with_store(&host, move |s| {
        let page = sync::export_page(s, LogPos(q.since), limit)?;
        if !page.more {
            token::note_synced(s, &who, Time::now())?;
        }
        Ok(page)
    })
    .await?;
    Ok(axum::Json(page).into_response())
}

async fn push(
    State(host): State<Arc<Host>>,
    Authed(who): Authed,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<Response> {
    let body = body.map_err(|e| ApiError::bad_body(&e, e.status()))?;
    let req: PushRequest = serde_json::from_slice(&body)
        .map_err(|e| ApiError::bad_body(e, StatusCode::BAD_REQUEST))?;
    let from = who.clone();
    let results = with_store(&host, move |s| sync::accept_push(s, &who, &req.changes)).await?;
    let new = results
        .iter()
        .filter(|r| **r == sync::ApplyResult::New)
        .count();
    if new > 0 {
        (host.log)(&format!("received {new} changes from {from}"));
        (host.wake)();
    }
    Ok(axum::Json(sync::PushResponse { results }).into_response())
}

fn parse_sha(s: &str) -> ApiResult<Sha256> {
    s.parse()
        .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, "bad_request", format!("{e}")))
}

/// 內容定址：ETag 就是 sha256，用戶端帶著同一個 ETag 來就回 304。
fn immutable(sha: &Sha256, mime: &'static str, headers: &HeaderMap, bytes: Vec<u8>) -> Response {
    let etag = format!("\"{sha}\"");
    let cache = [
        (ETAG, etag.clone()),
        (
            CACHE_CONTROL,
            "private, max-age=31536000, immutable".to_string(),
        ),
    ];
    let matched = headers
        .get(IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim() == etag));
    if matched {
        (StatusCode::NOT_MODIFIED, cache).into_response()
    } else {
        (cache, [(CONTENT_TYPE, mime)], bytes).into_response()
    }
}

async fn get_blob(
    State(host): State<Arc<Host>>,
    _who: Authed,
    Path(sha): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let sha = parse_sha(&sha)?;
    let found = with_store(&host, move |s| {
        Ok(sync::blob_kind(s, &sha)?.map(|k| (k, s.blob_path(&sha, k))))
    })
    .await?;
    let Some((kind, path)) = found else {
        return Err(ApiError::from_sync(&host, SyncError::NotFound));
    };
    match tokio::fs::read(&path).await {
        Ok(bytes) => Ok(immutable(&sha, kind.mime(), &headers, bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(ApiError::from_sync(&host, SyncError::NotFound))
        }
        Err(e) => Err(ApiError::internal(&host, e)),
    }
}

async fn put_blob(
    State(host): State<Arc<Host>>,
    _who: Authed,
    Path(sha): Path<String>,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<Response> {
    let sha = parse_sha(&sha)?;
    let body = body.map_err(|e| ApiError::bad_body(&e, e.status()))?;
    let wrote = with_store(&host, move |s| sync::write_blob(s, &sha, &body)).await?;
    if wrote {
        (host.log)(&format!("received blob {sha}"));
        (host.wake)();
    }
    Ok(if wrote {
        StatusCode::CREATED
    } else {
        StatusCode::NO_CONTENT
    }
    .into_response())
}

async fn get_thumb(
    State(host): State<Arc<Host>>,
    _who: Authed,
    Path(sha): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let sha = parse_sha(&sha)?;
    match with_store(&host, move |s| sync::read_thumb(s, &sha)).await? {
        Some(bytes) => Ok(immutable(&sha, "image/webp", &headers, bytes)),
        None => Err(ApiError::from_sync(&host, SyncError::NotFound)),
    }
}

async fn missing(State(host): State<Arc<Host>>, Authed(who): Authed) -> ApiResult<Response> {
    let missing = with_store(&host, move |s| {
        sync::missing_blobs_added_by(s, &who, sync::MISSING_MAX)
    })
    .await?;
    Ok(axum::Json(sync::MissingBlobs { missing }).into_response())
}
