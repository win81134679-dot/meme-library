//! 梗圖庫的資料形狀。正本說明在 `docs\資料形狀.md`，改這裡要同步改那份。
//!
//! 每個會同步的改動都是一筆 [`Change`]；GUI 與 CLI 只產生 `Change`，狀態一律由 [`MemeState::apply`] 推導。
//! 記憶體裡的 [`Library`] 與 sqlite 的 `Store` 共用同一個 `MemeState::apply`，規則只有一份。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use ulid::Ulid;

use crate::edit::EditDoc;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    #[error("不是合法的梗圖 id（ULID）：{0}")]
    MemeId(String),
    #[error("sha256 要是 64 個十六進位字元：{0}")]
    Sha256(String),
    #[error("pHash 要是 16 個十六進位字元：{0}")]
    PHash(String),
    #[error("標籤去掉 # 與空白後是空的")]
    EmptyTag,
    #[error("裝置 id 只能是 1–64 個英數字或 -：{0}")]
    DeviceId(String),
}

/// 以字串收送的 newtype：JSON 裡就是 `Display` 的輸出，讀回來走 `FromStr`，壞值在邊界就擋下。
macro_rules! serde_as_string {
    ($t:ty) => {
        impl Serialize for $t {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_str(self)
            }
        }
        impl<'de> Deserialize<'de> for $t {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let s = String::deserialize(d)?;
                s.parse().map_err(serde::de::Error::custom)
            }
        }
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MemeId(Ulid);

impl MemeId {
    pub fn generate() -> MemeId {
        MemeId(Ulid::generate())
    }

    pub fn from_parts(timestamp_ms: u64, random: u128) -> MemeId {
        MemeId(Ulid::from_parts(timestamp_ms, random))
    }
}

impl fmt::Display for MemeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for MemeId {
    type Err = ParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ulid::from_string(s)
            .map(MemeId)
            .map_err(|_| ParseError::MemeId(s.to_string()))
    }
}

serde_as_string!(MemeId);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sha256([u8; 32]);

impl Sha256 {
    pub fn from_bytes(bytes: [u8; 32]) -> Sha256 {
        Sha256(bytes)
    }

    /// 內容的 sha256：收圖、同步收原圖、雲端驗原圖都用這一支。
    pub fn of(content: &[u8]) -> Sha256 {
        use sha2::Digest;
        Sha256(sha2::Sha256::digest(content).into())
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// `blobs\` 底下的子資料夾名：前 2 個十六進位字元。
    pub fn shard(&self) -> String {
        format!("{:02x}", self.0[0])
    }
}

impl fmt::Display for Sha256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

impl fmt::Debug for Sha256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sha256({self})")
    }
}

impl FromStr for Sha256 {
    type Err = ParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bad = || ParseError::Sha256(s.to_string());
        if s.len() != 64 || !s.is_ascii() {
            return Err(bad());
        }
        let mut out = [0u8; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| bad())?;
        }
        Ok(Sha256(out))
    }
}

serde_as_string!(Sha256);

/// 感知雜湊（DCT 8×8）。JSON 裡存成 16 個十六進位字元，因為大於 2^53 的整數到 Kotlin／JavaScript 會失真。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PHash(pub u64);

impl PHash {
    pub fn distance(self, other: PHash) -> u32 {
        (self.0 ^ other.0).count_ones()
    }
}

impl fmt::Display for PHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

impl FromStr for PHash {
    type Err = ParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.len() != 16 {
            return Err(ParseError::PHash(s.to_string()));
        }
        u64::from_str_radix(s, 16)
            .map(PHash)
            .map_err(|_| ParseError::PHash(s.to_string()))
    }
}

serde_as_string!(PHash);

/// 標籤就是它的名字（扁平、不分階層）。各台的 sqlite 整數 id 不一樣，所以跨裝置一律用名字認。
/// 建立時去掉開頭的 `#` 與前後空白、中間連續空白縮成一個；大小寫原樣保留。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TagId(String);

