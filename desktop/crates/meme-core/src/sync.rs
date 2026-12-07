//! 同步：把 `Change` 搬到另一台再套用一次。協定正本 `docs\協定.md`。
//!
//! 兩邊的角色：**主機**（電腦，`meme serve`）回答別人的請求；**用戶端**（手機、`meme sync`）主動拉與推。
//! 主機那一側的每個動作都是這裡的一個函式（`export_page`、`accept_push`、`have_from`…），HTTP 伺服器只是把它們接到路由上；
//! 用戶端的流程只有 [`run`] 一份，經過 [`Peer`] 跟對方說話。測試用 [`LocalPeer`] 把另一個 `Store` 直接當對方。
//!
//! 冪等的依據都是「現在存在的狀態」：拉的游標跟套用的那批 `Change` 在同一個交易裡寫；
//! 推之前先問對方「你有我連續到第幾筆」（[`have_from`]），不記自己推到哪。

use std::collections::BTreeSet;
use std::path::Path;

use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::model::{
    Applied, Change, DeviceId, Lamport, MediaKind, Meme, MemeFacts, MemeId, Seq, Sha256, Time,
};
use crate::pairing::PairToken;
use crate::store::{Store, StoreError, apply_in, changes_key, to_i64, to_u64, write_atomic};
use crate::token::{PairSecret, TokenParseError};

/// 協定版本，`GET /status` 的 `protocol`。
pub const PROTOCOL: u32 = 1;
/// 一頁、一次推送最多幾筆 `Change`。
pub const PAGE_MAX: usize = 500;
/// `seq`、`lamport` 的上限：Kotlin／JavaScript 的安全整數，也遠離 sqlite 的 i64 上限（`record` 要 +1）。
pub const MAX_COUNTER: u64 = (1 << 53) - 1;
/// `GET /blobs/missing` 一次最多列幾個。
pub const MISSING_MAX: usize = 1000;
/// 縮圖比這大就不收（縮圖是長邊 320px 的 webp，正常幾十 KB）。
pub const THUMB_MAX_BYTES: usize = 2 * 1024 * 1024;

/// 主機 `changes` 表的 `pos`：本機日誌順序。區網同步拉的游標、雲端信箱的分段檔名與游標都是它。
/// 跟 `Seq`（產生那台自己的流水號）不能混用。
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct LogPos(pub u64);

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("沒有配對或權杖失效")]
    Unauthorized,
    #[error("不允許：{0}")]
    Forbidden(String),
    #[error("請求不合法：{0}")]
    BadRequest(String),
    #[error("一次最多 {max} 筆，收到 {got} 筆")]
    TooMany { got: usize, max: usize },
    #[error("找不到")]
    NotFound,
    #[error("內容的 sha256 是 {actual}，跟要的 {expected} 不同")]
    HashMismatch { expected: Sha256, actual: Sha256 },
    #[error("對方回的資料不合協定：{0}")]
    Protocol(String),
    #[error("連線：{0}")]
    Transport(String),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<rusqlite::Error> for SyncError {
    fn from(e: rusqlite::Error) -> Self {
        SyncError::Store(e.into())
    }
}

impl From<std::io::Error> for SyncError {
    fn from(e: std::io::Error) -> Self {
        SyncError::Store(e.into())
    }
}

impl From<serde_json::Error> for SyncError {
    fn from(e: serde_json::Error) -> Self {
        SyncError::Store(e.into())
    }
}

type Result<T> = std::result::Result<T, SyncError>;

/// `GET /changes` 的回應。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub changes: Vec<Change>,
    /// 下次拉的 `since`：這頁最後一筆的 `pos`；空頁時等於請求的 `since`。
    pub next: LogPos,
    /// 主機目前最大的 `pos`。用戶端的游標比它大，表示主機換過庫或還原過，要從 0 重拉。
    pub head: LogPos,
    pub more: bool,
}

