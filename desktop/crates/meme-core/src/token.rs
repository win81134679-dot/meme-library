//! 配對：6 碼 PIN 或 QR 碼裡的 `pair_token` 換 `DeviceToken`。協定正本 `docs\協定.md`〈配對〉。
//!
//! 兩種配對都走 [`redeem`]，發的是同一種權杖、存在同一張 `devices` 表。
//! PIN、待兌換的 `pair_token` 與權杖都存在庫的 sqlite，因為發碼（`meme pair-pin`、GUI）與 `meme serve` 可以是不同行程。
//! 權杖與 `pair_token` 只存 sha256：庫被複製走也拿不到能用的。PIN 只有 10^6 種，雜湊擋不了離線暴力，所以存原文，
//! 靠「5 分鐘過期、錯 5 次作廢、用過即丟」擋線上暴力。`pair_token` 有 256 位元，猜不到，所以不限次數，只過期與用過即丟。

use std::fmt;
use std::str::FromStr;

use rusqlite::{OptionalExtension, TransactionBehavior, params};

use crate::model::{DeviceId, Sha256, Time};
use crate::pairing::PairToken;
use crate::store::{Store, StoreError};

pub const PIN_TTL_MS: i64 = 5 * 60 * 1000;
pub const MAX_PIN_FAILURES: i64 = 5;
const NAME_MAX_CHARS: usize = 64;

#[derive(Debug, thiserror::Error)]
pub enum PairError {
    #[error("沒有等待中的配對碼，請在電腦上重新產生")]
    NoPin,
    #[error("配對碼過期了，請在電腦上重新產生")]
    Expired,
    #[error("配對碼不對（再錯 {remaining} 次就作廢）")]
    Wrong { remaining: i64 },
    #[error("配對碼錯太多次，已作廢，請在電腦上重新產生")]
    Burned,
    #[error("這個配對 QR 碼不認得或已經用過，請在電腦上重新產生")]
    UnknownPairToken,
    #[error("配對 QR 碼過期了，請在電腦上重新產生")]
    PairTokenExpired,
    #[error("不能跟自己配對")]
    SelfDevice,
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl PairError {
    /// 線上的 `error` 欄位；Kotlin 照這個分支。
    pub fn code(&self) -> &'static str {
        match self {
            PairError::NoPin => "no_pin",
            PairError::Expired => "pin_expired",
            PairError::Wrong { .. } => "wrong_pin",
            PairError::Burned => "pin_burned",
            PairError::UnknownPairToken => "pair_token_invalid",
            PairError::PairTokenExpired => "pair_token_expired",
            PairError::SelfDevice => "self_device",
            PairError::Store(_) => "internal",
        }
    }
}

impl From<rusqlite::Error> for PairError {
    fn from(e: rusqlite::Error) -> Self {
        PairError::Store(e.into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TokenParseError {
    #[error("PIN 要是 6 個數字")]
    Pin,
    #[error("權杖要是 64 個小寫十六進位字元")]
    Token,
    #[error("pair_token 要是 16 到 128 個英數字、- 或 _")]
    PairToken,
    #[error("pin 與 pair_token 要給一個，而且只能給一個")]
    OneSecret,
}

/// 手機拿來換權杖的祕密：電腦畫面上的 6 碼，或掃 QR 碼得到的 `pair_token`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairSecret {
    Pin(Pin),
    PairToken(PairToken),
}

/// 6 個數字，開頭可以是 0。
#[derive(Clone, PartialEq, Eq)]
pub struct Pin(String);

impl Pin {
    pub fn generate() -> Pin {
        const UNBIASED_BELOW: u32 = u32::MAX - u32::MAX % 1_000_000;
        loop {
            let mut b = [0u8; 4];
            fill_random(&mut b);
            let n = u32::from_le_bytes(b);
            if n < UNBIASED_BELOW {
                return Pin(format!("{:06}", n % 1_000_000));
            }
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Pin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Pin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pin(******)")
    }
}

impl FromStr for Pin {
    type Err = TokenParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.len() == 6 && s.bytes().all(|b| b.is_ascii_digit()) {
            Ok(Pin(s.to_string()))
        } else {
            Err(TokenParseError::Pin)
        }
    }
}

/// 配對後每個請求帶的權杖（`Authorization: Bearer <64 hex>`）。32 個隨機位元組。
#[derive(Clone, PartialEq, Eq)]
pub struct DeviceToken([u8; 32]);

impl DeviceToken {
    pub fn generate() -> DeviceToken {
        let mut b = [0u8; 32];
        fill_random(&mut b);
        DeviceToken(b)
    }

    /// 庫裡存的是這個，不是權杖本身。
    pub fn digest_hex(&self) -> String {
        Sha256::of(&self.0).to_string()
    }
}

impl fmt::Display for DeviceToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex(&self.0))
    }
}

