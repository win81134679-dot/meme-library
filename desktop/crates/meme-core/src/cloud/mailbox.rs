//! 信箱的配置與操作。規格在 `docs\雲端信箱.md`。
//!
//! 每個操作都從「現在雲端與本機各有什麼」推導要做的差異，不靠上一次做到哪：重跑不會重傳，
//! 中途當掉再跑會接著做完。順序是為了讓當掉的每個點都收斂：
//! 推＝先 blob 與縮圖、最後才放 `Change` 分段；收＝先把原圖落地、套用、刪信箱裡的原圖、最後才刪 `Change` 檔。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{CloudError, ObjectKey, Remote, Result};
use crate::model::{Applied, Change, DeviceId, Lamport, MemeFacts, Op, Seq, Sha256};
use crate::store::{Store, StoreError, to_i64, write_atomic};
use crate::sync::{self, LogPos};

/// 一個分段最多幾筆 `Change`。
pub const SEGMENT_MAX: usize = 500;
/// 分享連結的有效期：S3 預簽網址的上限，剛好 7 天。
pub const SHARE_TTL: Duration = Duration::from_secs(7 * 24 * 3600);

pub const CHANGES_ROOT: &str = "changes/";
pub const BLOBS_ROOT: &str = "blobs/";
pub const THUMBS_ROOT: &str = "thumbs/";
pub const INBOX_ROOT: &str = "inbox/";

/// 信箱裡每一種物件的 key。字串只在 [`MailKey::object_key`] 與 [`MailKey::parse`] 出現。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailKey {
    /// `changes/<device>/<from>-<to>.json`：電腦日誌 `from..=to` 的 `Change` 陣列。
    Segment {
        device: DeviceId,
        from: LogPos,
        to: LogPos,
    },
    Blob(Sha256),
    Thumb(Sha256),
    /// `inbox/<device>/<lamport>-<seq>.json`：手機放進來的一筆 `Change`。
    InboxChange {
        device: DeviceId,
        lamport: Lamport,
        seq: Seq,
    },
    /// `inbox/<device>/blobs/<sha256>`
    InboxBlob {
        device: DeviceId,
        sha256: Sha256,
    },
}

impl MailKey {
    pub fn object_key(&self) -> ObjectKey {
        let s = match self {
            MailKey::Segment { device, from, to } => {
                format!("{CHANGES_ROOT}{device}/{:012}-{:012}.json", from.0, to.0)
            }
            MailKey::Blob(sha) => format!("{BLOBS_ROOT}{sha}"),
            MailKey::Thumb(sha) => format!("{THUMBS_ROOT}{sha}"),
            MailKey::InboxChange {
                device,
                lamport,
                seq,
            } => format!("{INBOX_ROOT}{device}/{:020}-{:020}.json", lamport.0, seq.0),
            MailKey::InboxBlob { device, sha256 } => {
                format!("{INBOX_ROOT}{device}/blobs/{sha256}")
            }
        };
        ObjectKey::new(s).expect("信箱 key 由型別組成，一定合法")
    }

    /// 認不得的 key 回 `None`（使用者自己放進桶裡的東西、未來版本的新種類）。
    /// 數字欄位不要求補零，這樣別的實作寫的檔也讀得到。
    pub fn parse(key: &str) -> Option<MailKey> {
        if let Some(rest) = key.strip_prefix(CHANGES_ROOT) {
            let (device, file) = rest.split_once('/')?;
            let (from, to) = file.strip_suffix(".json")?.split_once('-')?;
            return Some(MailKey::Segment {
                device: device.parse().ok()?,
                from: LogPos(digits(from)?),
                to: LogPos(digits(to)?),
            });
        }
        if let Some(rest) = key.strip_prefix(BLOBS_ROOT) {
            return Some(MailKey::Blob(rest.parse().ok()?));
        }
        if let Some(rest) = key.strip_prefix(THUMBS_ROOT) {
            return Some(MailKey::Thumb(rest.parse().ok()?));
        }
        if let Some(rest) = key.strip_prefix(INBOX_ROOT) {
            let (device, file) = rest.split_once('/')?;
            let device: DeviceId = device.parse().ok()?;
            if let Some(sha) = file.strip_prefix("blobs/") {
                return Some(MailKey::InboxBlob {
                    device,
                    sha256: sha.parse().ok()?,
                });
            }
            let (lamport, seq) = file.strip_suffix(".json")?.split_once('-')?;
            return Some(MailKey::InboxChange {
                device,
                lamport: Lamport(digits(lamport)?),
                seq: Seq(digits(seq)?),
            });
        }
        None
    }
}

