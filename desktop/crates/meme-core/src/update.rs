//! 更新機制（`docs\更新機制.md`）：從 GitHub Releases 拿 `update.json`＋`update.json.sig`，
//! 用編進程式的公鑰驗 ECDSA P-256 簽章，跟目前版本比，要裝時下載並核對清單上的 SHA-256 與大小。
//!
//! 這裡只有判斷與傳輸；什麼時候查、問不問使用者、怎麼開安裝檔由視窗程式決定。

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use base64::Engine as _;
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::pkcs8::DecodePublicKey as _;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use crate::model::Time;

/// 正式版的清單。`releases/latest` 只指向非 prerelease 的最新一版。
pub const MANIFEST_URL: &str =
    "https://github.com/win81134679-dot/meme-library/releases/latest/download/update.json";
/// 測試把清單網址換成本機假伺服器（簽章網址一律是清單網址加 `.sig`）。
pub const URL_ENV: &str = "MEME_UPDATE_URL";
/// 發佈金鑰的公鑰（SubjectPublicKeyInfo DER 的 base64）。私鑰在 `signing\update-signing.pem`，
/// 換掉它等於已安裝的每一台都再也收不到更新，見 `CLAUDE.md`〈安裝程式的固定字串與簽章〉。
/// Android 的 `Update.kt` 有同一串；`tools\publish_release.py` 簽之前會核對兩邊都等於私鑰算出的公鑰。
pub const PUBLIC_KEY: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEnDiwuLeBeq0y4NDXgMzTu/cScOTEQeG/HfrxGRRGhcEqqfUUD0rd6/DAaQy0U9rMFUJsklh+r54fZbRe4mHTlg==";

const FORMAT: u32 = 1;
const MANIFEST_LIMIT: u64 = 256 * 1024;
const SIGNATURE_LIMIT: u64 = 4 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("連不上更新伺服器：{0}")]
    Network(String),
    #[error("更新清單的簽章不對，不是梗圖庫發的，已略過")]
    BadSignature,
    #[error("更新清單看不懂：{0}")]
    Malformed(String),
    #[error("下載的檔案大小不對（應該 {expected} 位元組，收到 {got}），已刪除")]
    SizeMismatch { expected: u64, got: u64 },
    #[error("下載的檔案跟清單上的 SHA-256 不同，已刪除")]
    DigestMismatch,
    #[error("存檔失敗：{0}")]
    Io(#[from] io::Error),
}

/// `x.y.z`，比大小照數字（0.1.10 > 0.1.9）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// 這支程式自己的版本（Cargo.toml，build.rs 保證等於 repo 的 `VERSION`）。
    pub fn current() -> Version {
        crate::VERSION
            .parse()
            .expect("Cargo.toml 的版本一定是 x.y.z（build.rs 檢查過）")
    }
}

impl FromStr for Version {
    type Err = String;

    fn from_str(s: &str) -> Result<Version, String> {
        let parts: Vec<&str> = s.split('.').collect();
        let [major, minor, patch] = parts.as_slice() else {
            return Err(format!("版本要是 x.y.z：{s}"));
        };
        let num = |p: &str| {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!("版本要是 x.y.z：{s}"));
            }
            p.parse::<u32>().map_err(|_| format!("版本數字太大：{s}"))
        };
        Ok(Version {
            major: num(major)?,
            minor: num(minor)?,
            patch: num(patch)?,
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Version, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// SHA-256。清單裡是 64 個小寫十六進位字。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sha256Digest([u8; 32]);

impl Sha256Digest {
    pub fn of_file(path: &Path) -> io::Result<Sha256Digest> {
        let mut file = File::open(path)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        Ok(Sha256Digest(hasher.finalize().into()))
    }
}

impl<'de> Deserialize<'de> for Sha256Digest {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Sha256Digest, D::Error> {
        let s = String::deserialize(d)?;
        let bad = || serde::de::Error::custom(format!("sha256 要是 64 個小寫十六進位字：{s}"));
        if s.len() != 64 || !s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(bad());
        }
        let mut out = [0u8; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| bad())?;
        }
        Ok(Sha256Digest(out))
    }
}

/// 下載後存成的檔名：只收 ASCII 英數與 `._-`、不以 `.` 開頭，寫不出別的資料夾。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileName(String);

