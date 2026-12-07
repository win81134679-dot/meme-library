//! QR 配對的內容：電腦位址、配對權杖、（有開雲端時）雲端設定，編成一段短字串給 QR 碼。
//!
//! 格式：`memelib:<版本>:<base64url（無填充）的 JSON>`。版本寫在字串前面，所以舊版 App 掃到新版碼時
//! 在看 JSON 之前就能說「版本不支援」。Kotlin 端照同一組向量（`docs\vectors\pairing-*.json`）實作。
//!
//! 電腦用 [`issue_payload`] 產生內容（同時在庫裡記下待兌換的 `pair_token`），手機掃到後拿 `pair_token`
//! 去 `POST /pair` 換跟 PIN 配對同一種的 `DeviceToken`（`token::redeem`）。

use std::fmt;
use std::net::SocketAddr;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

use crate::cloud::CloudConfig;
use crate::model::Time;
use crate::store::Store;
use crate::token;

pub const PAIRING_VERSION: u32 = 1;
pub const PREFIX: &str = "memelib:";
/// GUI 顯示 QR 碼時建議的有效期。
pub const QR_TTL: Duration = Duration::from_secs(10 * 60);
/// [`issue_payload`] 收的有效期上限。QR 碼常被拍照、截圖傳來傳去，有效期越長，撿到的人越有機會先兌換。
pub const QR_TTL_MAX: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PairingError {
    #[error("這不是梗圖庫的配對碼")]
    NotAPairingCode,
    #[error("配對碼是第 {0} 版，這個程式只認得第 {PAIRING_VERSION} 版")]
    UnsupportedVersion(u32),
    #[error("配對碼的編碼壞了")]
    BadEncoding,
    #[error("配對碼的內容看不懂：{0}")]
    BadPayload(String),
    #[error("配對碼的版本跟內容裡寫的不一致")]
    VersionMismatch,
    #[error("配對碼過期了")]
    Expired,
    #[error("配對碼裡沒有電腦位址也沒有雲端設定，手機沒有地方可以連")]
    NoRoute,
    #[error("{0}")]
    Cloud(String),
    #[error("配對碼存不進庫：{0}")]
    Store(String),
    #[error("配對 QR 碼的有效期最長 {} 分鐘", QR_TTL_MAX.as_secs() / 60)]
    TtlTooLong,
}

/// QR 碼裡的配對權杖：16–128 個 `A-Za-z0-9_-`，不進 `Debug`。[`issue_payload`] 發的是 [`PairToken::generate`] 的 43 字。
#[derive(Clone, PartialEq, Eq)]
pub struct PairToken(String);

impl PairToken {
    /// 32 個隨機位元組的 base64url（43 字）。
    pub fn generate() -> PairToken {
        let mut b = [0u8; 32];
        token::fill_random(&mut b);
        PairToken(URL_SAFE_NO_PAD.encode(b))
    }

    pub fn new(s: impl Into<String>) -> Result<PairToken, PairingError> {
        let s = s.into();
        let ok = (16..=128).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if ok {
            Ok(PairToken(s))
        } else {
            Err(PairingError::BadPayload(
                "pair_token 要是 16 到 128 個英數字、- 或 _".into(),
            ))
        }
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for PairToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairToken(***)")
    }
}

impl Serialize for PairToken {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for PairToken {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        PairToken::new(s).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingPayload {
    pub v: u32,
    pub pc_name: String,
    /// 電腦在區網或 VPN 上的位址（IP 加埠）。沒開 VPN 只走雲端時可以是空的。
    pub addrs: Vec<SocketAddr>,
    pub pair_token: PairToken,
    pub expires_at: Time,
    pub cloud: Option<CloudConfig>,
}

impl PairingPayload {
    pub fn new(
        pc_name: impl Into<String>,
        addrs: Vec<SocketAddr>,
        pair_token: PairToken,
        expires_at: Time,
        cloud: Option<CloudConfig>,
    ) -> PairingPayload {
        PairingPayload {
            v: PAIRING_VERSION,
            pc_name: pc_name.into(),
            addrs,
            pair_token,
            expires_at,
            cloud,
        }
    }

    /// QR 碼的內容。同一個值永遠編出同一串（欄位順序固定、JSON 不留空白）。
    pub fn encode(&self) -> String {
        let json = serde_json::to_vec(self).expect("這些欄位都能轉成 JSON");
        format!("{PREFIX}{}:{}", self.v, URL_SAFE_NO_PAD.encode(json))
    }