fn digits(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

pub fn segments_prefix(device: &DeviceId) -> String {
    format!("{CHANGES_ROOT}{device}/")
}

pub fn inbox_prefix(device: &DeviceId) -> String {
    format!("{INBOX_ROOT}{device}/")
}

pub fn inbox_blobs_prefix(device: &DeviceId) -> String {
    format!("{INBOX_ROOT}{device}/blobs/")
}

/// 這台對雲端做到哪。呼叫端存成 JSON（手機存在 App 設定裡）。
/// 游標只是省時間：弄丟了從頭來，結果一樣（`Change` 靠 `(device, seq)` 去重）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudCursor {
    /// 每台推送端的分段拉到哪個日誌位置。
    pub pulled: BTreeMap<DeviceId, LogPos>,
    /// 這台放進信箱的 `Change` 做到第幾個 seq。
    pub posted: Seq,
}

/// 日誌裡 `pos <= up_to` 的每一筆 `AddMeme` 帶的圖（同一張收到兩份 `AddMeme` 就列兩次）。
/// 推分段之前這些圖的原圖要先在雲端，所以讀日誌而不是讀 `memes` 表現在贏的那份。
fn added_facts(store: &Store, up_to: LogPos) -> std::result::Result<Vec<MemeFacts>, StoreError> {
    let mut stmt = store.conn().prepare(
        "SELECT op FROM changes WHERE pos <= ?1 AND json_extract(op, '$.type') = 'add_meme' ORDER BY pos",
    )?;
    let rows = stmt.query_map([to_i64(up_to.0)?], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for text in rows {
        if let Op::AddMeme(facts) = serde_json::from_str::<Op>(&text?)? {
            out.push(facts);
        }
    }
    Ok(out)
}

fn keys_of(remote: &dyn Remote, prefix: &str) -> Result<Vec<(Option<MailKey>, ObjectKey)>> {
    Ok(remote
        .list(prefix)?
        .into_iter()
        .map(|o| (MailKey::parse(o.key.as_str()), o.key))
        .collect())
}

fn shas_under(remote: &dyn Remote, prefix: &str) -> Result<BTreeSet<Sha256>> {
    Ok(keys_of(remote, prefix)?
        .into_iter()
        .filter_map(|(k, _)| match k {
            Some(MailKey::Blob(s) | MailKey::Thumb(s) | MailKey::InboxBlob { sha256: s, .. }) => {
                Some(s)
            }
            _ => None,
        })
        .collect())
}

fn read_verified(path: &Path, expected: &Sha256) -> Result<Vec<u8>> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(CloudError::MissingLocalBlob(*expected));
        }
        Err(e) => return Err(e.into()),
    };
    check_hash(&bytes, expected, path)?;
    Ok(bytes)
}