impl FileName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for FileName {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<FileName, D::Error> {
        let s = String::deserialize(d)?;
        let ok = !s.is_empty()
            && s.len() <= 128
            && !s.starts_with('.')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
        if ok {
            Ok(FileName(s))
        } else {
            Err(serde::de::Error::custom(format!("檔名不合規則：{s}")))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Asset {
    pub name: FileName,
    pub url: String,
    pub size: u64,
    pub sha256: Sha256Digest,
}

/// `update.json` 的內容（格式在 `docs\更新機制.md`）。只有簽章驗過的位元組才會被解析成它。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub version: Version,
    /// 發佈日（`2026-12-07`），只拿來顯示。
    pub published: String,
    pub notes: String,
    /// 比這版舊的裝不了這次更新（例如改過資料形狀），只能自己去下載頁重裝。
    #[serde(default)]
    pub min_version: Option<Version>,
    pub windows: Option<Asset>,
    pub android: Option<Asset>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Android,
}

impl Manifest {
    pub fn asset(&self, platform: Platform) -> Option<&Asset> {
        match platform {
            Platform::Windows => self.windows.as_ref(),
            Platform::Android => self.android.as_ref(),
        }
    }
}

/// 驗簽用的公鑰。
#[derive(Debug, Clone)]
pub struct TrustedKey(VerifyingKey);

impl TrustedKey {
    pub fn release() -> TrustedKey {
        TrustedKey::from_spki_base64(PUBLIC_KEY).expect("編進程式的公鑰一定讀得出來（有測試）")
    }

    pub fn from_spki_base64(text: &str) -> Result<TrustedKey, UpdateError> {
        let der = base64::engine::general_purpose::STANDARD
            .decode(text.trim())
            .map_err(|e| UpdateError::Malformed(format!("公鑰不是 base64：{e}")))?;
        VerifyingKey::from_public_key_der(&der)
            .map(TrustedKey)
            .map_err(|e| UpdateError::Malformed(format!("公鑰讀不出來：{e}")))
    }
}

/// 先驗簽（簽的是 `manifest` 的確切位元組），過了才解析。`signature` 是 DER 簽章的 base64（前後空白不算）。
pub fn verify(
    manifest: &[u8],
    signature: &[u8],
    key: &TrustedKey,
) -> Result<Manifest, UpdateError> {
    let text = std::str::from_utf8(signature).map_err(|_| UpdateError::BadSignature)?;
    let der = base64::engine::general_purpose::STANDARD
        .decode(text.trim())
        .map_err(|_| UpdateError::BadSignature)?;
    let sig = Signature::from_der(&der).map_err(|_| UpdateError::BadSignature)?;
    key.0
        .verify(manifest, &sig)
        .map_err(|_| UpdateError::BadSignature)?;
    let parsed: Manifest =
        serde_json::from_slice(manifest).map_err(|e| UpdateError::Malformed(e.to_string()))?;
    if parsed.format != FORMAT {
        return Err(UpdateError::Malformed(format!(
            "清單格式 {}，這版只認得 {FORMAT}；請到下載頁手動更新",
            parsed.format
        )));
    }
    Ok(parsed)
}

/// 一個可以裝的新版本。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: Version,
    pub published: String,
    pub notes: String,
    pub asset: Asset,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    UpToDate,
    Available(Offer),
    /// 有新版，但目前版本低於 `min_version`，要自己去下載頁重裝。
    ManualOnly {
        version: Version,
    },
}

pub fn judge(manifest: &Manifest, current: Version, platform: Platform) -> Verdict {
    if manifest.version <= current {
        return Verdict::UpToDate;
    }
    if manifest.min_version.is_some_and(|min| current < min) {
        return Verdict::ManualOnly {
            version: manifest.version,
        };
    }
    match manifest.asset(platform) {
        Some(asset) => Verdict::Available(Offer {
            version: manifest.version,
            published: manifest.published.clone(),
            notes: manifest.notes.clone(),
            asset: asset.clone(),
        }),
        None => Verdict::UpToDate,
    }
}

const TZ_MS: i64 = 8 * 3600 * 1000;
const DAY_MS: i64 = 24 * 3600 * 1000;

/// 本地日曆日的編號；跟介面的日期一樣用台灣時間（UTC+8）。
fn local_day(t: Time) -> i64 {
    (t.0 + TZ_MS).div_euclid(DAY_MS)
}

/// 自動檢查一天最多一次：上次是別的日曆日（或從沒查過）才查。手動按「檢查更新」不看這個。
pub fn due(last: Option<Time>, now: Time) -> bool {
    last.is_none_or(|l| local_day(l) != local_day(now))
}

/// 清單從哪裡拿。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub manifest_url: String,
}