/// 權杖不進 log：除錯輸出只印前 4 碼。
impl fmt::Debug for DeviceToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceToken({:02x}{:02x}…)", self.0[0], self.0[1])
    }
}

impl FromStr for DeviceToken {
    type Err = TokenParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let ok = s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !ok {
            return Err(TokenParseError::Token);
        }
        let mut out = [0u8; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte =
                u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| TokenParseError::Token)?;
        }
        Ok(DeviceToken(out))
    }
}

pub(crate) fn fill_random(buf: &mut [u8]) {
    getrandom::fill(buf).expect("作業系統的亂數來源不能用");
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 顯示名稱：去掉控制字元與前後空白，最多 64 字。
pub fn clean_name(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .take(NAME_MAX_CHARS)
        .collect::<String>()
        .trim()
        .to_string()
}

/// 產生新的 PIN，蓋掉之前等待中的那個。回 PIN 與到期時間。
pub fn new_pin(store: &mut Store, now: Time) -> Result<(Pin, Time), StoreError> {
    let pin = Pin::generate();
    let expires = Time(now.0 + PIN_TTL_MS);
    store.conn().execute(
        "INSERT OR REPLACE INTO pairing (id, pin, expires_at, failures) VALUES (1, ?1, ?2, 0)",
        params![pin.as_str(), expires.0],
    )?;
    Ok((pin, expires))
}

/// 記一個待兌換的 `pair_token`（只存 sha256），順手清掉已經過期的。給 [`crate::pairing::issue_payload`] 用。
pub(crate) fn add_pair_token(
    store: &mut Store,
    token: &PairToken,
    expires_at: Time,
    now: Time,
) -> Result<(), StoreError> {
    let tx = store
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM pair_tokens WHERE expires_at <= ?1", [now.0])?;
    tx.execute(
        "INSERT INTO pair_tokens (token_sha256, expires_at) VALUES (?1, ?2)",
        params![pair_token_digest(token), expires_at.0],
    )?;
    tx.commit()?;
    Ok(())
}

fn pair_token_digest(token: &PairToken) -> String {
    Sha256::of(token.expose().as_bytes()).to_string()
}

/// 手機送來的 PIN 或 `pair_token` 對了就發權杖（重配對會換掉舊的）。兩種都用過即丟。
/// PIN 錯了記一次，錯滿 5 次作廢；`pair_token` 不認得就拒絕，不計次。
pub fn redeem(
    store: &mut Store,
    secret: &PairSecret,
    device: &DeviceId,
    name: &str,
    now: Time,
) -> Result<DeviceToken, PairError> {
    if device == store.device() {
        return Err(PairError::SelfDevice);
    }
    let tx = store
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    let checked = match secret {
        PairSecret::Pin(pin) => check_pin(&tx, pin, now),
        PairSecret::PairToken(token) => check_pair_token(&tx, token, now),
    };
    match checked {
        Ok(()) => {}
        Err(e @ PairError::Store(_)) => return Err(e),
        Err(refused) => {
            tx.commit()?;
            return Err(refused);
        }
    }
    let token = put_token(&tx, device, name, now)?;
    tx.commit()?;
    Ok(token)
}

/// 拒絕時改過的計次與作廢要留下來，所以 [`redeem`] 對拒絕也 commit；對了就刪掉這組 PIN。
fn check_pin(tx: &rusqlite::Transaction<'_>, pin: &Pin, now: Time) -> Result<(), PairError> {
    let row: Option<(String, i64, i64)> = tx
        .query_row(
            "SELECT pin, expires_at, failures FROM pairing WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((want, expires_at, failures)) = row else {
        return Err(PairError::NoPin);
    };
    if now.0 >= expires_at {
        tx.execute("DELETE FROM pairing", [])?;
        return Err(PairError::Expired);
    }
    if want != pin.as_str() {
        let failures = failures + 1;
        return Err(if failures >= MAX_PIN_FAILURES {
            tx.execute("DELETE FROM pairing", [])?;
            PairError::Burned
        } else {
            tx.execute("UPDATE pairing SET failures = ?1", [failures])?;
            PairError::Wrong {
                remaining: MAX_PIN_FAILURES - failures,
            }
        });
    }
    tx.execute("DELETE FROM pairing", [])?;
    Ok(())
}

/// 認得就刪掉（過期的也一起刪），所以同一個 `pair_token` 第二次來就是不認得。
fn check_pair_token(
    tx: &rusqlite::Transaction<'_>,
    token: &PairToken,
    now: Time,
) -> Result<(), PairError> {
    let digest = pair_token_digest(token);
    let expires_at: Option<i64> = tx
        .query_row(
            "DELETE FROM pair_tokens WHERE token_sha256 = ?1 RETURNING expires_at",
            [&digest],
            |r| r.get(0),
        )
        .optional()?;
    match expires_at {
        None => Err(PairError::UnknownPairToken),
        Some(t) if now.0 >= t => Err(PairError::PairTokenExpired),
        Some(_) => Ok(()),
    }
}

fn put_token(
    db: &rusqlite::Connection,
    device: &DeviceId,
    name: &str,
    now: Time,
) -> Result<DeviceToken, PairError> {
    let token = DeviceToken::generate();
    db.execute(
        "INSERT INTO devices (id, name, token_sha256, paired_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, token_sha256 = excluded.token_sha256,
                                        paired_at = excluded.paired_at",
        params![device.as_str(), clean_name(name), token.digest_hex(), now.0],
    )?;
    Ok(token)
}

/// 這個權杖是哪台配對過的裝置；不認得回 `None`。
pub fn device_for_token(
    store: &Store,
    token: &DeviceToken,
) -> Result<Option<DeviceId>, StoreError> {
    let id: Option<String> = store
        .conn()
        .query_row(
            "SELECT id FROM devices WHERE token_sha256 = ?1 AND is_self = 0",
            [token.digest_hex()],
            |r| r.get(0),
        )
        .optional()?;
    id.map(|s| {
        s.parse()
            .map_err(|e| StoreError::Corrupt(format!("devices 的裝置 id：{e}")))
    })
    .transpose()
}

/// 權杖還有效的一台已配對裝置：設定頁「已配對的裝置」的一列、`meme devices` 的一行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedDevice {
    pub id: DeviceId,
    pub name: String,
    pub paired_at: Time,
    /// 最後一次把電腦的日誌拉到底（一輪同步的「拉」做完）的時間；配對後還沒同步過是 `None`。
    pub last_sync_at: Option<Time>,
}