    /// 掃到的字串解回來。版本、過期、內容與雲端設定都在這裡驗，往後的程式直接信任型別。
    pub fn decode(scanned: &str, now: Time) -> Result<PairingPayload, PairingError> {
        let rest = scanned
            .trim()
            .strip_prefix(PREFIX)
            .ok_or(PairingError::NotAPairingCode)?;
        let (version, body) = rest.split_once(':').ok_or(PairingError::NotAPairingCode)?;
        let version: u32 = version.parse().map_err(|_| PairingError::NotAPairingCode)?;
        if version != PAIRING_VERSION {
            return Err(PairingError::UnsupportedVersion(version));
        }
        let json = URL_SAFE_NO_PAD
            .decode(body)
            .map_err(|_| PairingError::BadEncoding)?;
        let payload: PairingPayload =
            serde_json::from_slice(&json).map_err(|e| PairingError::BadPayload(e.to_string()))?;
        if payload.v != version {
            return Err(PairingError::VersionMismatch);
        }
        payload.check(now)?;
        Ok(payload)
    }

    /// 解碼與發碼共用的內容檢查，順序就是向量的錯誤碼順序。
    fn check(&self, now: Time) -> Result<(), PairingError> {
        let name_ok = !self.pc_name.is_empty()
            && self.pc_name.chars().count() <= 100
            && !self.pc_name.chars().any(|c| c.is_control());
        if !name_ok {
            return Err(PairingError::BadPayload(
                "pc_name 要是 1 到 100 個字、不含控制字元".into(),
            ));
        }
        if self.expires_at <= now {
            return Err(PairingError::Expired);
        }
        if self.addrs.is_empty() && self.cloud.is_none() {
            return Err(PairingError::NoRoute);
        }
        if let Some(cloud) = &self.cloud {
            cloud
                .validate()
                .map_err(|e| PairingError::Cloud(e.to_string()))?;
        }
        Ok(())
    }
}

/// 產生一個新的 QR 配對內容，並在庫裡記下它的 `pair_token`（只存 sha256、`ttl` 後過期、兌換一次就丟）。
/// 內容不合法（沒有位址也沒有雲端、雲端設定壞了、電腦名稱不合規則、`ttl` 是 0）就不記，直接回錯誤，
/// 所以發出去的碼手機一定解得開。`ttl` 超過 [`QR_TTL_MAX`] 回 [`PairingError::TtlTooLong`]。
pub fn issue_payload(
    store: &mut Store,
    pc_name: &str,
    addrs: Vec<SocketAddr>,
    cloud: Option<CloudConfig>,
    ttl: Duration,
) -> Result<PairingPayload, PairingError> {
    if ttl > QR_TTL_MAX {
        return Err(PairingError::TtlTooLong);
    }
    let now = Time::now();
    let payload = PairingPayload::new(
        pc_name,
        addrs,
        PairToken::generate(),
        Time(now.0 + ttl.as_millis() as i64),
        cloud,
    );
    payload.check(now)?;
    token::add_pair_token(store, &payload.pair_token, payload.expires_at, now)
        .map_err(|e| PairingError::Store(e.to_string()))?;
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::cloud::{Addressing, Secret};
    use crate::model::DeviceId;
    use crate::token::{DeviceToken, PairError, PairSecret, device_for_token, redeem};

    const TOKEN: &str = "k3Jd8-Qw_x9Zp2LmN4vB7tYh";

    fn cloud() -> CloudConfig {
        CloudConfig {
            endpoint: "https://acct.r2.cloudflarestorage.com".into(),
            bucket: "memes".into(),
            region: "auto".into(),
            access_key: "AKEXAMPLE0123456789".into(),
            secret: Secret::new("secret-for-tests-only"),
            addressing: Addressing::Path,
        }
    }

    fn payload(cloud: Option<CloudConfig>) -> PairingPayload {
        PairingPayload::new(
            "我的電腦",
            vec!["192.168.25.4:45790".parse().unwrap()],
            PairToken::new(TOKEN).unwrap(),
            Time(1_765_000_300_000),
            cloud,
        )
    }

    #[test]
    fn encode_then_decode_returns_the_same_payload() {
        for p in [payload(None), payload(Some(cloud()))] {
            let text = p.encode();
            assert!(text.starts_with("memelib:1:"));
            assert_eq!(
                PairingPayload::decode(&text, Time(1_765_000_000_000)),
                Ok(p)
            );
        }
    }

    #[test]
    fn encoding_is_deterministic_and_short_enough_for_a_qr_code() {
        let p = payload(Some(cloud()));
        assert_eq!(p.encode(), p.encode());
        assert!(p.encode().len() < 700, "{}", p.encode().len());
        assert!(!p.encode().contains(['+', '/', '=']));
    }

    #[test]
    fn decode_rejects_each_kind_of_bad_code() {
        let now = Time(1_765_000_000_000);
        let good = payload(None).encode();
        let body = good.strip_prefix("memelib:1:").unwrap();
        let cases: [(String, PairingError); 6] = [
            ("https://example.com".into(), PairingError::NotAPairingCode),
            (
                format!("memelib:2:{body}"),
                PairingError::UnsupportedVersion(2),
            ),
            ("memelib:1:***".into(), PairingError::BadEncoding),
            (
                format!("memelib:1:{}", URL_SAFE_NO_PAD.encode(b"{}")),
                PairingError::BadPayload(String::new()),
            ),
            (good.clone(), PairingError::Expired),
            ("memelib:x:abc".into(), PairingError::NotAPairingCode),
        ];
        for (i, (text, want)) in cases.into_iter().enumerate() {
            let at = if i == 4 { Time(1_765_000_300_000) } else { now };
            let got = PairingPayload::decode(&text, at).unwrap_err();
            assert_eq!(
                std::mem::discriminant(&got),
                std::mem::discriminant(&want),
                "{text}"
            );
        }
    }

    #[test]
    fn decode_rejects_a_payload_with_nowhere_to_connect_and_a_broken_cloud_config() {
        let now = Time(0);
        let mut p = payload(None);
        p.addrs.clear();
        assert_eq!(
            PairingPayload::decode(&p.encode(), now),
            Err(PairingError::NoRoute)
        );
        p.cloud = Some(CloudConfig {
            endpoint: "not a url".into(),
            ..cloud()
        });
        assert!(matches!(
            PairingPayload::decode(&p.encode(), now),
            Err(PairingError::Cloud(_))
        ));
    }

    #[test]
    fn decode_rejects_a_version_that_disagrees_with_the_body() {
        let mut p = payload(None);
        p.v = 2;
        let forged = format!(
            "memelib:1:{}",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&p).unwrap())
        );
        assert_eq!(
            PairingPayload::decode(&forged, Time(0)),
            Err(PairingError::VersionMismatch)
        );
    }