impl Source {
    /// 正式網址；環境變數 `MEME_UPDATE_URL` 有值就用它（測試、截圖）。
    pub fn release() -> Source {
        let manifest_url = std::env::var(URL_ENV)
            .ok()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| MANIFEST_URL.to_string());
        Source { manifest_url }
    }

    pub fn signature_url(&self) -> String {
        format!("{}.sig", self.manifest_url)
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(timeout))
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .build(),
        )
        .build()
        .into()
}

fn net(e: ureq::Error) -> UpdateError {
    match e {
        ureq::Error::StatusCode(code) => UpdateError::Network(format!("伺服器回 HTTP {code}")),
        e => UpdateError::Network(e.to_string()),
    }
}

fn get_small(agent: &ureq::Agent, url: &str, limit: u64) -> Result<Vec<u8>, UpdateError> {
    let mut resp = agent.get(url).call().map_err(net)?;
    resp.body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(net)
}

/// 拿清單與簽章並驗過。網路錯誤與簽章錯誤分開回，呼叫端決定要不要打擾使用者。
pub fn fetch(source: &Source, key: &TrustedKey) -> Result<Manifest, UpdateError> {
    let agent = agent(Duration::from_secs(30));
    let manifest = get_small(&agent, &source.manifest_url, MANIFEST_LIMIT)?;
    let signature = get_small(&agent, &source.signature_url(), SIGNATURE_LIMIT)?;
    verify(&manifest, &signature, key)
}

/// 檔案的大小與 SHA-256 等於清單上寫的。
pub fn check_file(path: &Path, asset: &Asset) -> Result<(), UpdateError> {
    let got = std::fs::metadata(path)?.len();
    if got != asset.size {
        return Err(UpdateError::SizeMismatch {
            expected: asset.size,
            got,
        });
    }
    if Sha256Digest::of_file(path)? != asset.sha256 {
        return Err(UpdateError::DigestMismatch);
    }
    Ok(())
}

/// 下載到 `dir\<清單上的檔名>`：先寫 `.part`、邊寫邊算 SHA-256，大小與雜湊都對才改名就位；
/// 任何錯誤都刪掉 `.part`（與不對的舊檔）。同一個檔已經在而且核對得過就直接用，不重抓。
/// `progress` 收到目前已下載的位元組數。
pub fn download(asset: &Asset, dir: &Path, progress: &dyn Fn(u64)) -> Result<PathBuf, UpdateError> {
    std::fs::create_dir_all(dir)?;
    let target = dir.join(asset.name.as_str());
    if target.is_file() {
        if check_file(&target, asset).is_ok() {
            progress(asset.size);
            return Ok(target);
        }
        std::fs::remove_file(&target)?;
    }
    let part = dir.join(format!("{}.part", asset.name.as_str()));
    let result = fetch_to(asset, &part, progress);
    if let Err(e) = result {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, &target)?;
    Ok(target)
}

fn fetch_to(asset: &Asset, part: &Path, progress: &dyn Fn(u64)) -> Result<(), UpdateError> {
    let agent = agent(Duration::from_secs(30 * 60));
    let resp = agent.get(&asset.url).call().map_err(net)?;
    let mut reader = resp.into_body().into_reader();
    let mut file = File::create(part)?;
    let mut hasher = Sha256::new();
    let mut got: u64 = 0;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => return Err(UpdateError::Network(e.to_string())),
        };
        got += n as u64;
        if got > asset.size {
            return Err(UpdateError::SizeMismatch {
                expected: asset.size,
                got,
            });
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])?;
        progress(got);
    }
    file.sync_all()?;
    if got != asset.size {
        return Err(UpdateError::SizeMismatch {
            expected: asset.size,
            got,
        });
    }
    if Sha256Digest(hasher.finalize().into()) != asset.sha256 {
        return Err(UpdateError::DigestMismatch);
    }
    Ok(())
}
