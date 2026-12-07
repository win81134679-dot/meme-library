//! 庫資料夾：`blobs\<sha256 前 2 碼>\<sha256>.<ext>`（原圖，內容定址）、`thumbs\<sha256>.webp`（縮圖，可重建）、
//! `library.sqlite`（WAL）。每個 API 都吃明確的路徑，預設位置只在 `settings` 決定。
//!
//! 表裡的每一列都由 `changes` 推導：`apply` 先把 `Change` 記進 `changes`，再讀出那張圖的 `MemeState`、
//! 用 `model` 的同一套規則套用、寫回，全部在同一個交易裡。

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use crate::dedup::BkTree;
use crate::model::{
    Applied, Change, DeviceId, Lamport, Lww, MediaKind, Meme, MemeFacts, MemeId, MemeState,
    OcrText, Op, PHash, Seq, Sha256, Stamp, TagId, Time,
};
use crate::tags::fold;

/// 2：`devices` 加配對權杖與同步游標、加 `pairing` 表（M5）。版本 1 沒有發佈過，所以不寫遷移。
/// 3：加 `pair_tokens` 表（QR 配對）。版本 2 的庫打開時補上這張表。
/// 4：`devices` 加 `last_sync_at`（設定頁列已配對裝置的「最後同步」）。
pub const SCHEMA_VERSION: i32 = 4;
pub const DB_FILE: &str = "library.sqlite";

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{} 不是梗圖庫（沒有 {DB_FILE}）", path.display())]
    NotALibrary { path: PathBuf },
    #[error("庫的格式版本是 {found}，這版程式只認得 {expected}")]
    SchemaVersion { found: i32, expected: i32 },
    #[error("庫裡沒有這張圖：{0}")]
    UnknownMeme(MemeId),
    #[error("庫裡的資料壞了：{0}")]
    Corrupt(String),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

type Result<T> = std::result::Result<T, StoreError>;

/// `Store::record_new_meme` 的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recorded {
    New(Box<Change>),
    Existing(MemeId),
}