impl TagId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TagId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for TagId {
    type Err = ParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let name = s
            .trim()
            .trim_start_matches('#')
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if name.is_empty() {
            Err(ParseError::EmptyTag)
        } else {
            Ok(TagId(name))
        }
    }
}

serde_as_string!(TagId);

/// 裝置 id。衝突時 lamport 相同就比這個字串（位元組順序），大的贏。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceId(String);

impl DeviceId {
    pub fn generate() -> DeviceId {
        DeviceId(Ulid::generate().to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for DeviceId {
    type Err = ParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let ok = (1..=64).contains(&s.len())
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if ok {
            Ok(DeviceId(s.to_string()))
        } else {
            Err(ParseError::DeviceId(s.to_string()))
        }
    }
}

serde_as_string!(DeviceId);

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Lamport(pub u64);

/// 一台裝置自己產生的第幾筆 `Change`，從 1 起算。`(device, seq)` 是一筆 `Change` 的身分：收過就不再套用。
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Seq(pub u64);

/// UTC，自 1970-01-01 起的毫秒。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Time(pub i64);

impl Time {
    pub fn now() -> Time {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        Time(i64::try_from(ms).unwrap_or(i64::MAX))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Png,
    Jpeg,
    Webp,
    Gif,
    /// M8 才接；欄位先定，舊資料不用遷移。
    Mp4,
}

impl MediaKind {
    pub fn ext(self) -> &'static str {
        match self {
            MediaKind::Png => "png",
            MediaKind::Jpeg => "jpg",
            MediaKind::Webp => "webp",
            MediaKind::Gif => "gif",
            MediaKind::Mp4 => "mp4",
        }
    }

    /// HTTP 的 `Content-Type`：同步伺服器回原圖、雲端信箱上傳都用這一張表。
    pub fn mime(self) -> &'static str {
        match self {
            MediaKind::Png => "image/png",
            MediaKind::Jpeg => "image/jpeg",
            MediaKind::Webp => "image/webp",
            MediaKind::Gif => "image/gif",
            MediaKind::Mp4 => "video/mp4",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Source {
    Clipboard,
    Drop {
        original_name: String,
    },
    ShareSheet {
        from_app: String,
    },
    /// 存字串而不是 `PathBuf`：這筆會同步到 Android，那邊沒有 Windows 路徑的型別。
    File {
        path: String,
    },
    Url {
        url: String,
    },
    /// 編輯器另存的新圖；從哪張改、怎麼改的在 `MemeFacts.derived_from`。
    Editor,
}

/// 原圖像素座標的方框（OCR 引擎回的是小數）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OcrRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrLine {
    pub text: String,
    pub rect: OcrRect,
}

/// OCR 三態分開：「還沒跑」與「跑了沒字」要分得出來，`meme ocr --pending` 才知道要補哪些。
/// OCR 不同步，每台用自己的引擎跑、存在自己的庫，所以它不在 `MemeFacts` 也不在任何 `Op` 裡。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "state", content = "lines", rename_all = "snake_case")]
pub enum OcrText {
    #[default]
    NotRun,
    Empty,
    Text(Vec<OcrLine>),
}

impl OcrText {
    /// 引擎回零行時是 `Empty`，不是 `Text(vec![])`。
    pub fn from_lines(lines: Vec<OcrLine>) -> OcrText {
        if lines.is_empty() {
            OcrText::Empty
        } else {
            OcrText::Text(lines)
        }
    }

    /// 給全文搜尋用的純文字，一行一列。
    pub fn plain(&self) -> String {
        match self {
            OcrText::Text(lines) => lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            OcrText::NotRun | OcrText::Empty => String::new(),
        }
    }
}

/// 另存出來的新圖從哪張改的、怎麼改的。兩者一定一起出現，所以放在同一個型別裡。
/// 拼圖的 `from` 是第一個有圖的格子（`Base::primary`），其餘來源在 `edit_doc` 裡。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Derived {
    pub from: MemeId,
    pub edit_doc: EditDoc,
}

/// 一張圖收進來那一刻就定下、之後不會變的事實。這是 `AddMeme` 同步出去的內容。
/// 備註、標籤、收藏、使用次數、刪除不在這裡：它們由後續的 `Op` 推導，放進來會跟那些 `Op` 打架。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemeFacts {
    pub id: MemeId,
    pub sha256: Sha256,
    pub phash: PHash,
    pub kind: MediaKind,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub added_at: Time,
    pub source: Source,
    pub derived_from: Option<Derived>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Op {
    AddMeme(MemeFacts),
    SetNote {
        id: MemeId,
        note: String,
    },
    TagAdd {
        id: MemeId,
        tag: TagId,
    },
    TagRemove {
        id: MemeId,
        tag: TagId,
    },
    SetFavorite {
        id: MemeId,
        on: bool,
    },
    Used {
        id: MemeId,
        at: Time,
    },
    /// 軟刪：進回收區。墳碑之後的改動照存，只是不顯示；`Restore` 還原後就看得到。
    Delete {
        id: MemeId,
    },
    Restore {
        id: MemeId,
    },
}

impl Op {
    pub fn meme_id(&self) -> MemeId {
        match self {
            Op::AddMeme(f) => f.id,
            Op::SetNote { id, .. }
            | Op::TagAdd { id, .. }
            | Op::TagRemove { id, .. }
            | Op::SetFavorite { id, .. }
            | Op::Used { id, .. }
            | Op::Delete { id }
            | Op::Restore { id } => *id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub seq: Seq,
    pub device: DeviceId,
    pub lamport: Lamport,
    pub at: Time,
    pub op: Op,
}

impl Change {
    pub fn stamp(&self) -> Stamp {
        Stamp {
            lamport: self.lamport,
            device: self.device.clone(),
        }
    }
}

/// 衝突時比大小用：先比 lamport，相同再比裝置 id 字串。欄位順序就是比較順序（derive 的 `Ord`）。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stamp {
    pub lamport: Lamport,
    pub device: DeviceId,
}

/// 最後寫入者贏的暫存器。還沒有人寫過時 `stamp` 是 `None`，任何一筆都會蓋過預設值。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Lww<T> {
    pub stamp: Option<Stamp>,
    pub value: T,
}

impl<T> Lww<T> {
    pub fn set(&mut self, stamp: &Stamp, value: T) {
        if self.stamp.as_ref().is_none_or(|s| stamp > s) {
            self.stamp = Some(stamp.clone());
            self.value = value;
        }
    }
}

/// 一張圖由 `Change` 推導出來的完整狀態（含衝突判斷要用的 stamp）。
/// `facts` 可以是 `None`：同步時引用它的 `Op` 可能比 `AddMeme` 先到，先記著，等 `AddMeme` 到了才看得到這張圖。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MemeState {
    pub facts: Option<(Stamp, MemeFacts)>,
    pub note: Lww<String>,
    pub favorite: Lww<bool>,
    pub deleted_at: Lww<Option<Time>>,
    /// 每個標籤一個暫存器，`false` 是被移除過；留著才擋得住晚到的舊 `TagAdd`。
    pub tags: BTreeMap<TagId, Lww<bool>>,
    pub use_count: u32,
    pub last_used_at: Option<Time>,
}

impl MemeState {
    /// 套用一筆指向這張圖的 `Change`。重放同一筆是否會重複計算由呼叫端以 `(device, seq)` 擋掉；
    /// 除了 `Used` 的累計之外，這裡的每條規則本身就與順序無關。
    pub fn apply(&mut self, change: &Change) {
        let stamp = change.stamp();
        match &change.op {
            Op::AddMeme(facts) => {
                // 同一個 id 理論上只會加一次；真的出現兩份時留 stamp 小的那份，兩台才會選到同一份。
                if self.facts.as_ref().is_none_or(|(s, _)| stamp < *s) {
                    self.facts = Some((stamp, facts.clone()));
                }
            }
            Op::SetNote { note, .. } => self.note.set(&stamp, note.clone()),
            Op::TagAdd { tag, .. } => self.tags.entry(tag.clone()).or_default().set(&stamp, true),
            Op::TagRemove { tag, .. } => {
                self.tags.entry(tag.clone()).or_default().set(&stamp, false)
            }
            Op::SetFavorite { on, .. } => self.favorite.set(&stamp, *on),
            Op::Used { at, .. } => {
                self.use_count = self.use_count.saturating_add(1);
                self.last_used_at = self.last_used_at.max(Some(*at));
            }
            Op::Delete { .. } => self.deleted_at.set(&stamp, Some(change.at)),
            Op::Restore { .. } => self.deleted_at.set(&stamp, None),
        }
    }

