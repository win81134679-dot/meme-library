//! 用戶端：經 HTTP 跟主機說話的 [`Peer`]，`meme sync` 與兩行程測試用。Android 照同一份協定自己實作。

use std::time::Duration;

use meme_core::model::{Change, DeviceId, Sha256};
use meme_core::sync::{
    ApplyResult, ErrorBody, LogPos, MissingBlobs, Page, PairRequest, PairResponse, Peer,
    PushRequest, PushResponse, Status, SyncError,
};
use meme_core::token::{DeviceToken, PairSecret};
use serde::de::DeserializeOwned;
use ureq::Agent;
use ureq::http::Response;

use crate::server::BLOB_BODY_MAX;

const JSON_MAX: u64 = 16 * 1024 * 1024;

fn agent() -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into()
}

fn base_url(base: &str) -> String {
    base.trim_end_matches('/').to_string()
}

fn transport(e: ureq::Error) -> SyncError {
    SyncError::Transport(e.to_string())
}

/// 把主機回的非 2xx 轉回 `SyncError`；`error` 代碼對不上就照狀態碼。
fn status_error(mut resp: Response<ureq::Body>) -> SyncError {
    let status = resp.status().as_u16();
    let body: Option<ErrorBody> = resp.body_mut().read_json().ok();
    let message = body.map_or_else(
        || format!("HTTP {status}"),
        |b| format!("{}：{}", b.error, b.message),
    );
    match status {
        401 => SyncError::Unauthorized,
        403 => SyncError::Forbidden(message),
        404 => SyncError::NotFound,
        400 | 413 | 422 => SyncError::BadRequest(message),
        _ => SyncError::Transport(message),
    }
}

fn json<T: DeserializeOwned>(mut resp: Response<ureq::Body>) -> Result<T, SyncError> {
    if !resp.status().is_success() {
        return Err(status_error(resp));
    }
    resp.body_mut()
        .with_config()
        .limit(JSON_MAX)
        .read_json()
        .map_err(|e| SyncError::Protocol(format!("回應不是預期的 JSON：{e}")))
}

/// 用 PIN 或 QR 碼的 `pair_token` 換權杖。成功回權杖與主機的裝置 id。
pub fn pair(
    base: &str,
    secret: &PairSecret,
    device: &DeviceId,
    name: &str,
) -> Result<PairResponse, SyncError> {
    let req = PairRequest::new(secret, device.clone(), name);
    let resp = agent()
        .post(format!("{}/pair", base_url(base)))
        .send_json(&req)
        .map_err(transport)?;
    json(resp)
}

pub struct HttpPeer {
    base: String,
    auth: String,
    agent: Agent,
}

impl HttpPeer {
    pub fn new(base: &str, token: &DeviceToken) -> HttpPeer {
        HttpPeer {
            base: base_url(base),
            auth: format!("Bearer {token}"),
            agent: agent(),
        }
    }

    fn get(&self, path: &str) -> Result<Response<ureq::Body>, SyncError> {
        self.agent
            .get(format!("{}{path}", self.base))
            .header("Authorization", &self.auth)
            .call()
            .map_err(transport)
    }

    fn get_bytes(&self, path: &str, limit: u64) -> Result<Option<Vec<u8>>, SyncError> {
        let mut resp = self.get(path)?;
        match resp.status().as_u16() {
            200 => resp
                .body_mut()
                .with_config()
                .limit(limit)
                .read_to_vec()
                .map(Some)
                .map_err(transport),
            404 => Ok(None),
            _ => Err(status_error(resp)),
        }
    }
}

impl Peer for HttpPeer {
    fn status(&mut self) -> Result<Status, SyncError> {
        json(self.get("/status")?)
    }

    fn pull(&mut self, since: LogPos, limit: usize) -> Result<Page, SyncError> {
        json(self.get(&format!("/changes?since={}&limit={limit}", since.0))?)
    }

    fn push(&mut self, changes: &[Change]) -> Result<Vec<ApplyResult>, SyncError> {
        let req = PushRequest {
            changes: changes.to_vec(),
        };
        let resp = self
            .agent
            .post(format!("{}/changes", self.base))
            .header("Authorization", &self.auth)
            .send_json(&req)
            .map_err(transport)?;
        Ok(json::<PushResponse>(resp)?.results)
    }

    fn get_blob(&mut self, sha: &Sha256) -> Result<Option<Vec<u8>>, SyncError> {
        self.get_bytes(&format!("/blob/{sha}"), BLOB_BODY_MAX as u64)
    }

    fn get_thumb(&mut self, sha: &Sha256) -> Result<Option<Vec<u8>>, SyncError> {
        self.get_bytes(
            &format!("/thumb/{sha}"),
            meme_core::sync::THUMB_MAX_BYTES as u64,
        )
    }

    fn missing_blobs(&mut self) -> Result<Vec<Sha256>, SyncError> {
        Ok(json::<MissingBlobs>(self.get("/blobs/missing")?)?.missing)
    }

    fn put_blob(&mut self, sha: &Sha256, bytes: &[u8]) -> Result<(), SyncError> {
        let resp = self
            .agent
            .put(format!("{}/blob/{sha}", self.base))
            .header("Authorization", &self.auth)
            .send(bytes)
            .map_err(transport)?;
        if resp.status().is_success() {
            Ok(())
        } else {
            Err(status_error(resp))
        }
    }
}