const SCHEMA: &str = r#"
CREATE TABLE devices (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL DEFAULT '',
    is_self       INTEGER NOT NULL DEFAULT 0,
    token_sha256  TEXT,
    paired_at     INTEGER,
    pulled_pos    INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX devices_one_self ON devices(is_self) WHERE is_self = 1;
CREATE UNIQUE INDEX devices_token ON devices(token_sha256) WHERE token_sha256 IS NOT NULL;

CREATE TABLE pairing (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    pin         TEXT NOT NULL,
    expires_at  INTEGER NOT NULL,
    failures    INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE changes (
    pos      INTEGER PRIMARY KEY AUTOINCREMENT,
    device   TEXT NOT NULL,
    seq      INTEGER NOT NULL,
    lamport  INTEGER NOT NULL,
    at       INTEGER NOT NULL,
    op       TEXT NOT NULL,
    UNIQUE (device, seq)
);
CREATE INDEX changes_lamport ON changes(lamport);

CREATE TABLE memes (
    pos              INTEGER PRIMARY KEY,
    id               TEXT NOT NULL UNIQUE,
    facts            TEXT,
    facts_lamport    INTEGER,
    facts_device     TEXT,
    sha256           TEXT GENERATED ALWAYS AS (json_extract(facts, '$.sha256')) VIRTUAL,
    added_at         INTEGER GENERATED ALWAYS AS (json_extract(facts, '$.added_at')) VIRTUAL,
    note             TEXT NOT NULL DEFAULT '',
    note_lamport     INTEGER,
    note_device      TEXT,
    favorite         INTEGER NOT NULL DEFAULT 0,
    favorite_lamport INTEGER,
    favorite_device  TEXT,
    deleted_at       INTEGER,
    deleted_lamport  INTEGER,
    deleted_device   TEXT,
    use_count        INTEGER NOT NULL DEFAULT 0,
    last_used_at     INTEGER,
    ocr              TEXT NOT NULL DEFAULT '{"state":"not_run"}'
);
CREATE INDEX memes_sha256 ON memes(sha256);
CREATE INDEX memes_added_at ON memes(added_at);

CREATE TABLE tags (
    id    INTEGER PRIMARY KEY,
    name  TEXT NOT NULL UNIQUE
);

CREATE TABLE meme_tags (
    meme_id  TEXT NOT NULL REFERENCES memes(id),
    tag_id   INTEGER NOT NULL REFERENCES tags(id),
    present  INTEGER NOT NULL,
    lamport  INTEGER NOT NULL,
    device   TEXT NOT NULL,
    PRIMARY KEY (meme_id, tag_id)
);

CREATE VIRTUAL TABLE search USING fts5(note, ocr, tags, tokenize = 'trigram');
"#;

/// 版本 3 加的表。新庫與從版本 2 升上來的庫都跑這一段。
const SCHEMA_V3: &str = r#"
CREATE TABLE pair_tokens (
    token_sha256  TEXT PRIMARY KEY,
    expires_at    INTEGER NOT NULL
);
"#;

/// 版本 4 加的欄。新庫與從舊版升上來的庫都跑這一段。
const SCHEMA_V4: &str = r#"
ALTER TABLE devices ADD COLUMN last_sync_at INTEGER;
"#;

pub struct Store {
    dir: PathBuf,
    conn: Connection,
    device: DeviceId,
    near: Option<NearCache>,
}

/// 相似偵測用的記憶體索引。`changes_key` 是建它時 `changes` 表最後一筆的 `pos`：
/// 別的行程或同一行程的 `record`／`apply` 寫了新的 `Change`（含刪除與還原）它就對不上，下次用到時重建。
/// 只有 OCR 這類不產生 `Change` 的寫入不會讓它失效。
struct NearCache {
    tree: BkTree,
    changes_key: i64,
}

/// OCR 三態各有幾張（含回收區）。`not_run` 就是 `meme ocr --pending` 要補的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OcrCounts {
    pub not_run: u64,
    pub empty: u64,
    pub text: u64,
}

impl Store {
    /// 建一個新庫；已經是庫就直接打開（重跑不會換掉裝置 id，也不會動到資料）。
    pub fn init(dir: &Path) -> Result<Store> {
        std::fs::create_dir_all(dir.join("blobs"))?;
        std::fs::create_dir_all(dir.join("thumbs"))?;
        let mut conn = connect(&dir.join(DB_FILE))?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if user_version(&tx)? == 0 {
            tx.execute_batch(SCHEMA)?;
            tx.execute_batch(SCHEMA_V3)?;
            tx.execute_batch(SCHEMA_V4)?;
            tx.execute(
                "INSERT INTO devices (id, is_self) VALUES (?1, 1)",
                [DeviceId::generate().as_str()],
            )?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        tx.commit()?;
        upgrade(&mut conn)?;
        Store::finish(dir, conn)
    }

    pub fn open(dir: &Path) -> Result<Store> {
        let db = dir.join(DB_FILE);
        if !db.is_file() {
            return Err(StoreError::NotALibrary {
                path: dir.to_path_buf(),
            });
        }
        let mut conn = connect(&db)?;
        if user_version(&conn)? == 0 {
            return Err(StoreError::NotALibrary {
                path: dir.to_path_buf(),
            });
        }
        upgrade(&mut conn)?;
        Store::finish(dir, conn)
    }

    fn finish(dir: &Path, conn: Connection) -> Result<Store> {
        let device: String =
            conn.query_row("SELECT id FROM devices WHERE is_self = 1", [], |r| r.get(0))?;
        let device = device
            .parse()
            .map_err(|e| StoreError::Corrupt(format!("本機裝置 id：{e}")))?;
        Ok(Store {
            dir: dir.to_path_buf(),
            conn,
            device,
            near: None,
        })
    }

    /// 給 `search`、`tags`、`sync` 這類同 crate 的查詢用。
    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    /// 只給 `sync` 把一整批 `Change` 用 `apply_in` 套在同一個交易裡；
    /// 它不經過 `apply`，相似索引靠 `changes_key` 對不上自己發現要重建。
    pub(crate) fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// 這個庫自己的裝置 id，`record` 產生的 `Change` 都掛這個。
    pub fn device(&self) -> &DeviceId {
        &self.device
    }

    /// 這台給別人看的名稱：手機的 `/status`、配對回應與 QR 碼都用它。沒改過就是 Windows 的電腦名稱。
    pub fn display_name(&self) -> Result<String> {
        let name: String =
            self.conn
                .query_row("SELECT name FROM devices WHERE is_self = 1", [], |r| {
                    r.get(0)
                })?;
        Ok(if name.is_empty() {
            default_display_name()
        } else {
            name
        })
    }

    /// 改這台的名稱（去掉控制字元與前後空白、最多 64 字）；給空字串就回到預設。
    pub fn set_display_name(&mut self, name: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE devices SET name = ?1 WHERE is_self = 1",
            [crate::token::clean_name(name)],
        )?;
        Ok(())
    }

    pub fn blob_path(&self, sha256: &Sha256, kind: MediaKind) -> PathBuf {
        self.dir
            .join("blobs")
            .join(sha256.shard())
            .join(format!("{sha256}.{}", kind.ext()))
    }

    pub fn thumb_path(&self, sha256: &Sha256) -> PathBuf {
        self.dir.join("thumbs").join(format!("{sha256}.webp"))
    }

    /// 這台產生一筆新的 `Change`：seq 接著這台自己的、lamport 比收過的都大，記下並套用。
    pub fn record(&mut self, op: Op, at: Time) -> Result<Change> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let change = record_in(&tx, &self.device, op, at)?;
        tx.commit()?;
        self.near = None;
        Ok(change)
    }

    /// 收一張新圖：同一個 sha256 已經在庫裡就什麼都不寫、回那張的 id。
    /// 檢查與寫入在同一個交易裡，所以右鍵多選叫起的好幾個行程同時收同一張，庫裡也只會有一筆。
    pub fn record_new_meme(&mut self, facts: MemeFacts, at: Time) -> Result<Recorded> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(existing) = meme_by_sha256(&tx, &facts.sha256)? {
            return Ok(Recorded::Existing(existing));
        }
        let (id, phash) = (facts.id, facts.phash);
        let change = record_in(&tx, &self.device, Op::AddMeme(facts), at)?;
        tx.commit()?;
        // 沒人插隊（`changes` 只多了我們這一筆）就把新圖直接放進索引，否則丟掉重建。
        let key = changes_key(&self.conn)?;
        match self.near.as_mut() {
            Some(cache) if cache.changes_key + 1 == key => {
                cache.tree.insert(id, phash);
                cache.changes_key = key;
            }
            _ => self.near = None,
        }
        Ok(Recorded::New(Box::new(change)))
    }

    /// 庫裡（含回收區）內容跟這個 sha256 相同的圖。
    pub fn find_by_sha256(&self, sha256: &Sha256) -> Result<Option<MemeId>> {
        meme_by_sha256(&self.conn, sha256)
    }

    /// 還在庫裡（不在回收區）的每張圖的 pHash，給相似偵測比對；順序是收進來的先後。
    pub fn phashes(&self) -> Result<Vec<(MemeId, PHash)>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, json_extract(facts, '$.phash') FROM memes
             WHERE facts IS NOT NULL AND deleted_at IS NULL ORDER BY pos",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        rows.map(|row| {
            let (id, hash) = row?;
            let id = id
                .parse()
                .map_err(|e| StoreError::Corrupt(format!("圖的 id：{e}")))?;
            let hash = hash
                .parse()
                .map_err(|e| StoreError::Corrupt(format!("圖的 pHash：{e}")))?;
            Ok((id, hash))
        })
        .collect()
    }

    /// 庫裡最像 `hash` 的一張（距離 ≤ `dedup::NEAR_DISTANCE`，同距離取先收的），不含回收區。
    /// 用記憶體裡的 BK 樹，連續收很多張時不必每張掃一遍全庫（`phashes` 才是掃全庫的那個）。
    pub fn nearest_phash(&mut self, hash: PHash) -> Result<Option<(MemeId, u32)>> {
        let key = changes_key(&self.conn)?;
        if self.near.as_ref().is_none_or(|c| c.changes_key != key) {
            let mut tree = BkTree::new();
            for (id, h) in self.phashes()? {
                tree.insert(id, h);
            }
            self.near = Some(NearCache {
                tree,
                changes_key: key,
            });
        }
        Ok(self.near.as_ref().and_then(|c| c.tree.nearest(hash)))
    }

    /// 套用一筆（可能來自別台的）`Change`。同一筆 `(device, seq)` 再來一次回 `Duplicate`，什麼都不改。
    pub fn apply(&mut self, change: &Change) -> Result<Applied> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let applied = apply_in(&tx, change)?;
        tx.commit()?;
        self.near = None;
        Ok(applied)
    }

    /// 含回收區裡的；還沒收到 `AddMeme` 的回 `None`。
    pub fn meme(&self, id: MemeId) -> Result<Option<Meme>> {
        let Some(state) = load_state(&self.conn, id)? else {
            return Ok(None);
        };
        let ocr: Option<String> = self
            .conn
            .query_row(
                "SELECT ocr FROM memes WHERE id = ?1",
                [id.to_string()],
                |r| r.get(0),
            )
            .optional()?;
        let ocr = ocr
            .map(|s| serde_json::from_str(&s))
            .transpose()?
            .unwrap_or_default();
        Ok(state.view(ocr))
    }

    /// 還沒跑過 OCR 的圖（含回收區），收進來的先後順序。影片（M8）不在這裡，它沒有可以解的點陣圖。
    pub fn pending_ocr(&self) -> Result<Vec<(MemeId, Sha256, MediaKind)>> {
        let mut stmt = self.conn.prepare(
            "SELECT facts FROM memes
             WHERE facts IS NOT NULL AND json_extract(ocr, '$.state') = 'not_run'
               AND json_extract(facts, '$.kind') <> 'mp4' ORDER BY pos",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|row| {
            let facts: MemeFacts = serde_json::from_str(&row?)?;
            Ok((facts.id, facts.sha256, facts.kind))
        })
        .collect()
    }

    pub fn ocr_counts(&self) -> Result<OcrCounts> {
        let mut counts = OcrCounts::default();
        let mut stmt = self.conn.prepare(
            "SELECT json_extract(ocr, '$.state'), count(*) FROM memes WHERE facts IS NOT NULL GROUP BY 1",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (state, n) = row?;
            let n = to_u64(n)?;
            match state.as_str() {
                "not_run" => counts.not_run = n,
                "empty" => counts.empty = n,
                "text" => counts.text = n,
                other => return Err(StoreError::Corrupt(format!("不認得的 OCR 狀態 {other:?}"))),
            }
        }
        Ok(counts)
    }

    /// OCR 是本機的事，不產生 `Change`。
    pub fn set_ocr(&mut self, id: MemeId, ocr: &OcrText) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let n = tx.execute(
            "UPDATE memes SET ocr = ?1 WHERE id = ?2",
            params![serde_json::to_string(ocr)?, id.to_string()],
        )?;
        if n == 0 {
            return Err(StoreError::UnknownMeme(id));
        }
        reindex(&tx, id)?;
        tx.commit()?;
        Ok(())
    }
}