    /// 畫面與 CLI 看到的樣子；還沒收到 `AddMeme` 的回 `None`。
    pub fn view(&self, ocr: OcrText) -> Option<Meme> {
        let (_, facts) = self.facts.as_ref()?;
        Some(Meme {
            facts: facts.clone(),
            note: self.note.value.clone(),
            tags: self
                .tags
                .iter()
                .filter(|(_, r)| r.value)
                .map(|(t, _)| t.clone())
                .collect(),
            favorite: self.favorite.value,
            use_count: self.use_count,
            last_used_at: self.last_used_at,
            deleted_at: self.deleted_at.value,
            ocr,
        })
    }
}

/// 一張圖給人看的樣子。
#[derive(Debug, Clone, PartialEq)]
pub struct Meme {
    pub facts: MemeFacts,
    pub note: String,
    pub tags: BTreeSet<TagId>,
    pub favorite: bool,
    pub use_count: u32,
    pub last_used_at: Option<Time>,
    pub deleted_at: Option<Time>,
    pub ocr: OcrText,
}

impl Meme {
    pub fn id(&self) -> MemeId {
        self.facts.id
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    New,
    /// 這筆 `(device, seq)` 收過了，什麼都沒改。
    Duplicate,
}

/// 記憶體裡的庫：測試、同步的參考模型。持久化的版本是 `Store`，兩者套用同一個 `MemeState::apply`。
#[derive(Debug, Clone, Default)]
pub struct Library {
    memes: BTreeMap<MemeId, MemeState>,
    seen: BTreeSet<(DeviceId, Seq)>,
    ocr: BTreeMap<MemeId, OcrText>,
    clock: Lamport,
}

impl Library {
    pub fn apply(&mut self, change: &Change) -> Applied {
        if !self.seen.insert((change.device.clone(), change.seq)) {
            return Applied::Duplicate;
        }
        self.clock = self.clock.max(change.lamport);
        self.memes
            .entry(change.op.meme_id())
            .or_default()
            .apply(change);
        Applied::New
    }