const PAIRED_COLUMNS: &str = "id, name, paired_at, last_sync_at";

fn paired_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<(String, String, i64, Option<i64>)> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
}

fn to_paired(row: (String, String, i64, Option<i64>)) -> Result<PairedDevice, StoreError> {
    let (id, name, paired_at, last_sync_at) = row;
    Ok(PairedDevice {
        id: id
            .parse()
            .map_err(|e| StoreError::Corrupt(format!("devices 的裝置 id：{e}")))?,
        name,
        paired_at: Time(paired_at),
        last_sync_at: last_sync_at.map(Time),
    })
}

/// 現在有權杖的裝置，依配對時間排。
pub fn paired_devices(store: &Store) -> Result<Vec<PairedDevice>, StoreError> {
    let mut stmt = store.conn().prepare(&format!(
        "SELECT {PAIRED_COLUMNS} FROM devices
         WHERE token_sha256 IS NOT NULL AND is_self = 0 ORDER BY paired_at, id"
    ))?;
    let rows = stmt.query_map([], paired_from_row)?;
    rows.map(|r| to_paired(r?)).collect()
}

/// 撤銷一台的配對：刪掉它的權杖，之後它的每個請求都是 401（手機看到 401 會清掉權杖、要求重新配對）。
/// 它推來的 `Change` 與原圖照留。回撤銷前的那一列；本來就沒配對回 `None`。要再連得重新配對。
pub fn unpair(store: &mut Store, device: &DeviceId) -> Result<Option<PairedDevice>, StoreError> {
    let tx = store
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    let row = tx
        .query_row(
            &format!(
                "SELECT {PAIRED_COLUMNS} FROM devices
                 WHERE id = ?1 AND token_sha256 IS NOT NULL AND is_self = 0"
            ),
            [device.as_str()],
            paired_from_row,
        )
        .optional()?;
    let Some(row) = row else {
        return Ok(None);
    };
    tx.execute(
        "UPDATE devices SET token_sha256 = NULL, paired_at = NULL, last_sync_at = NULL WHERE id = ?1",
        [device.as_str()],
    )?;
    tx.commit()?;
    to_paired(row).map(Some)
}