/// `changes` 最後一筆的 `pos`（空庫是 0）：相似索引的失效鍵，也是同步的日誌頭（`sync::head`）。
pub(crate) fn changes_key(db: &Connection) -> Result<i64> {
    Ok(
        db.query_row("SELECT COALESCE(MAX(pos), 0) FROM changes", [], |r| {
            r.get(0)
        })?,
    )
}

fn connect(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(StoreError::Corrupt(format!(
            "切不到 WAL 模式，目前是 {mode}"
        )));
    }
    conn.pragma_update(None, "foreign_keys", true)?;
    Ok(conn)
}

fn default_display_name() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .map(|n| crate::token::clean_name(&n))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "這台電腦".into())
}

/// 原圖、縮圖這類內容定址的檔：已經有了就不寫（回 false）；要寫就先寫同資料夾的暫存檔再改名，
/// 中途斷掉只會留下 `.part`，不會留下半張圖。暫存檔名帶亂數，兩個寫入者同時寫同一張不會互蓋暫存檔。
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<bool> {
    if path.is_file() {
        return Ok(false);
    }
    let dir = path.parent().expect("庫裡的檔一定有上層資料夾");
    std::fs::create_dir_all(dir)?;
    let mut nonce = [0u8; 8];
    crate::token::fill_random(&mut nonce);
    let part = dir.join(format!(
        "{}.{}.part",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("blob"),
        u64::from_le_bytes(nonce)
    ));
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, path)?;
    Ok(true)
}