    /// 收過的最大 lamport；這台下一筆用它加一。
    pub fn clock(&self) -> Lamport {
        self.clock
    }

    /// 含回收區裡的。
    pub fn meme(&self, id: MemeId) -> Option<Meme> {
        self.memes
            .get(&id)?
            .view(self.ocr.get(&id).cloned().unwrap_or_default())
    }

    pub fn visible(&self) -> Vec<Meme> {
        self.all().filter(|m| m.deleted_at.is_none()).collect()
    }

    pub fn trash(&self) -> Vec<Meme> {
        self.all().filter(|m| m.deleted_at.is_some()).collect()
    }

    /// OCR 是本機的事，不經過 `Change`。
    pub fn set_ocr(&mut self, id: MemeId, ocr: OcrText) {
        self.ocr.insert(id, ocr);
    }

    fn all(&self) -> impl Iterator<Item = Meme> + '_ {
        self.memes.keys().filter_map(|id| self.meme(*id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(s: &str) -> DeviceId {
        s.parse().unwrap()
    }

    fn tag(s: &str) -> TagId {
        s.parse().unwrap()
    }

    fn facts(id: MemeId) -> MemeFacts {
        MemeFacts {
            id,
            sha256: "ab".repeat(32).parse().unwrap(),
            phash: PHash(0xF0F0_0000_FFFF_1234),
            kind: MediaKind::Png,
            width: 640,
            height: 480,
            bytes: 12_345,
            added_at: Time(1_765_000_000_000),
            source: Source::Drop {
                original_name: "下班.png".into(),
            },
            derived_from: None,
        }
    }

    fn change(device: &str, seq: u64, lamport: u64, op: Op) -> Change {
        Change {
            seq: Seq(seq),
            device: dev(device),
            lamport: Lamport(lamport),
            at: Time(1_765_000_000_000 + lamport as i64),
            op,
        }
    }

    fn lib_with_meme() -> (Library, MemeId) {
        let id = MemeId::from_parts(1_765_000_000_000, 7);
        let mut lib = Library::default();
        assert_eq!(
            lib.apply(&change("pc", 1, 1, Op::AddMeme(facts(id)))),
            Applied::New
        );
        (lib, id)
    }

    #[test]
    fn every_op_survives_a_json_round_trip() {
        let id = MemeId::from_parts(1_765_000_000_000, 42);
        let mut derived = facts(MemeId::generate());
        derived.derived_from = Some(Derived {
            from: id,
            edit_doc: crate::edit::EditDoc::new(
                crate::edit::Base::Single { meme: id },
                vec![crate::edit::EditOp::AddText(crate::edit::TextLayer::new(
                    crate::edit::LayerId(0),
                    "加班",
                ))],
            )
            .unwrap(),
        });
        derived.source = Source::Url {
            url: "https://example.com/a.png".into(),
        };
        let ops = vec![
            Op::AddMeme(facts(id)),
            Op::AddMeme(derived),
            Op::SetNote {
                id,
                note: "週五下午".into(),
            },
            Op::TagAdd {
                id,
                tag: tag("加班"),
            },
            Op::TagRemove {
                id,
                tag: tag("心累"),
            },
            Op::SetFavorite { id, on: true },
            Op::Used { id, at: Time(5) },
            Op::Delete { id },
            Op::Restore { id },
        ];
        for (i, op) in ops.into_iter().enumerate() {
            let c = change("phone-1", i as u64 + 1, 10 + i as u64, op);
            let json = serde_json::to_string(&c).unwrap();
            let back: Change = serde_json::from_str(&json).unwrap();
            assert_eq!(back, c, "來回後要相同：{json}");
        }
    }

    #[test]
    fn wire_format_keeps_ids_as_strings() {
        let id: MemeId = "01KC0000000000000000000007".parse().unwrap();
        let c = change("pc", 1, 1, Op::AddMeme(facts(id)));
        let v: serde_json::Value = serde_json::to_value(&c).unwrap();
        assert_eq!(v["seq"], 1);
        assert_eq!(v["device"], "pc");
        let op = &v["op"];
        assert_eq!(op["type"], "add_meme");
        assert_eq!(op["id"], "01KC0000000000000000000007");
        assert_eq!(op["sha256"], "ab".repeat(32));
        assert_eq!(
            op["phash"], "f0f00000ffff1234",
            "u64 存成字串，Kotlin 才不會失真"
        );
        assert_eq!(op["source"]["type"], "drop");
        let bad = v.to_string().replace(&"ab".repeat(32), "xyz");
        assert!(
            serde_json::from_str::<Change>(&bad).is_err(),
            "壞的 sha256 在邊界就擋下"
        );
    }

    #[test]
    fn replaying_the_same_change_changes_nothing() {
        let (mut lib, id) = lib_with_meme();
        let used = change("phone-1", 1, 5, Op::Used { id, at: Time(100) });
        let tagged = change(
            "phone-1",
            2,
            6,
            Op::TagAdd {
                id,
                tag: tag("加班"),
            },
        );
        lib.apply(&used);
        lib.apply(&tagged);
        let before = lib.meme(id).unwrap();
        assert_eq!(before.use_count, 1);
        assert_eq!(lib.apply(&used), Applied::Duplicate);
        assert_eq!(lib.apply(&tagged), Applied::Duplicate);
        assert_eq!(
            lib.meme(id).unwrap(),
            before,
            "重放不能讓使用次數或任何欄位再變"
        );
    }

    #[test]
    fn smaller_lamport_never_overwrites_larger() {
        let (mut lib, id) = lib_with_meme();
        lib.apply(&change(
            "pc",
            2,
            9,
            Op::SetNote {
                id,
                note: "新的".into(),
            },
        ));
        lib.apply(&change(
            "phone-1",
            1,
            3,
            Op::SetNote {
                id,
                note: "舊的".into(),
            },
        ));
        assert_eq!(lib.meme(id).unwrap().note, "新的");

        lib.apply(&change(
            "pc",
            3,
            10,
            Op::TagRemove {
                id,
                tag: tag("加班"),
            },
        ));
        lib.apply(&change(
            "phone-1",
            2,
            4,
            Op::TagAdd {
                id,
                tag: tag("加班"),
            },
        ));
        assert!(
            lib.meme(id).unwrap().tags.is_empty(),
            "晚到的舊 TagAdd 不能讓移除過的標籤回來"
        );

        lib.apply(&change("pc", 4, 11, Op::SetFavorite { id, on: true }));
        lib.apply(&change("phone-1", 3, 5, Op::SetFavorite { id, on: false }));
        assert!(lib.meme(id).unwrap().favorite);
    }

    #[test]
    fn equal_lamport_is_decided_by_device_id() {
        let id = MemeId::from_parts(1_765_000_000_000, 7);
        let add = change("aaa", 1, 1, Op::AddMeme(facts(id)));
        let from_a = change(
            "aaa",
            2,
            5,
            Op::SetNote {
                id,
                note: "aaa 寫的".into(),
            },
        );
        let from_b = change(
            "bbb",
            1,
            5,
            Op::SetNote {
                id,
                note: "bbb 寫的".into(),
            },
        );
        for order in [[&from_a, &from_b], [&from_b, &from_a]] {
            let mut lib = Library::default();
            lib.apply(&add);
            for c in order {
                lib.apply(c);
            }
            assert_eq!(
                lib.meme(id).unwrap().note,
                "bbb 寫的",
                "字串大的裝置贏，與到達順序無關"
            );
        }
    }

    #[test]
    fn tag_added_after_delete_is_hidden_until_restore() {
        let (mut lib, id) = lib_with_meme();
        lib.apply(&change("pc", 2, 2, Op::Delete { id }));
        lib.apply(&change(
            "phone-1",
            1,
            3,
            Op::TagAdd {
                id,
                tag: tag("加班"),
            },
        ));
        assert!(lib.visible().is_empty(), "刪掉的圖連同之後加的標籤都不顯示");
        assert_eq!(lib.trash().len(), 1);
        assert!(lib.meme(id).unwrap().deleted_at.is_some());

        lib.apply(&change("pc", 3, 4, Op::Restore { id }));
        let back = lib.visible();
        assert_eq!(back.len(), 1, "還原後回到圖牆");
        assert!(
            back[0].tags.contains(&tag("加班")),
            "墳碑期間存下的標籤還原後看得到"
        );
        assert!(lib.trash().is_empty());
    }

    #[test]
    fn restore_older_than_delete_does_not_undelete() {
        let (mut lib, id) = lib_with_meme();
        lib.apply(&change("pc", 2, 8, Op::Delete { id }));
        lib.apply(&change("phone-1", 1, 3, Op::Restore { id }));
        assert!(lib.visible().is_empty());
    }

    #[test]
    fn used_accumulates_across_devices() {
        let (mut lib, id) = lib_with_meme();
        lib.apply(&change("pc", 2, 2, Op::Used { id, at: Time(300) }));
        lib.apply(&change("phone-1", 1, 2, Op::Used { id, at: Time(200) }));
        let m = lib.meme(id).unwrap();
        assert_eq!(m.use_count, 2);
        assert_eq!(m.last_used_at, Some(Time(300)));
    }

    #[test]
    fn ops_that_arrive_before_add_meme_are_kept() {
        let id = MemeId::from_parts(1_765_000_000_000, 9);
        let mut lib = Library::default();
        lib.apply(&change(
            "phone-1",
            1,
            2,
            Op::TagAdd {
                id,
                tag: tag("早到"),
            },
        ));
        assert!(lib.meme(id).is_none(), "還沒收到 AddMeme 的圖不顯示");
        lib.apply(&change("pc", 1, 1, Op::AddMeme(facts(id))));
        assert!(lib.meme(id).unwrap().tags.contains(&tag("早到")));
    }

    #[test]
    fn ocr_is_local_and_three_state() {
        let (mut lib, id) = lib_with_meme();
        assert_eq!(lib.meme(id).unwrap().ocr, OcrText::NotRun);
        lib.set_ocr(id, OcrText::from_lines(vec![]));
        assert_eq!(
            lib.meme(id).unwrap().ocr,
            OcrText::Empty,
            "跑了沒字跟還沒跑分得出來"
        );
        let line = OcrLine {
            text: "準時下班".into(),
            rect: OcrRect {
                x: 1.0,
                y: 2.0,
                w: 30.0,
                h: 10.0,
            },
        };
        lib.set_ocr(id, OcrText::from_lines(vec![line]));
        assert_eq!(lib.meme(id).unwrap().ocr.plain(), "準時下班");
    }

    #[test]
    fn newtypes_reject_bad_input() {
        assert!("".parse::<TagId>().is_err());
        assert!(" # ".parse::<TagId>().is_err());
        assert_eq!(tag("  #加班   心累 ").as_str(), "加班 心累");
        assert!("not a ulid".parse::<MemeId>().is_err());
        assert!("pc/1".parse::<DeviceId>().is_err());
        assert!("".parse::<DeviceId>().is_err());
        assert!("123".parse::<PHash>().is_err());
        assert_eq!(PHash(0b1011).distance(PHash(0b0001)), 2);
        assert_eq!("0f".repeat(32).parse::<Sha256>().unwrap().shard(), "0f");
    }

    #[test]
    fn doc_examples_parse() {
        let doc = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../docs/資料形狀.md"
        ))
        .expect("讀得到 docs/資料形狀.md");
        let blocks: Vec<&str> = doc
            .split("```json\n")
            .skip(1)
            .map(|b| b.split("```").next().unwrap())
            .collect();
        assert_eq!(blocks.len(), 5, "文件裡的範例數變了就更新這裡");
        let mut lib = Library::default();
        for b in &blocks {
            let c: Change =
                serde_json::from_str(b).unwrap_or_else(|e| panic!("文件範例解析失敗：{e}\n{b}"));
            assert_eq!(
                serde_json::from_value::<Change>(serde_json::to_value(&c).unwrap()).unwrap(),
                c
            );
            lib.apply(&c);
        }
        let id: MemeId = "01KC0000000000000000000007".parse().unwrap();
        let m = lib.meme(id).unwrap();
        assert!(m.tags.contains(&tag("加班")) && m.use_count == 1 && m.deleted_at.is_some());
        assert_eq!((lib.visible().len(), lib.trash().len()), (1, 1));
    }
}