fn check_hash(bytes: &[u8], expected: &Sha256, origin: &Path) -> Result<()> {
    let actual = Sha256::of(bytes);
    if actual == *expected {
        Ok(())
    } else {
        Err(CloudError::HashMismatch {
            path: origin.to_path_buf(),
            expected: *expected,
            actual,
        })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PushReport {
    pub segments: usize,
    pub changes: usize,
    pub blobs_uploaded: usize,
    pub thumbs_uploaded: usize,
}

/// 電腦把庫推上去：每張圖的原圖與縮圖（雲端沒有的才傳），再把日誌裡雲端還沒有的 `Change` 分段放上去。
pub fn push(remote: &dyn Remote, store: &Store) -> Result<PushReport> {
    let up_to = sync::head(store)?;
    let mut report = PushReport::default();

    let facts = added_facts(store, up_to)?;
    if !facts.is_empty() {
        let mut have_blobs = shas_under(remote, BLOBS_ROOT)?;
        let mut have_thumbs = shas_under(remote, THUMBS_ROOT)?;
        for f in &facts {
            if !have_blobs.contains(&f.sha256) {
                let bytes = read_verified(&store.blob_path(&f.sha256, f.kind), &f.sha256)?;
                remote.put(&MailKey::Blob(f.sha256).object_key(), &bytes, f.kind.mime())?;
                have_blobs.insert(f.sha256);
                report.blobs_uploaded += 1;
            }
            if !have_thumbs.contains(&f.sha256) {
                match std::fs::read(store.thumb_path(&f.sha256)) {
                    Ok(bytes) => {
                        remote.put(&MailKey::Thumb(f.sha256).object_key(), &bytes, "image/webp")?;
                        have_thumbs.insert(f.sha256);
                        report.thumbs_uploaded += 1;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
    }

    let device = store.device();
    let mut pushed_to = keys_of(remote, &segments_prefix(device))?
        .into_iter()
        .filter_map(|(k, _)| match k {
            Some(MailKey::Segment { to, .. }) => Some(to),
            _ => None,
        })
        .max()
        .unwrap_or_default();
    loop {
        let batch = sync::changes_between(store, pushed_to, up_to, SEGMENT_MAX)?;
        let Some(&(last, _)) = batch.last() else {
            break;
        };
        let changes: Vec<&Change> = batch.iter().map(|(_, c)| c).collect();
        let key = MailKey::Segment {
            device: device.clone(),
            from: LogPos(pushed_to.0 + 1),
            to: last,
        };
        remote.put(
            &key.object_key(),
            &serde_json::to_vec(&changes)?,
            "application/json",
        )?;
        report.segments += 1;
        report.changes += changes.len();
        pushed_to = last;
    }
    Ok(report)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PullOptions {
    /// 連原圖一起拉。手機預設不拉（用到才拉，見 [`fetch_blob`]）。
    pub fetch_blobs: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PullReport {
    pub applied: usize,
    pub duplicates: usize,
    pub thumbs_fetched: usize,
    pub blobs_fetched: usize,
    pub missing_thumbs: Vec<Sha256>,
    pub missing_blobs: Vec<Sha256>,
}

/// 從雲端拉：照游標接著套用每台推送端的分段，並補上新圖的縮圖（`fetch_blobs` 時連原圖）。
/// 一段全部處理完才前進游標，所以中途失敗重跑只會重做那一段。
pub fn pull(
    remote: &dyn Remote,
    store: &mut Store,
    cursor: &mut CloudCursor,
    options: PullOptions,
) -> Result<PullReport> {
    let mut by_device: BTreeMap<DeviceId, Vec<(LogPos, LogPos, ObjectKey)>> = BTreeMap::new();
    for (parsed, key) in keys_of(remote, CHANGES_ROOT)? {
        if let Some(MailKey::Segment { device, from, to }) = parsed {
            by_device.entry(device).or_default().push((from, to, key));
        }
    }
    let mut report = PullReport::default();
    for (device, mut segments) in by_device {
        segments.sort();
        let mut have = cursor.pulled.get(&device).copied().unwrap_or_default();
        for (from, to, key) in segments {
            if to <= have {
                continue;
            }
            if from.0 > have.0 + 1 {
                return Err(CloudError::SegmentGap {
                    device,
                    have: have.0,
                    next_from: from.0,
                });
            }
            let bytes = remote
                .get(&key)?
                .ok_or_else(|| CloudError::Corrupt(format!("{key} 列得到卻讀不到")))?;
            let changes: Vec<Change> = serde_json::from_slice(&bytes)?;
            for change in &changes {
                match store.apply(change)? {
                    Applied::New => report.applied += 1,
                    Applied::Duplicate => report.duplicates += 1,
                }
                if let Op::AddMeme(facts) = &change.op {
                    fetch_thumb(remote, store, facts, &mut report)?;
                    if options.fetch_blobs {
                        match fetch_blob(remote, store, facts)? {
                            Some(true) => report.blobs_fetched += 1,
                            Some(false) => {}
                            None => report.missing_blobs.push(facts.sha256),
                        }
                    }
                }
            }
            have = to;
            cursor.pulled.insert(device.clone(), have);
        }
    }
    Ok(report)
}

fn fetch_thumb(
    remote: &dyn Remote,
    store: &Store,
    facts: &MemeFacts,
    report: &mut PullReport,
) -> Result<()> {
    let path = store.thumb_path(&facts.sha256);
    if path.is_file() {
        return Ok(());
    }
    match remote.get(&MailKey::Thumb(facts.sha256).object_key())? {
        Some(bytes) => {
            write_atomic(&path, &bytes)?;
            report.thumbs_fetched += 1;
        }
        None => report.missing_thumbs.push(facts.sha256),
    }
    Ok(())
}

/// 把一張圖的原圖拉到本機（內容雜湊對不上就不落地）。`Some(true)` 剛下載、`Some(false)` 本機本來就有、
/// `None` 雲端沒有。
pub fn fetch_blob(remote: &dyn Remote, store: &Store, facts: &MemeFacts) -> Result<Option<bool>> {
    let path = store.blob_path(&facts.sha256, facts.kind);
    if path.is_file() {
        return Ok(Some(false));
    }
    match remote.get(&MailKey::Blob(facts.sha256).object_key())? {
        Some(bytes) => {
            check_hash(&bytes, &facts.sha256, Path::new("雲端 blobs/"))?;
            write_atomic(&path, &bytes)?;
            Ok(Some(true))
        }
        None => Ok(None),
    }
}

/// 「複製分享連結」：7 天有效的預簽網址，指向雲端上的原圖。原圖還沒推上去就回 `NotInCloud`。
pub fn share_url(remote: &dyn Remote, sha256: &Sha256, ttl: Duration) -> Result<String> {
    let key = MailKey::Blob(*sha256).object_key();
    if remote.head(&key)?.is_none() {
        return Err(CloudError::NotInCloud(*sha256));
    }
    remote.presign_get(&key, ttl)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PostReport {
    pub changes: usize,
    pub blobs_uploaded: usize,
}

/// 手機端：把自己產生的、游標之後的 `Change` 放進信箱（有新圖就先放原圖）。一筆一個檔，最後才放 `Change`。
pub fn post_inbox(
    remote: &dyn Remote,
    store: &Store,
    cursor: &mut CloudCursor,
) -> Result<PostReport> {
    let device = store.device();
    let mut report = PostReport::default();
    let mut have_blobs: Option<BTreeSet<Sha256>> = None;
    loop {
        let batch = sync::own_changes_after(store, cursor.posted, SEGMENT_MAX)?;
        if batch.is_empty() {
            return Ok(report);
        }
        for change in &batch {
            if let Op::AddMeme(facts) = &change.op {
                if have_blobs.is_none() {
                    have_blobs = Some(shas_under(remote, &inbox_blobs_prefix(device))?);
                }
                let have = have_blobs.as_mut().expect("上面剛設過");
                if !have.contains(&facts.sha256) {
                    let bytes =
                        read_verified(&store.blob_path(&facts.sha256, facts.kind), &facts.sha256)?;
                    let key = MailKey::InboxBlob {
                        device: device.clone(),
                        sha256: facts.sha256,
                    };
                    remote.put(&key.object_key(), &bytes, facts.kind.mime())?;
                    have.insert(facts.sha256);
                    report.blobs_uploaded += 1;
                }
            }
            let key = MailKey::InboxChange {
                device: device.clone(),
                lamport: change.lamport,
                seq: change.seq,
            };
            remote.put(
                &key.object_key(),
                &serde_json::to_vec(change)?,
                "application/json",
            )?;
            report.changes += 1;
            cursor.posted = change.seq;
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CollectReport {
    pub applied: usize,
    pub duplicates: usize,
    pub blobs_fetched: usize,
    /// 圖的原圖還沒到信箱：留著，下次再收。
    pub deferred: usize,
    /// 檔名與內容對不上、原圖雜湊不對：留著不動，等人看。（key，原因）
    pub rejected: Vec<(String, String)>,
    /// 收進來但本機還沒有縮圖的圖，交給縮圖產生器；之後 [`push`] 會把縮圖傳上去。
    pub missing_thumbs: Vec<Sha256>,
    /// 收完還留在信箱裡的物件數。
    pub remaining: usize,
}

/// 電腦收信箱：每筆 `Change` 套用進庫、原圖落地，然後把信箱裡那份刪掉。
pub fn collect_inbox(remote: &dyn Remote, store: &mut Store) -> Result<CollectReport> {
    let listed = keys_of(remote, INBOX_ROOT)?;
    let in_inbox: BTreeSet<ObjectKey> = listed.iter().map(|(_, k)| k.clone()).collect();
    let mut changes: Vec<(DeviceId, Lamport, Seq, ObjectKey)> = listed
        .into_iter()
        .filter_map(|(parsed, key)| match parsed {
            Some(MailKey::InboxChange {
                device,
                lamport,
                seq,
            }) => Some((device, lamport, seq, key)),
            _ => None,
        })
        .collect();
    changes.sort();

    let mut report = CollectReport::default();
    for (device, lamport, seq, key) in changes {
        let Some(bytes) = remote.get(&key)? else {
            continue;
        };
        let change: Change = match serde_json::from_slice(&bytes) {
            Ok(c) => c,
            Err(e) => {
                report
                    .rejected
                    .push((key.to_string(), format!("不是 Change：{e}")));
                continue;
            }
        };
        if change.device != device || change.lamport != lamport || change.seq != seq {
            report.rejected.push((
                key.to_string(),
                "檔名的 device／lamport／seq 跟內容不一致".into(),
            ));
            continue;
        }

        let mut inbox_blob = None;
        if let Op::AddMeme(facts) = &change.op {
            let path = store.blob_path(&facts.sha256, facts.kind);
            let blob_key = MailKey::InboxBlob {
                device: device.clone(),
                sha256: facts.sha256,
            }
            .object_key();
            if !path.is_file() {
                if !in_inbox.contains(&blob_key) {
                    report.deferred += 1;
                    continue;
                }
                let Some(blob) = remote.get(&blob_key)? else {
                    report.deferred += 1;
                    continue;
                };
                if let Err(e) = check_hash(&blob, &facts.sha256, Path::new("信箱原圖")) {
                    report.rejected.push((blob_key.to_string(), e.to_string()));
                    continue;
                }
                write_atomic(&path, &blob)?;
                report.blobs_fetched += 1;
            }
            inbox_blob = Some(blob_key);
        }

        match store.apply(&change)? {
            Applied::New => report.applied += 1,
            Applied::Duplicate => report.duplicates += 1,
        }
        if let Op::AddMeme(facts) = &change.op
            && !store.thumb_path(&facts.sha256).is_file()
        {
            report.missing_thumbs.push(facts.sha256);
        }
        if let Some(blob_key) = inbox_blob {
            remote.delete(&blob_key)?;
        }
        remote.delete(&key)?;
    }
    report.remaining = remote.list(INBOX_ROOT)?.len();
    Ok(report)
}