fn user_version(conn: &Connection) -> Result<i32> {
    Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

/// 舊版的庫補到 [`SCHEMA_VERSION`]。已經是最新就不開寫入交易（打開庫不必等別的行程寫完）；
/// 要升的話在交易裡重讀版本，兩個行程同時打開同一個舊庫也只升一次。
fn upgrade(conn: &mut Connection) -> Result<()> {
    if user_version(conn)? == SCHEMA_VERSION {
        return Ok(());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    match user_version(&tx)? {
        SCHEMA_VERSION => return Ok(()),
        found @ (2 | 3) => {
            if found == 2 {
                tx.execute_batch(SCHEMA_V3)?;
            }
            tx.execute_batch(SCHEMA_V4)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        found => {
            return Err(StoreError::SchemaVersion {
                found,
                expected: SCHEMA_VERSION,
            });
        }
    }
    tx.commit()?;
    Ok(())
}

fn record_in(db: &Connection, device: &DeviceId, op: Op, at: Time) -> Result<Change> {
    let seq: i64 = db.query_row(
        "SELECT COALESCE(MAX(seq), 0) + 1 FROM changes WHERE device = ?1",
        [device.as_str()],
        |r| r.get(0),
    )?;
    let lamport: i64 = db.query_row(
        "SELECT COALESCE(MAX(lamport), 0) + 1 FROM changes",
        [],
        |r| r.get(0),
    )?;
    let change = Change {
        seq: Seq(to_u64(seq)?),
        device: device.clone(),
        lamport: Lamport(to_u64(lamport)?),
        at,
        op,
    };
    apply_in(db, &change)?;
    Ok(change)
}

fn meme_by_sha256(db: &Connection, sha256: &Sha256) -> Result<Option<MemeId>> {
    let id: Option<String> = db
        .query_row(
            "SELECT id FROM memes WHERE sha256 = ?1 ORDER BY pos LIMIT 1",
            [sha256.to_string()],
            |r| r.get(0),
        )
        .optional()?;
    id.map(|s| {
        s.parse()
            .map_err(|e| StoreError::Corrupt(format!("圖的 id：{e}")))
    })
    .transpose()
}

pub(crate) fn apply_in(db: &Connection, change: &Change) -> Result<Applied> {
    let inserted = db.execute(
        "INSERT OR IGNORE INTO changes (device, seq, lamport, at, op) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            change.device.as_str(),
            to_i64(change.seq.0)?,
            to_i64(change.lamport.0)?,
            change.at.0,
            serde_json::to_string(&change.op)?
        ],
    )?;
    if inserted == 0 {
        return Ok(Applied::Duplicate);
    }
    db.execute(
        "INSERT OR IGNORE INTO devices (id) VALUES (?1)",
        [change.device.as_str()],
    )?;
    let id = change.op.meme_id();
    let mut state = load_state(db, id)?.unwrap_or_default();
    state.apply(change);
    save_state(db, id, &state)?;
    reindex(db, id)?;
    Ok(Applied::New)
}

struct Row {
    facts: Option<String>,
    facts_stamp: (Option<i64>, Option<String>),
    note: String,
    note_stamp: (Option<i64>, Option<String>),
    favorite: bool,
    favorite_stamp: (Option<i64>, Option<String>),
    deleted_at: Option<i64>,
    deleted_stamp: (Option<i64>, Option<String>),
    use_count: i64,
    last_used_at: Option<i64>,
}

fn load_state(db: &Connection, id: MemeId) -> Result<Option<MemeState>> {
    let row = db
        .query_row(
            "SELECT facts, facts_lamport, facts_device, note, note_lamport, note_device, favorite, favorite_lamport,
                    favorite_device, deleted_at, deleted_lamport, deleted_device, use_count, last_used_at
             FROM memes WHERE id = ?1",
            [id.to_string()],
            |r| {
                Ok(Row {
                    facts: r.get(0)?,
                    facts_stamp: (r.get(1)?, r.get(2)?),
                    note: r.get(3)?,
                    note_stamp: (r.get(4)?, r.get(5)?),
                    favorite: r.get(6)?,
                    favorite_stamp: (r.get(7)?, r.get(8)?),
                    deleted_at: r.get(9)?,
                    deleted_stamp: (r.get(10)?, r.get(11)?),
                    use_count: r.get(12)?,
                    last_used_at: r.get(13)?,
                })
            },
        )
        .optional()?;
    let Some(row) = row else { return Ok(None) };

    let facts = match (row.facts, stamp(row.facts_stamp)?) {
        (Some(json), Some(s)) => Some((s, serde_json::from_str::<MemeFacts>(&json)?)),
        (None, None) => None,
        _ => {
            return Err(StoreError::Corrupt(format!(
                "{id} 的 facts 與它的 stamp 只有一個"
            )));
        }
    };
    let mut tags = std::collections::BTreeMap::new();
    let mut stmt = db.prepare(
        "SELECT t.name, mt.present, mt.lamport, mt.device FROM meme_tags mt JOIN tags t ON t.id = mt.tag_id WHERE mt.meme_id = ?1",
    )?;
    let rows = stmt.query_map([id.to_string()], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, bool>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    for row in rows {
        let (name, present, lamport, device) = row?;
        let tag: TagId = name
            .parse()
            .map_err(|e| StoreError::Corrupt(format!("標籤 {name:?}：{e}")))?;
        tags.insert(
            tag,
            Lww {
                stamp: stamp((Some(lamport), Some(device)))?,
                value: present,
            },
        );
    }
    Ok(Some(MemeState {
        facts,
        note: Lww {
            stamp: stamp(row.note_stamp)?,
            value: row.note,
        },
        favorite: Lww {
            stamp: stamp(row.favorite_stamp)?,
            value: row.favorite,
        },
        deleted_at: Lww {
            stamp: stamp(row.deleted_stamp)?,
            value: row.deleted_at.map(Time),
        },
        tags,
        use_count: u32::try_from(row.use_count)
            .map_err(|_| StoreError::Corrupt(format!("{id} 的使用次數 {}", row.use_count)))?,
        last_used_at: row.last_used_at.map(Time),
    }))
}

fn save_state(db: &Connection, id: MemeId, s: &MemeState) -> Result<()> {
    let facts = s
        .facts
        .as_ref()
        .map(|(_, f)| serde_json::to_string(f))
        .transpose()?;
    let (fl, fd) = stamp_cols(s.facts.as_ref().map(|(st, _)| st))?;
    let (nl, nd) = stamp_cols(s.note.stamp.as_ref())?;
    let (vl, vd) = stamp_cols(s.favorite.stamp.as_ref())?;
    let (dl, dd) = stamp_cols(s.deleted_at.stamp.as_ref())?;
    db.execute(
        "INSERT INTO memes (id, facts, facts_lamport, facts_device, note, note_lamport, note_device, favorite, favorite_lamport,
                            favorite_device, deleted_at, deleted_lamport, deleted_device, use_count, last_used_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT (id) DO UPDATE SET
            facts = excluded.facts, facts_lamport = excluded.facts_lamport, facts_device = excluded.facts_device,
            note = excluded.note, note_lamport = excluded.note_lamport, note_device = excluded.note_device,
            favorite = excluded.favorite, favorite_lamport = excluded.favorite_lamport, favorite_device = excluded.favorite_device,
            deleted_at = excluded.deleted_at, deleted_lamport = excluded.deleted_lamport, deleted_device = excluded.deleted_device,
            use_count = excluded.use_count, last_used_at = excluded.last_used_at",
        params![
            id.to_string(),
            facts,
            fl,
            fd,
            s.note.value,
            nl,
            nd,
            s.favorite.value,
            vl,
            vd,
            s.deleted_at.value.map(|t| t.0),
            dl,
            dd,
            s.use_count,
            s.last_used_at.map(|t| t.0),
        ],
    )?;
    db.execute("DELETE FROM meme_tags WHERE meme_id = ?1", [id.to_string()])?;
    for (tag, reg) in &s.tags {
        let (l, d) = stamp_cols(reg.stamp.as_ref())?;
        db.execute(
            "INSERT OR IGNORE INTO tags (name) VALUES (?1)",
            [tag.as_str()],
        )?;
        db.execute(
            "INSERT INTO meme_tags (meme_id, tag_id, present, lamport, device) SELECT ?1, id, ?2, ?3, ?4 FROM tags WHERE name = ?5",
            params![id.to_string(), reg.value, l, d, tag.as_str()],
        )?;
    }
    Ok(())
}

/// 全文搜尋的那一列跟著圖的 `pos` 走（`pos` 是 INTEGER PRIMARY KEY，VACUUM 不會重編）。
fn reindex(db: &Connection, id: MemeId) -> Result<()> {
    let (pos, note, ocr): (i64, String, String) = db.query_row(
        "SELECT pos, note, ocr FROM memes WHERE id = ?1",
        [id.to_string()],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let ocr: OcrText = serde_json::from_str(&ocr)?;
    let mut stmt = db.prepare(
        "SELECT t.name FROM meme_tags mt JOIN tags t ON t.id = mt.tag_id WHERE mt.meme_id = ?1 AND mt.present = 1 ORDER BY t.name",
    )?;
    let tags = stmt
        .query_map([id.to_string()], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    db.execute("DELETE FROM search WHERE rowid = ?1", [pos])?;
    db.execute(
        "INSERT INTO search (rowid, note, ocr, tags) VALUES (?1, ?2, ?3, ?4)",
        params![pos, fold(&note), fold(&ocr.plain()), fold(&tags.join("\n"))],
    )?;
    Ok(())
}

fn stamp((lamport, device): (Option<i64>, Option<String>)) -> Result<Option<Stamp>> {
    match (lamport, device) {
        (None, None) => Ok(None),
        (Some(l), Some(d)) => {
            let device = d
                .parse()
                .map_err(|e| StoreError::Corrupt(format!("stamp 的裝置 id：{e}")))?;
            Ok(Some(Stamp {
                lamport: Lamport(to_u64(l)?),
                device,
            }))
        }
        _ => Err(StoreError::Corrupt(
            "stamp 的 lamport 與裝置 id 只有一個".into(),
        )),
    }
}

fn stamp_cols(s: Option<&Stamp>) -> Result<(Option<i64>, Option<&str>)> {
    Ok(match s {
        Some(s) => (Some(to_i64(s.lamport.0)?), Some(s.device.as_str())),
        None => (None, None),
    })
}

pub(crate) fn to_i64(v: u64) -> Result<i64> {
    i64::try_from(v).map_err(|_| StoreError::Corrupt(format!("{v} 超過 sqlite 的整數範圍")))
}

pub(crate) fn to_u64(v: i64) -> Result<u64> {
    u64::try_from(v).map_err(|_| StoreError::Corrupt(format!("{v} 是負數")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Library, OcrLine, OcrRect, PHash, Source};

    fn facts(id: MemeId, sha: &str) -> MemeFacts {
        MemeFacts {
            id,
            sha256: sha.repeat(32).parse().unwrap(),
            phash: PHash(1),
            kind: MediaKind::Gif,
            width: 320,
            height: 240,
            bytes: 999,
            added_at: Time(1_765_000_000_000),
            source: Source::Clipboard,
            derived_from: None,
        }
    }

    fn change(device: &str, seq: u64, lamport: u64, op: Op) -> Change {
        Change {
            seq: Seq(seq),
            device: device.parse().unwrap(),
            lamport: Lamport(lamport),
            at: Time(lamport as i64),
            op,
        }
    }

    fn tag(s: &str) -> TagId {
        s.parse().unwrap()
    }

    #[test]
    fn init_is_idempotent_and_keeps_the_device_id() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("梗圖庫");
        let first = Store::init(&dir).unwrap().device().clone();
        let again = Store::init(&dir).unwrap();
        assert_eq!(again.device(), &first, "重跑 init 不能換裝置 id");
        assert!(dir.join("blobs").is_dir() && dir.join("thumbs").is_dir());
        let mode: String = again
            .conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        assert_eq!(Store::open(&dir).unwrap().device(), &first);
    }

    #[test]
    fn open_refuses_folders_that_are_not_libraries() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(matches!(
            Store::open(tmp.path()),
            Err(StoreError::NotALibrary { .. })
        ));
        let dir = tmp.path().join("lib");
        let store = Store::init(&dir).unwrap();
        store.conn.pragma_update(None, "user_version", 99).unwrap();
        drop(store);
        assert!(matches!(
            Store::open(&dir),
            Err(StoreError::SchemaVersion { found: 99, .. })
        ));
    }

    #[test]
    fn a_version_2_library_gets_the_pair_tokens_table_when_opened() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::init(tmp.path()).unwrap();
        let device = store.device().clone();
        store
            .conn
            .execute_batch(
                "DROP TABLE pair_tokens; ALTER TABLE devices DROP COLUMN last_sync_at;
                 PRAGMA user_version = 2;",
            )
            .unwrap();
        drop(store);
        let store = Store::open(tmp.path()).unwrap();
        assert_eq!(store.device(), &device);
        assert_eq!(user_version(&store.conn).unwrap(), SCHEMA_VERSION);
        store
            .conn
            .execute(
                "INSERT INTO pair_tokens (token_sha256, expires_at) VALUES ('x', 1)",
                [],
            )
            .unwrap();
    }

    #[test]
    fn a_version_3_library_gets_last_sync_at_and_keeps_its_pairings() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::init(tmp.path()).unwrap();
        store
            .conn
            .execute_batch(
                "ALTER TABLE devices DROP COLUMN last_sync_at;
                 INSERT INTO devices (id, name, token_sha256, paired_at) VALUES ('phone-1', 'Pixel 9', 'ab', 7);
                 PRAGMA user_version = 3;",
            )
            .unwrap();
        drop(store);
        let store = Store::open(tmp.path()).unwrap();
        assert_eq!(user_version(&store.conn).unwrap(), SCHEMA_VERSION);
        let row: (String, Option<i64>) = store
            .conn
            .query_row(
                "SELECT name, last_sync_at FROM devices WHERE id = 'phone-1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(row, ("Pixel 9".to_string(), None));
    }

    #[test]
    fn the_display_name_defaults_to_the_machine_and_can_be_renamed() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::init(tmp.path()).unwrap();
        let default = store.display_name().unwrap();
        assert!(!default.is_empty());
        store.set_display_name("  客廳的\u{7}電腦 ").unwrap();
        assert_eq!(store.display_name().unwrap(), "客廳的電腦");
        drop(store);
        let mut store = Store::open(tmp.path()).unwrap();
        assert_eq!(
            store.display_name().unwrap(),
            "客廳的電腦",
            "改的名字存在庫裡"
        );
        store.set_display_name("").unwrap();
        assert_eq!(store.display_name().unwrap(), default, "清空就回到預設");
    }

    #[test]
    fn blobs_are_sharded_by_the_first_two_hex_digits() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::init(tmp.path()).unwrap();
        let sha: Sha256 = "c3".repeat(32).parse().unwrap();
        assert_eq!(
            store.blob_path(&sha, MediaKind::Jpeg),
            tmp.path()
                .join("blobs")
                .join("c3")
                .join(format!("{sha}.jpg"))
        );
        assert_eq!(
            store.thumb_path(&sha),
            tmp.path().join("thumbs").join(format!("{sha}.webp"))
        );
    }

    #[test]
    fn store_matches_the_in_memory_model_and_survives_reopen() {
        let a = MemeId::from_parts(1_765_000_000_000, 1);
        let b = MemeId::from_parts(1_765_000_000_001, 2);
        let changes = vec![
            change(
                "phone-1",
                1,
                3,
                Op::TagAdd {
                    id: a,
                    tag: tag("早到"),
                },
            ),
            change("pc", 1, 1, Op::AddMeme(facts(a, "aa"))),
            change("pc", 2, 2, Op::AddMeme(facts(b, "bb"))),
            change(
                "pc",
                3,
                5,
                Op::SetNote {
                    id: a,
                    note: "準時下班".into(),
                },
            ),
            change(
                "phone-1",
                2,
                4,
                Op::SetNote {
                    id: a,
                    note: "比較舊".into(),
                },
            ),
            change(
                "pc",
                4,
                6,
                Op::TagAdd {
                    id: a,
                    tag: tag("加班"),
                },
            ),
            change(
                "phone-1",
                3,
                6,
                Op::TagRemove {
                    id: a,
                    tag: tag("加班"),
                },
            ),
            change("pc", 5, 7, Op::SetFavorite { id: b, on: true }),
            change(
                "pc",
                6,
                8,
                Op::Used {
                    id: b,
                    at: Time(80),
                },
            ),
            change(
                "phone-1",
                4,
                9,
                Op::Used {
                    id: b,
                    at: Time(90),
                },
            ),
            change("pc", 7, 10, Op::Delete { id: b }),
            change(
                "pc",
                6,
                8,
                Op::Used {
                    id: b,
                    at: Time(80),
                },
            ),
            change(
                "phone-1",
                5,
                11,
                Op::TagAdd {
                    id: b,
                    tag: tag("墳碑後"),
                },
            ),
        ];
        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::init(tmp.path()).unwrap();
        let mut lib = Library::default();
        for c in &changes {
            assert_eq!(store.apply(c).unwrap(), lib.apply(c), "{c:?}");
        }
        drop(store);
        let store = Store::open(tmp.path()).unwrap();
        for id in [a, b] {
            assert_eq!(store.meme(id).unwrap(), lib.meme(id), "{id}");
        }
        let b_view = store.meme(b).unwrap().unwrap();
        assert_eq!((b_view.use_count, b_view.deleted_at.is_some()), (2, true));
        assert_eq!(store.meme(MemeId::from_parts(1, 1)).unwrap(), None);
    }

    #[test]
    fn record_continues_this_devices_seq_above_every_seen_lamport() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::init(tmp.path()).unwrap();
        let id = MemeId::from_parts(1_765_000_000_000, 3);
        let first = store.record(Op::AddMeme(facts(id, "0d")), Time(1)).unwrap();
        assert_eq!((first.seq, first.lamport), (Seq(1), Lamport(1)));
        store
            .apply(&change(
                "phone-1",
                1,
                50,
                Op::SetNote {
                    id,
                    note: "手機寫的".into(),
                },
            ))
            .unwrap();
        let next = store
            .record(
                Op::SetNote {
                    id,
                    note: "電腦寫的".into(),
                },
                Time(2),
            )
            .unwrap();
        assert_eq!((next.seq, next.lamport), (Seq(2), Lamport(51)));
        assert_eq!(
            store.meme(id).unwrap().unwrap().note,
            "電腦寫的",
            "新記的一筆要蓋過收過的"
        );
        assert_eq!(store.apply(&next).unwrap(), Applied::Duplicate);
    }

    #[test]
    fn search_index_follows_note_ocr_and_tags_with_trigrams() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::init(tmp.path()).unwrap();
        let id = MemeId::from_parts(1_765_000_000_000, 4);
        let hits = |store: &Store, q: &str| -> i64 {
            store
                .conn
                .query_row(
                    "SELECT count(*) FROM search WHERE search MATCH ?1",
                    [format!("\"{q}\"")],
                    |r| r.get(0),
                )
                .unwrap()
        };
        store.record(Op::AddMeme(facts(id, "0e")), Time(1)).unwrap();
        store
            .record(
                Op::SetNote {
                    id,
                    note: "週五想準時下班".into(),
                },
                Time(2),
            )
            .unwrap();
        store
            .record(
                Op::TagAdd {
                    id,
                    tag: tag("心累到不行"),
                },
                Time(3),
            )
            .unwrap();
        let line = OcrLine {
            text: "老闆又改需求".into(),
            rect: OcrRect {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
        };
        store.set_ocr(id, &OcrText::from_lines(vec![line])).unwrap();
        assert_eq!(hits(&store, "準時下"), 1, "備註的子字串");
        assert_eq!(hits(&store, "又改需"), 1, "OCR 的子字串");
        assert_eq!(hits(&store, "累到不"), 1, "標籤的子字串");
        store
            .record(
                Op::TagRemove {
                    id,
                    tag: tag("心累到不行"),
                },
                Time(4),
            )
            .unwrap();
        assert_eq!(hits(&store, "累到不"), 0, "移除的標籤不再命中");
        assert_eq!(store.meme(id).unwrap().unwrap().ocr.plain(), "老闆又改需求");
        assert!(matches!(
            store.set_ocr(MemeId::from_parts(9, 9), &OcrText::Empty),
            Err(StoreError::UnknownMeme(_))
        ));
    }
}