/// `GET /status` 的回應。沒帶有效權杖時 `paired` 是 false，`head`、`have_from_you` 是 null。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub app: String,
    pub protocol: u32,
    pub version: String,
    pub device: DeviceId,
    /// 電腦的顯示名稱（`Store::display_name`），公開：手機找到電腦、還沒配對時就能顯示。舊版電腦沒有這個欄位。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub paired: bool,
    pub head: Option<LogPos>,
    /// 主機有請求者自己的 `Change` 連續到第幾筆（`seq` 1..=n 都在）。用戶端從 n+1 開始推。
    pub have_from_you: Option<Seq>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushRequest {
    pub changes: Vec<Change>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplyResult {
    New,
    Duplicate,
}

impl From<Applied> for ApplyResult {
    fn from(a: Applied) -> Self {
        match a {
            Applied::New => ApplyResult::New,
            Applied::Duplicate => ApplyResult::Duplicate,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushResponse {
    pub results: Vec<ApplyResult>,
}

/// `POST /pair` 的 body：`pin`（電腦畫面上的 6 碼）與 `pair_token`（QR 碼裡的）恰好給一個。
/// 線上的欄位是沒驗過的字串，[`PairRequest::secret`] 把它們轉成 [`PairSecret`]。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair_token: Option<String>,
    pub device: DeviceId,
    pub name: String,
}

impl PairRequest {
    pub fn new(secret: &PairSecret, device: DeviceId, name: impl Into<String>) -> PairRequest {
        let (pin, pair_token) = match secret {
            PairSecret::Pin(p) => (Some(p.as_str().to_string()), None),
            PairSecret::PairToken(t) => (None, Some(t.expose().to_string())),
        };
        PairRequest {
            pin,
            pair_token,
            device,
            name: name.into(),
        }
    }

    pub fn secret(&self) -> std::result::Result<PairSecret, TokenParseError> {
        match (&self.pin, &self.pair_token) {
            (Some(pin), None) => Ok(PairSecret::Pin(pin.parse()?)),
            (None, Some(t)) => PairToken::new(t.as_str())
                .map(PairSecret::PairToken)
                .map_err(|_| TokenParseError::PairToken),
            _ => Err(TokenParseError::OneSecret),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairResponse {
    pub token: String,
    /// 電腦的裝置 id。
    pub device: DeviceId,
    /// 電腦的顯示名稱。舊版電腦沒有這個欄位。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingBlobs {
    pub missing: Vec<Sha256>,
}

/// 所有錯誤回應的 body：`error` 是給程式分支的代碼，`message` 是給人看的中文。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: String,
    pub message: String,
}

/// 用戶端眼中的對方。HTTP 版在 `meme-server::client`，測試用 [`LocalPeer`]。
pub trait Peer {
    fn status(&mut self) -> Result<Status>;
    fn pull(&mut self, since: LogPos, limit: usize) -> Result<Page>;
    fn push(&mut self, changes: &[Change]) -> Result<Vec<ApplyResult>>;
    fn get_blob(&mut self, sha: &Sha256) -> Result<Option<Vec<u8>>>;
    fn get_thumb(&mut self, sha: &Sha256) -> Result<Option<Vec<u8>>>;
    fn missing_blobs(&mut self) -> Result<Vec<Sha256>>;
    fn put_blob(&mut self, sha: &Sha256, bytes: &[u8]) -> Result<()>;
}

pub fn head(store: &Store) -> std::result::Result<LogPos, StoreError> {
    Ok(LogPos(to_u64(changes_key(store.conn())?)?))
}

/// 日誌裡 `since < pos <= up_to` 的 `Change`，依 `pos` 排，最多 `limit` 筆。
/// 區網的 [`export_page`] 與雲端信箱的分段都從這裡讀。
pub fn changes_between(
    store: &Store,
    since: LogPos,
    up_to: LogPos,
    limit: usize,
) -> std::result::Result<Vec<(LogPos, Change)>, StoreError> {
    let mut stmt = store.conn().prepare(
        "SELECT pos, device, seq, lamport, at, op FROM changes
         WHERE pos > ?1 AND pos <= ?2 ORDER BY pos LIMIT ?3",
    )?;
    let rows = stmt.query_map(
        params![to_i64(since.0)?, to_i64(up_to.0)?, limit as i64],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, String>(5)?,
            ))
        },
    )?;
    let mut out = Vec::new();
    for row in rows {
        let (pos, device, seq, lamport, at, op) = row?;
        out.push((
            LogPos(to_u64(pos)?),
            change_from_row(device, seq, lamport, at, &op)?,
        ));
    }
    Ok(out)
}

/// `pos > since` 的 `Change`，依 `pos` 排，最多 `limit`（上限 [`PAGE_MAX`]）筆。
pub fn export_page(store: &Store, since: LogPos, limit: usize) -> Result<Page> {
    let head = head(store)?;
    let rows = changes_between(store, since, head, limit.clamp(1, PAGE_MAX))?;
    let next = rows.last().map_or(since, |(pos, _)| *pos);
    Ok(Page {
        more: next < head,
        changes: rows.into_iter().map(|(_, c)| c).collect(),
        next,
        head,
    })
}

fn change_from_row(
    device: String,
    seq: i64,
    lamport: i64,
    at: i64,
    op: &str,
) -> std::result::Result<Change, StoreError> {
    Ok(Change {
        seq: Seq(to_u64(seq)?),
        device: device
            .parse()
            .map_err(|e| StoreError::Corrupt(format!("changes 的裝置 id：{e}")))?,
        lamport: Lamport(to_u64(lamport)?),
        at: Time(at),
        op: serde_json::from_str(op)?,
    })
}

/// 邊界上的檢查：外來的 `Change` 進庫之前一律過這裡。
pub fn check_incoming(changes: &[Change]) -> Result<()> {
    if changes.len() > PAGE_MAX {
        return Err(SyncError::TooMany {
            got: changes.len(),
            max: PAGE_MAX,
        });
    }
    for c in changes {
        if c.seq.0 == 0 || c.seq.0 > MAX_COUNTER || c.lamport.0 > MAX_COUNTER {
            return Err(SyncError::BadRequest(format!(
                "{} 的第 {} 筆：seq 要在 1..={MAX_COUNTER}、lamport 不能超過 {MAX_COUNTER}",
                c.device, c.seq.0
            )));
        }
    }
    Ok(())
}

/// 已配對的 `from` 推上來的 `Change`。只收它自己產生的：配對過的手機不能冒名寫電腦或別台的 `Change`。
pub fn accept_push(
    store: &mut Store,
    from: &DeviceId,
    changes: &[Change],
) -> Result<Vec<ApplyResult>> {
    check_incoming(changes)?;
    if let Some(c) = changes.iter().find(|c| &c.device != from) {
        return Err(SyncError::Forbidden(format!(
            "{from} 只能推自己的 Change，這筆是 {} 的",
            c.device
        )));
    }
    let tx = store
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut out = Vec::with_capacity(changes.len());
    for c in changes {
        out.push(apply_in(&tx, c)?.into());
    }
    tx.commit()?;
    Ok(out)
}

/// 這個庫有 `device` 的 `Change` 連續到第幾筆：`seq` 1..=n 全在、n+1 不在。中間有洞就停在洞前。
pub fn have_from(store: &Store, device: &DeviceId) -> Result<Seq> {
    let n: i64 = store.conn().query_row(
        "SELECT CASE
            WHEN NOT EXISTS (SELECT 1 FROM changes WHERE device = ?1 AND seq = 1) THEN 0
            ELSE (SELECT MIN(c.seq) FROM changes c WHERE c.device = ?1 AND NOT EXISTS
                    (SELECT 1 FROM changes d WHERE d.device = ?1 AND d.seq = c.seq + 1))
         END",
        [device.as_str()],
        |r| r.get(0),
    )?;
    Ok(Seq(to_u64(n)?))
}

/// `asker` 是帶了有效權杖的請求者；沒有就只回公開的欄位。
pub fn host_status(store: &Store, asker: Option<&DeviceId>) -> Result<Status> {
    let (head, have) = match asker {
        Some(d) => (Some(head(store)?), Some(have_from(store, d)?)),
        None => (None, None),
    };
    Ok(Status {
        app: "meme".into(),
        protocol: PROTOCOL,
        version: crate::VERSION.into(),
        device: store.device().clone(),
        name: Some(store.display_name()?),
        paired: asker.is_some(),
        head,
        have_from_you: have,
    })
}

/// 這個 sha256 的原圖是什麼格式（決定副檔名）；庫裡沒有任何一張圖是它就回 `None`。
pub fn blob_kind(store: &Store, sha: &Sha256) -> Result<Option<MediaKind>> {
    let facts: Option<String> = store
        .conn()
        .query_row(
            "SELECT facts FROM memes WHERE sha256 = ?1 AND facts IS NOT NULL LIMIT 1",
            [sha.to_string()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(facts
        .map(|f| serde_json::from_str::<MemeFacts>(&f))
        .transpose()?
        .map(|f| f.kind))
}

pub fn read_blob(store: &Store, sha: &Sha256) -> Result<Option<Vec<u8>>> {
    match blob_kind(store, sha)? {
        Some(kind) => read_if_exists(&store.blob_path(sha, kind)),
        None => Ok(None),
    }
}

pub fn read_thumb(store: &Store, sha: &Sha256) -> Result<Option<Vec<u8>>> {
    if blob_kind(store, sha)?.is_none() {
        return Ok(None);
    }
    read_if_exists(&store.thumb_path(sha))
}

fn read_if_exists(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// 收一份原圖：內容的 sha256 要對、庫裡要有這張圖（才知道副檔名）。已經有了就不寫，回 false。
pub fn write_blob(store: &Store, sha: &Sha256, bytes: &[u8]) -> Result<bool> {
    let actual = Sha256::of(bytes);
    if actual != *sha {
        return Err(SyncError::HashMismatch {
            expected: *sha,
            actual,
        });
    }
    let kind = blob_kind(store, sha)?.ok_or(SyncError::NotFound)?;
    let wrote = write_atomic(&store.blob_path(sha, kind), bytes)?;
    if !store.thumb_path(sha).is_file() {
        // 縮圖只是快取：做不出來（原圖解不開）時畫面改讀原圖，不讓整個上傳失敗。
        let _ = crate::ingest::rebuild_thumb(store, sha, kind);
    }
    Ok(wrote)
}

fn write_thumb(store: &Store, sha: &Sha256, bytes: &[u8]) -> Result<bool> {
    Ok(write_atomic(&store.thumb_path(sha), bytes)?)
}

/// `device` 收進來的圖裡，主機還沒有原圖的。用戶端只會被要它自己有的圖。
pub fn missing_blobs_added_by(
    store: &Store,
    device: &DeviceId,
    limit: usize,
) -> Result<Vec<Sha256>> {
    let mut out = BTreeSet::new();
    for facts in facts_where(store, "facts_device = ?1", [device.as_str()])? {
        if out.len() >= limit.min(MISSING_MAX) {
            break;
        }
        if !store.blob_path(&facts.sha256, facts.kind).is_file() {
            out.insert(facts.sha256);
        }
    }
    Ok(out.into_iter().collect())
}

fn facts_where<P: rusqlite::Params>(store: &Store, cond: &str, p: P) -> Result<Vec<MemeFacts>> {
    let mut stmt = store.conn().prepare(&format!(
        "SELECT facts FROM memes WHERE facts IS NOT NULL AND {cond} ORDER BY id"
    ))?;
    let rows = stmt.query_map(p, |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row?)?);
    }
    Ok(out)
}

/// 這個庫從 `peer` 拉到它日誌的哪個位置。
pub fn pulled_pos(store: &Store, peer: &DeviceId) -> Result<LogPos> {
    let pos: Option<i64> = store
        .conn()
        .query_row(
            "SELECT pulled_pos FROM devices WHERE id = ?1",
            [peer.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(LogPos(to_u64(pos.unwrap_or(0))?))
}

/// 套用從 `peer` 拉來的一頁，游標寫在同一個交易裡：當在任何一點，重跑都從還沒套用的那頁開始。
pub fn apply_page(store: &mut Store, peer: &DeviceId, page: &Page) -> Result<(usize, usize)> {
    check_incoming(&page.changes)?;
    let tx = store
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (mut new, mut dup) = (0, 0);
    for c in &page.changes {
        match apply_in(&tx, c)? {
            Applied::New => new += 1,
            Applied::Duplicate => dup += 1,
        }
    }
    tx.execute(
        "INSERT OR IGNORE INTO devices (id) VALUES (?1)",
        [peer.as_str()],
    )?;
    tx.execute(
        "UPDATE devices SET pulled_pos = ?1 WHERE id = ?2",
        params![to_i64(page.next.0)?, peer.as_str()],
    )?;
    tx.commit()?;
    Ok((new, dup))
}

/// 這台自己產生的、`seq > after` 的 `Change`，依 `seq` 排。區網推送與手機放雲端信箱都從這裡讀。
pub fn own_changes_after(
    store: &Store,
    after: Seq,
    limit: usize,
) -> std::result::Result<Vec<Change>, StoreError> {
    let mut stmt = store.conn().prepare(
        "SELECT device, seq, lamport, at, op FROM changes WHERE device = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
    )?;
    let rows = stmt.query_map(
        params![
            store.device().as_str(),
            to_i64(after.0)?,
            limit.min(PAGE_MAX) as i64
        ],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
            ))
        },
    )?;
    let mut out = Vec::new();
    for row in rows {
        let (device, seq, lamport, at, op) = row?;
        out.push(change_from_row(device, seq, lamport, at, &op)?);
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy)]
pub struct SyncOptions {
    /// 把本機缺的原圖全部拉下來。手機（原圖用到才拉）關掉。
    pub blobs: bool,
    pub thumbs: bool,
}

impl Default for SyncOptions {
    fn default() -> Self {
        SyncOptions {
            blobs: true,
            thumbs: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub pulled_new: usize,
    pub pulled_duplicate: usize,
    pub pushed: usize,
    pub blobs_down: usize,
    /// 本機缺、對方也沒有的原圖。
    pub blobs_unavailable: usize,
    pub thumbs_down: usize,
    pub blobs_up: usize,
}

/// 用戶端的一輪同步：拉 → 推 → 拉原圖與縮圖 → 補傳對方缺的原圖。跑完一輪兩邊的 `Change` 相同。
/// 任何一步失敗就回錯誤；已經做完的部分都已落地，重跑接著做。
pub fn run(local: &mut Store, peer: &mut dyn Peer, opts: SyncOptions) -> Result<Report> {
    let status = peer.status()?;
    if !status.paired {
        return Err(SyncError::Unauthorized);
    }
    if &status.device == local.device() {
        return Err(SyncError::Protocol(
            "對方的裝置 id 跟這個庫一樣（同一個庫，或是複製出來的庫）".into(),
        ));
    }
    let peer_dev = status.device.clone();
    let mut report = Report::default();

    let mut since = pulled_pos(local, &peer_dev)?;
    loop {
        let page = peer.pull(since, PAGE_MAX)?;
        if since > page.head {
            since = LogPos(0);
            continue;
        }
        if page.next < since || (page.more && page.next == since) || page.changes.len() > PAGE_MAX {
            return Err(SyncError::Protocol(format!(
                "頁的游標不前進：since {} → next {}，more={}",
                since.0, page.next.0, page.more
            )));
        }
        let (new, dup) = apply_page(local, &peer_dev, &page)?;
        report.pulled_new += new;
        report.pulled_duplicate += dup;
        since = page.next;
        if !page.more {
            break;
        }
    }

    let mut have = status
        .have_from_you
        .ok_or_else(|| SyncError::Protocol("已配對的 status 沒有 have_from_you".into()))?;
    loop {
        let batch = own_changes_after(local, have, PAGE_MAX)?;
        let Some(last) = batch.last() else { break };
        let results = peer.push(&batch)?;
        if results.len() != batch.len() {
            return Err(SyncError::Protocol(format!(
                "推了 {} 筆，回了 {} 個結果",
                batch.len(),
                results.len()
            )));
        }
        report.pushed += results.iter().filter(|r| **r == ApplyResult::New).count();
        have = last.seq;
    }

    if opts.blobs || opts.thumbs {
        for facts in facts_where(local, "1 = 1", params![])? {
            if opts.blobs && !local.blob_path(&facts.sha256, facts.kind).is_file() {
                match peer.get_blob(&facts.sha256)? {
                    Some(bytes) => {
                        write_blob(local, &facts.sha256, &bytes)?;
                        report.blobs_down += 1;
                    }
                    None => report.blobs_unavailable += 1,
                }
            }
            if opts.thumbs
                && !local.thumb_path(&facts.sha256).is_file()
                && let Some(bytes) = peer.get_thumb(&facts.sha256)?
                && bytes.len() <= THUMB_MAX_BYTES
                && write_thumb(local, &facts.sha256, &bytes)?
            {
                report.thumbs_down += 1;
            }
        }
    }

    loop {
        let mut uploaded = 0;
        for sha in peer.missing_blobs()? {
            if let Some(bytes) = read_blob(local, &sha)? {
                peer.put_blob(&sha, &bytes)?;
                uploaded += 1;
            }
        }
        report.blobs_up += uploaded;
        if uploaded == 0 {
            break;
        }
    }
    Ok(report)
}

/// 把另一個 `Store` 直接當成主機，走的是 HTTP 伺服器呼叫的同一組函式。
pub struct LocalPeer<'a> {
    pub host: &'a mut Store,
    /// 主機眼中的請求者（等於用戶端庫的裝置 id，相當於帶了它的權杖）。
    pub asker: DeviceId,
}

impl Peer for LocalPeer<'_> {
    fn status(&mut self) -> Result<Status> {
        host_status(self.host, Some(&self.asker))
    }
    fn pull(&mut self, since: LogPos, limit: usize) -> Result<Page> {
        export_page(self.host, since, limit)
    }
    fn push(&mut self, changes: &[Change]) -> Result<Vec<ApplyResult>> {
        accept_push(self.host, &self.asker, changes)
    }
    fn get_blob(&mut self, sha: &Sha256) -> Result<Option<Vec<u8>>> {
        read_blob(self.host, sha)
    }
    fn get_thumb(&mut self, sha: &Sha256) -> Result<Option<Vec<u8>>> {
        read_thumb(self.host, sha)
    }
    fn missing_blobs(&mut self) -> Result<Vec<Sha256>> {
        missing_blobs_added_by(self.host, &self.asker, MISSING_MAX)
    }
    fn put_blob(&mut self, sha: &Sha256, bytes: &[u8]) -> Result<()> {
        write_blob(self.host, sha, bytes).map(|_| ())
    }
}

/// `meme dump` 的一列：一張圖使用者看得到的全部（含回收區），加上原圖在不在本機。OCR 是本機的事，不列。
#[derive(Debug, Serialize)]
struct DumpMeme<'a> {
    facts: &'a MemeFacts,
    note: &'a str,
    tags: Vec<&'a str>,
    favorite: bool,
    use_count: u32,
    last_used_at: Option<Time>,
    deleted_at: Option<Time>,
    blob: bool,
}

#[derive(Debug, Serialize)]
struct DumpHeader {
    changes: u64,
    memes: usize,
    /// 有 `Op` 引用、但還沒收到 `AddMeme` 的圖。
    pending: usize,
}

/// 決定性的整庫輸出（依圖 id 排、每列一個 JSON）：兩個庫同步完，這個字串要一模一樣。
pub fn dump(store: &Store) -> Result<String> {
    let changes: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM changes", [], |r| r.get(0))?;
    let mut stmt = store.conn().prepare("SELECT id FROM memes ORDER BY id")?;
    let ids = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut memes: Vec<Meme> = Vec::new();
    let mut pending = 0;
    for id in ids {
        let id: MemeId = id
            .parse()
            .map_err(|e| StoreError::Corrupt(format!("memes 的 id：{e}")))?;
        match store.meme(id)? {
            Some(m) => memes.push(m),
            None => pending += 1,
        }
    }
    let mut out = serde_json::to_string(&DumpHeader {
        changes: to_u64(changes)?,
        memes: memes.len(),
        pending,
    })?;
    out.push('\n');
    for m in &memes {
        let line = DumpMeme {
            facts: &m.facts,
            note: &m.note,
            tags: m.tags.iter().map(|t| t.as_str()).collect(),
            favorite: m.favorite,
            use_count: m.use_count,
            last_used_at: m.last_used_at,
            deleted_at: m.deleted_at,
            blob: store.blob_path(&m.facts.sha256, m.facts.kind).is_file(),
        };
        out.push_str(&serde_json::to_string(&line)?);
        out.push('\n');
    }
    Ok(out)
}