    fn lan() -> Vec<SocketAddr> {
        vec!["192.168.25.4:45790".parse().unwrap()]
    }

    fn library() -> (tempfile::TempDir, Store) {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::init(tmp.path()).unwrap();
        (tmp, store)
    }

    fn scan_and_redeem(
        store: &mut Store,
        encoded: &str,
        phone: &str,
        at: Time,
    ) -> Result<DeviceToken, PairError> {
        let scanned = PairingPayload::decode(encoded, Time::now()).unwrap();
        let phone: DeviceId = phone.parse().unwrap();
        redeem(
            store,
            &PairSecret::PairToken(scanned.pair_token),
            &phone,
            "Pixel 9",
            at,
        )
    }

    #[test]
    fn an_issued_code_redeems_once_for_a_device_token() {
        let (_tmp, mut store) = library();
        let payload = issue_payload(&mut store, "我的電腦", lan(), None, QR_TTL).unwrap();
        let text = payload.encode();
        let token = scan_and_redeem(&mut store, &text, "phone-1", Time::now()).unwrap();
        assert_eq!(
            device_for_token(&store, &token).unwrap(),
            Some("phone-1".parse().unwrap())
        );
        assert!(
            matches!(
                scan_and_redeem(&mut store, &text, "phone-2", Time::now()),
                Err(PairError::UnknownPairToken)
            ),
            "同一個 QR 碼第二次掃就不收"
        );
    }

    #[test]
    fn an_issued_code_is_refused_after_it_expires_and_cannot_be_retried() {
        let (_tmp, mut store) = library();
        let payload = issue_payload(&mut store, "我的電腦", lan(), None, QR_TTL).unwrap();
        let text = payload.encode();
        assert!(matches!(
            scan_and_redeem(&mut store, &text, "phone-1", payload.expires_at),
            Err(PairError::PairTokenExpired)
        ));
        assert!(matches!(
            scan_and_redeem(&mut store, &text, "phone-1", Time::now()),
            Err(PairError::UnknownPairToken)
        ));
    }

    #[test]
    fn a_made_up_token_of_the_right_shape_is_refused() {
        let (_tmp, mut store) = library();
        issue_payload(&mut store, "我的電腦", lan(), None, QR_TTL).unwrap();
        let phone: DeviceId = "phone-1".parse().unwrap();
        assert!(matches!(
            redeem(
                &mut store,
                &PairSecret::PairToken(PairToken::generate()),
                &phone,
                "",
                Time::now()
            ),
            Err(PairError::UnknownPairToken)
        ));
    }

