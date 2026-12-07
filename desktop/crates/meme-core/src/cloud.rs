//! 雲端信箱（M10）：使用者自己的 S3 相容儲存桶當中繼，不是第二個正本。
//!
//! - [`Remote`]：儲存桶的最小介面（put／get／head／list／delete／預簽網址）。
//! - [`s3::S3Remote`]：自己寫 SigV4 的 S3 實作，path-style 與 virtual-host 都支援。
//! - [`mailbox`]：信箱的配置（[`mailbox::MailKey`]）與推、拉、收信箱三個冪等操作。
//!
//! 規格寫在 `docs\雲端信箱.md`。

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::model::{DeviceId, Sha256};
use crate::store::StoreError;

pub mod mailbox;
pub mod s3;
pub mod sigv4;

/// 不讓祕密出現在 `Debug` 與 log 裡。JSON 裡是一般字串（QR 配對要把它帶給手機）。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Secret {
        Secret(s.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// bucket 放在哪裡：`https://host/bucket/key`（path）或 `https://bucket.host/key`（virtual-host）。
/// R2、MinIO、B2 用 path；AWS S3 兩種都行。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Addressing {
    #[default]
    Path,
    VirtualHost,
}

/// 桌面設定頁填的四欄（加上 region 與定址方式），也是 QR 配對帶給手機的內容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudConfig {
    pub endpoint: String,
    pub bucket: String,
    /// R2 填 `auto`。
    pub region: String,
    pub access_key: String,
    pub secret: Secret,
    #[serde(default)]
    pub addressing: Addressing,
}

/// 儲存桶裡的 key。建立時驗一次：1–1024 位元組、不以 `/` 開頭、沒有控制字元。
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectKey(String);

impl ObjectKey {
    pub fn new(s: impl Into<String>) -> std::result::Result<ObjectKey, CloudError> {
        let s = s.into();
        let bad = s.is_empty()
            || s.len() > 1024
            || s.starts_with('/')
            || s.chars().any(|c| c.is_control());
        if bad {
            Err(CloudError::BadKey(s))
        } else {
            Ok(ObjectKey(s))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ObjectKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ObjectKey({})", self.0)
    }
}

impl fmt::Display for ObjectKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectInfo {
    pub key: ObjectKey,
    pub size: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum CloudError {
    #[error("雲端設定不能用：{0}")]
    Config(String),
    #[error("不是合法的儲存桶 key：{0:?}")]
    BadKey(String),
    #[error("預簽網址的有效秒數要在 1 到 604800 之間：{0}")]
    PresignTtl(u64),
    #[error("儲存桶回 {status} {code}：{message}")]
    Http {
        status: u16,
        code: String,
        message: String,
    },
    #[error("連不上儲存桶：{0}")]
    Transport(String),
    #[error("儲存桶的回應看不懂：{0}")]
    BadResponse(String),
    #[error("雲端上的內容壞了：{0}")]
    Corrupt(String),
    #[error("{path} 的內容雜湊是 {actual}，不是檔名說的 {expected}", path = path.display())]
    HashMismatch {
        path: PathBuf,
        expected: Sha256,
        actual: Sha256,
    },
    #[error("本機庫缺原圖 {0}，不能推上去")]
    MissingLocalBlob(Sha256),
    #[error("雲端上沒有原圖 {0}，先推上去才有分享連結")]
    NotInCloud(Sha256),
    #[error("{device} 的信箱少了一段：已經到 {have}，下一段卻從 {next_from} 開始")]
    SegmentGap {
        device: DeviceId,
        have: u64,
        next_from: u64,
    },
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, CloudError>;

/// 儲存桶的最小介面。全部是同步呼叫；GUI 在背景執行緒叫它。
pub trait Remote {
    fn put(&self, key: &ObjectKey, body: &[u8], content_type: &str) -> Result<()>;
    /// 沒有這個 key 回 `None`，其他錯誤才是 `Err`。
    fn get(&self, key: &ObjectKey) -> Result<Option<Vec<u8>>>;
    /// 只看在不在、多大，不下載內容。
    fn head(&self, key: &ObjectKey) -> Result<Option<u64>>;
    /// 照 key 排序，跟著 continuation token 列完，不是只有第一頁。
    fn list(&self, prefix: &str) -> Result<Vec<ObjectInfo>>;
    /// 本來就不在也算成功（冪等）。
    fn delete(&self, key: &ObjectKey) -> Result<()>;
    /// `ttl` 要在 1 秒到 7 天之間。網址用完整的 `GET` 簽成，不需要任何標頭。
    fn presign_get(&self, key: &ObjectKey, ttl: Duration) -> Result<String>;
}