/// 記下 `device` 剛把電腦的日誌拉到底。HTTP 伺服器在 `GET /changes` 回 `more:false` 時呼叫。
pub fn note_synced(store: &mut Store, device: &DeviceId, now: Time) -> Result<(), StoreError> {
    store.conn().execute(
        "UPDATE devices SET last_sync_at = ?1 WHERE id = ?2 AND token_sha256 IS NOT NULL",
        params![now.0, device.as_str()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(s: &str) -> DeviceId {
        s.parse().unwrap()
    }

    fn lib() -> (tempfile::TempDir, Store) {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::init(tmp.path()).unwrap();
        (tmp, store)
    }

    /// 電腦發一組新的 PIN，手機馬上拿它配對。
    fn pair(
        store: &mut Store,
        device: &DeviceId,
        name: &str,
        now: Time,
    ) -> Result<DeviceToken, PairError> {
        let (pin, _) = new_pin(store, now).unwrap();
        redeem(store, &PairSecret::Pin(pin), device, name, now)
    }

    fn wrong(pin: &Pin) -> Pin {
        let n: u32 = pin.as_str().parse().unwrap();
        format!("{:06}", (n + 1) % 1_000_000).parse().unwrap()
    }

    #[test]
    fn right_pin_gives_a_token_that_identifies_the_device_once() {
        let (_tmp, mut store) = lib();
        let (pin, expires) = new_pin(&mut store, Time(1_000)).unwrap();
        assert_eq!(expires, Time(1_000 + PIN_TTL_MS));
        let token = redeem(
            &mut store,
            &PairSecret::Pin(pin.clone()),
            &dev("phone-1"),
            "Pixel 9",
            Time(2_000),
        )
        .unwrap();
        assert_eq!(
            device_for_token(&store, &token).unwrap(),
            Some(dev("phone-1"))
        );
        assert!(
            matches!(
                redeem(
                    &mut store,
                    &PairSecret::Pin(pin.clone()),
                    &dev("phone-2"),
                    "x",
                    Time(2_001)
                ),
                Err(PairError::NoPin)
            ),
            "PIN 用過就丟，第二台拿同一組配不上"
        );
        let other = DeviceToken::generate();
        assert_eq!(device_for_token(&store, &other).unwrap(), None);
    }

    #[test]
    fn expired_pin_is_refused() {
        let (_tmp, mut store) = lib();
        let (pin, _) = new_pin(&mut store, Time(0)).unwrap();
        assert!(matches!(
            redeem(
                &mut store,
                &PairSecret::Pin(pin.clone()),
                &dev("phone-1"),
                "",
                Time(PIN_TTL_MS)
            ),
            Err(PairError::Expired)
        ));
    }

    #[test]
    fn five_wrong_guesses_burn_the_pin_even_for_the_right_one_after() {
        let (_tmp, mut store) = lib();
        let (pin, _) = new_pin(&mut store, Time(0)).unwrap();
        let bad = wrong(&pin);
        for remaining in (1..MAX_PIN_FAILURES).rev() {
            let e = redeem(
                &mut store,
                &PairSecret::Pin(bad.clone()),
                &dev("evil"),
                "",
                Time(1),
            )
            .unwrap_err();
            assert!(
                matches!(e, PairError::Wrong { remaining: r } if r == remaining),
                "{e:?}"
            );
        }
        assert!(matches!(
            redeem(
                &mut store,
                &PairSecret::Pin(bad.clone()),
                &dev("evil"),
                "",
                Time(1)
            ),
            Err(PairError::Burned)
        ));
        assert!(
            matches!(
                redeem(
                    &mut store,
                    &PairSecret::Pin(pin.clone()),
                    &dev("phone-1"),
                    "",
                    Time(2)
                ),
                Err(PairError::NoPin)
            ),
            "作廢之後正確的 PIN 也不能用"
        );
    }

    #[test]
    fn repairing_replaces_the_old_token_and_self_pairing_is_refused() {
        let (_tmp, mut store) = lib();
        let first = pair(&mut store, &dev("phone-1"), "a", Time(1)).unwrap();
        let second = pair(&mut store, &dev("phone-1"), "b", Time(2)).unwrap();
        assert_eq!(
            device_for_token(&store, &first).unwrap(),
            None,
            "舊權杖失效"
        );
        assert_eq!(
            device_for_token(&store, &second).unwrap(),
            Some(dev("phone-1"))
        );
        let me = store.device().clone();
        assert!(matches!(
            pair(&mut store, &me, "", Time(3)),
            Err(PairError::SelfDevice)
        ));
    }

    #[test]
    fn paired_devices_lists_who_holds_a_token_with_pairing_and_sync_times() {
        let (_tmp, mut store) = lib();
        assert_eq!(paired_devices(&store).unwrap(), vec![]);
        pair(&mut store, &dev("phone-1"), "Pixel 9", Time(10)).unwrap();
        pair(&mut store, &dev("tablet"), "平板", Time(20)).unwrap();
        note_synced(&mut store, &dev("tablet"), Time(25)).unwrap();
        assert_eq!(
            paired_devices(&store).unwrap(),
            vec![
                PairedDevice {
                    id: dev("phone-1"),
                    name: "Pixel 9".into(),
                    paired_at: Time(10),
                    last_sync_at: None,
                },
                PairedDevice {
                    id: dev("tablet"),
                    name: "平板".into(),
                    paired_at: Time(20),
                    last_sync_at: Some(Time(25)),
                },
            ]
        );
    }

    #[test]
    fn unpairing_forgets_the_token_and_only_that_device() {
        let (_tmp, mut store) = lib();
        let phone = pair(&mut store, &dev("phone-1"), "Pixel 9", Time(10)).unwrap();
        let tablet = pair(&mut store, &dev("tablet"), "平板", Time(20)).unwrap();
        note_synced(&mut store, &dev("phone-1"), Time(15)).unwrap();

        let removed = unpair(&mut store, &dev("phone-1")).unwrap();
        assert_eq!(
            removed,
            Some(PairedDevice {
                id: dev("phone-1"),
                name: "Pixel 9".into(),
                paired_at: Time(10),
                last_sync_at: Some(Time(15)),
            })
        );
        assert_eq!(
            device_for_token(&store, &phone).unwrap(),
            None,
            "撤銷後權杖失效"
        );
        assert_eq!(
            device_for_token(&store, &tablet).unwrap(),
            Some(dev("tablet")),
            "別台照常"
        );
        assert_eq!(
            paired_devices(&store)
                .unwrap()
                .into_iter()
                .map(|d| d.id)
                .collect::<Vec<_>>(),
            vec![dev("tablet")]
        );
        assert_eq!(
            unpair(&mut store, &dev("phone-1")).unwrap(),
            None,
            "再撤一次沒事"
        );
        assert_eq!(unpair(&mut store, &dev("nobody")).unwrap(), None);
        let me = store.device().clone();
        assert_eq!(unpair(&mut store, &me).unwrap(), None, "電腦自己不在名單上");

        note_synced(&mut store, &dev("phone-1"), Time(30)).unwrap();
        let again = pair(&mut store, &dev("phone-1"), "Pixel 9", Time(40)).unwrap();
        assert_eq!(
            device_for_token(&store, &again).unwrap(),
            Some(dev("phone-1"))
        );
        let relisted = paired_devices(&store).unwrap();
        assert_eq!(
            relisted
                .iter()
                .find(|d| d.id == dev("phone-1"))
                .unwrap()
                .last_sync_at,
            None,
            "撤銷後的同步紀錄不會被記，重新配對從沒同步過開始"
        );
    }

    #[test]
    fn the_library_never_stores_the_token_itself() {
        let (_tmp, mut store) = lib();
        let token = pair(&mut store, &dev("phone-1"), "a", Time(1)).unwrap();
        let stored: String = store
            .conn()
            .query_row(
                "SELECT token_sha256 FROM devices WHERE id = 'phone-1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_ne!(stored, token.to_string());
        assert_eq!(stored, token.digest_hex());
    }

    #[test]
    fn pins_and_tokens_parse_only_their_own_shape() {
        assert!("012345".parse::<Pin>().is_ok());
        assert!("12345".parse::<Pin>().is_err());
        assert!("12345a".parse::<Pin>().is_err());
        let t = DeviceToken::generate();
        assert_eq!(t.to_string().parse::<DeviceToken>().unwrap(), t);
        assert!(t.to_string().to_uppercase().parse::<DeviceToken>().is_err());
        assert!(
            !format!("{t:?}").contains(&t.to_string()),
            "Debug 不印整串權杖"
        );
        assert_eq!(clean_name("  Pixel\u{0007} 9 \n"), "Pixel 9");
        for _ in 0..200 {
            let p = Pin::generate();
            assert!(p.as_str().parse::<Pin>().is_ok(), "{}", p.as_str());
        }
    }
}