    #[test]
    fn issuing_refuses_a_code_the_phone_could_not_use_and_stores_nothing() {
        let (_tmp, mut store) = library();
        let broken = CloudConfig {
            endpoint: "not a url".into(),
            ..cloud()
        };
        let cases = [
            issue_payload(&mut store, "我的電腦", vec![], None, QR_TTL),
            issue_payload(&mut store, "我的電腦", lan(), Some(broken), QR_TTL),
            issue_payload(&mut store, "", lan(), None, QR_TTL),
            issue_payload(&mut store, "我的電腦", lan(), None, Duration::ZERO),
        ];
        let codes: Vec<_> = cases.iter().map(|r| r.as_ref().map(|_| ())).collect();
        assert!(matches!(codes[0], Err(PairingError::NoRoute)), "{codes:?}");
        assert!(matches!(codes[1], Err(PairingError::Cloud(_))), "{codes:?}");
        assert!(
            matches!(codes[2], Err(PairingError::BadPayload(_))),
            "{codes:?}"
        );
        assert!(matches!(codes[3], Err(PairingError::Expired)), "{codes:?}");
        let stored: i64 = store
            .conn()
            .query_row("SELECT count(*) FROM pair_tokens", [], |r| r.get(0))
            .unwrap();
        assert_eq!(stored, 0);
    }

    #[test]
    fn a_code_may_live_at_most_an_hour() {
        let (_tmp, mut store) = library();
        let longest = issue_payload(&mut store, "我的電腦", lan(), None, QR_TTL_MAX).unwrap();
        let lives = longest.expires_at.0 - Time::now().0;
        assert!(
            (59 * 60 * 1000..=60 * 60 * 1000).contains(&lives),
            "{lives} ms"
        );
        let too_long = QR_TTL_MAX + Duration::from_secs(1);
        assert_eq!(
            issue_payload(&mut store, "我的電腦", lan(), None, too_long).map(|_| ()),
            Err(PairingError::TtlTooLong)
        );
        let stored: i64 = store
            .conn()
            .query_row("SELECT count(*) FROM pair_tokens", [], |r| r.get(0))
            .unwrap();
        assert_eq!(stored, 1, "太長的那張沒有進庫");
    }

    #[test]
    fn the_library_keeps_only_the_hash_of_an_issued_token() {
        let (_tmp, mut store) = library();
        let payload = issue_payload(&mut store, "我的電腦", lan(), Some(cloud()), QR_TTL).unwrap();
        let stored: Vec<String> = store
            .conn()
            .prepare("SELECT token_sha256 FROM pair_tokens")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(stored.len(), 1);
        assert!(!stored[0].contains(payload.pair_token.expose()));
        assert_eq!(payload.pair_token.expose().len(), 43);
    }

    #[test]
    fn token_must_look_like_a_token_and_debug_never_prints_it() {
        assert!(PairToken::new("short").is_err());
        assert!(PairToken::new("has space has space").is_err());
        let shown = format!("{:?}", payload(Some(cloud())));
        assert!(!shown.contains(TOKEN));
        assert!(!shown.contains("secret-for-tests-only"));
    }

    #[test]
    fn shared_vectors_decode_as_the_files_say() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../docs/vectors");
        let mut seen = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if !(name.starts_with("pairing-") && name.ends_with(".json")) {
                continue;
            }
            seen += 1;
            let v: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            let now = Time(v["now_ms"].as_i64().unwrap());
            let encoded = v["encoded"].as_str().unwrap();
            let got = PairingPayload::decode(encoded, now);
            let expect = v["expect"].as_str().unwrap();
            match expect {
                "ok" => {
                    let want: PairingPayload =
                        serde_json::from_value(v["payload"].clone()).unwrap();
                    assert_eq!(got.as_ref(), Ok(&want), "{name}");
                    assert_eq!(
                        want.encode(),
                        encoded,
                        "{name}：Rust 編出來的字串要跟向量一樣"
                    );
                }
                other => {
                    let err = got.expect_err(&name);
                    let code = match err {
                        PairingError::NotAPairingCode => "not_a_pairing_code",
                        PairingError::UnsupportedVersion(_) => "unsupported_version",
                        PairingError::BadEncoding => "bad_encoding",
                        PairingError::BadPayload(_) => "bad_payload",
                        PairingError::VersionMismatch => "version_mismatch",
                        PairingError::Expired => "expired",
                        PairingError::NoRoute => "no_route",
                        PairingError::Cloud(_) => "bad_cloud_config",
                        PairingError::Store(_) | PairingError::TtlTooLong => {
                            unreachable!("只有發碼會出這兩種")
                        }
                    };
                    assert_eq!(code, other, "{name}");
                }
            }
        }
        assert!(
            seen >= 7,
            "docs/vectors 底下的 pairing-*.json 只有 {seen} 個"
        );
    }
}
