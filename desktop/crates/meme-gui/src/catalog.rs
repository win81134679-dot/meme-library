//! 畫面要的清單：圖牆、最近、回收區、已配對的裝置、用量。
//!
//! 寫入一律走 `meme_core`（`Store::record`、`tags::add`、`ingest::add`）；這裡另開一條只讀的連線查 `memes`、`devices`，
//! 因為 `Store` 沒有列清單的 API，而 M3 不改 meme-core。表與欄位的名字跟 `store.rs` 的 SCHEMA 綁在一起，
//! 測試都對真的 `Store::init` 建出來的庫跑，schema 改了這裡的測試會先紅。

use std::path::Path;
use std::time::Duration;

use meme_core::model::{MemeFacts, MemeId, Time};
use meme_core::store::{DB_FILE, Store};
use rusqlite::{Connection, OpenFlags, OptionalExtension};

pub type Result<T> = std::result::Result<T, String>;

const DAY_MS: i64 = 24 * 3600 * 1000;

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub facts: MemeFacts,
    pub favorite: bool,
    pub use_count: u32,
    pub last_used_at: Option<Time>,
    pub deleted_at: Option<Time>,
}

impl Item {
    pub fn id(&self) -> MemeId {
        self.facts.id
    }

    /// 回收區保留 `keep` 天時還剩幾天（最少 0）。
    pub fn days_left(&self, now: Time, keep: i64) -> i64 {
        let Some(at) = self.deleted_at else {
            return keep;
        };
        (keep - (now.0 - at.0).max(0) / DAY_MS).max(0)
    }

    /// 回收區放滿 `keep` 天了：原圖可以清掉。
    pub fn expired(&self, now: Time, keep: i64) -> bool {
        self.deleted_at
            .is_some_and(|at| now.0 - at.0 >= keep * DAY_MS)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Order {
    #[default]
    Added,
    MostUsed,
    RecentlyUsed,
}

impl Order {
    pub const ALL: [Order; 3] = [Order::Added, Order::MostUsed, Order::RecentlyUsed];

    pub fn label(self) -> &'static str {
        match self {
            Order::Added => "最近加入",
            Order::MostUsed => "最常用",
            Order::RecentlyUsed => "最近用過",
        }
    }
}

/// 別台（手機）同步進來的新圖，一台一筆：「從 Pixel 9 收到 3 張新圖」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrival {
    /// 那台配對時報的名字；沒有名字（或沒配對過、經別台轉來）是空字串。
    pub name: String,
    pub count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    pub count: u64,
    pub bytes: u64,
    pub trash: u64,
}

pub struct Catalog {
    conn: Connection,
}

impl Catalog {
    pub fn open(dir: &Path) -> Result<Catalog> {
        let conn = Connection::open_with_flags(
            dir.join(DB_FILE),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| format!("打不開庫的索引：{e}"))?;
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        Ok(Catalog { conn })
    }

    /// `changes` 最後一筆的位置。別的行程（同步、命令列）寫了東西它就會變，畫面拿它決定要不要重讀清單。
    pub fn head(&self) -> Result<i64> {
        self.conn
            .query_row("SELECT COALESCE(MAX(pos), 0) FROM changes", [], |r| {
                r.get(0)
            })
            .map_err(|e| e.to_string())
    }

    fn items(&self, where_clause: &str, order_by: &str) -> Result<Vec<Item>> {
        let sql = format!(
            "SELECT facts, favorite, use_count, last_used_at, deleted_at FROM memes
             WHERE facts IS NOT NULL AND {where_clause} ORDER BY {order_by}"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        rows.map(|row| {
            let (facts, favorite, use_count, last_used_at, deleted_at) =
                row.map_err(|e| e.to_string())?;
            Ok(Item {
                facts: serde_json::from_str(&facts).map_err(|e| format!("庫裡的圖壞了：{e}"))?,
                favorite: favorite != 0,
                use_count: u32::try_from(use_count).unwrap_or(u32::MAX),
                last_used_at: last_used_at.map(Time),
                deleted_at: deleted_at.map(Time),
            })
        })
        .collect()
    }

    /// 不在回收區的圖。
    pub fn live(&self, order: Order) -> Result<Vec<Item>> {
        let by = match order {
            Order::Added => "added_at DESC, pos DESC",
            Order::MostUsed => "use_count DESC, last_used_at DESC, pos DESC",
            Order::RecentlyUsed => "last_used_at IS NULL, last_used_at DESC, pos DESC",
        };
        self.items("deleted_at IS NULL", by)
    }

    /// 用過的圖，最近用的在前。
    pub fn recently_used(&self, limit: usize) -> Result<Vec<Item>> {
        let mut v = self.items(
            "deleted_at IS NULL AND last_used_at IS NOT NULL",
            "last_used_at DESC, pos DESC",
        )?;
        v.truncate(limit);
        Ok(v)
    }

    /// 回收區，最近刪的在前。原圖已經被清掉（清空回收區）的不算：那張已經找不回來了。
    pub fn trash(&self, store: &Store) -> Result<Vec<Item>> {
        let mut v = self.items("deleted_at IS NOT NULL", "deleted_at DESC, pos DESC")?;
        v.retain(|i| store.blob_path(&i.facts.sha256, i.facts.kind).exists());
        Ok(v)
    }

    /// 從這張改出來的圖（編輯器另存的），不含回收區。
    pub fn derived_from(&self, id: MemeId) -> Result<Vec<MemeId>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id FROM memes WHERE deleted_at IS NULL
                 AND json_extract(facts, '$.derived_from.from') = ?1 ORDER BY pos",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([id.to_string()], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.map(|r| {
            r.map_err(|e| e.to_string())?
                .parse()
                .map_err(|e| format!("圖的 id：{e}"))
        })
        .collect()
    }

    /// `changes` 在 `after` 之後多出來、由別台寫的 `AddMeme`（同步進來的新圖），依裝置分組。
    /// 自己這台寫的（收圖、另存）不算。
    pub fn arrivals_since(&self, after: i64) -> Result<Vec<Arrival>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT COALESCE(d.name, ''), count(*) FROM changes c
                 LEFT JOIN devices d ON d.id = c.device
                 WHERE c.pos > ?1 AND COALESCE(d.is_self, 0) = 0
                   AND json_extract(c.op, '$.type') = 'add_meme'
                 GROUP BY c.device ORDER BY min(c.pos)",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([after], |r| {
                Ok(Arrival {
                    name: r.get(0)?,
                    count: r.get::<_, i64>(1)?.max(0) as u64,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.map(|r| r.map_err(|e| e.to_string())).collect()
    }

    pub fn usage(&self) -> Result<Usage> {
        let (count, bytes): (i64, i64) = self
            .conn
            .query_row(
                "SELECT count(*), COALESCE(SUM(json_extract(facts, '$.bytes')), 0) FROM memes
                 WHERE facts IS NOT NULL AND deleted_at IS NULL",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|e| e.to_string())?;
        let trash: i64 = self
            .conn
            .query_row(
                "SELECT count(*) FROM memes WHERE facts IS NOT NULL AND deleted_at IS NOT NULL",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        Ok(Usage {
            count: count.max(0) as u64,
            bytes: bytes.max(0) as u64,
            trash: trash.max(0) as u64,
        })
    }

    /// 這個 sha256 有沒有還在庫裡（不在回收區）的圖用著；清空回收區時用來決定能不能刪檔。
    fn sha_in_use(&self, sha: &str) -> Result<bool> {
        self.conn
            .query_row(
                "SELECT 1 FROM memes WHERE sha256 = ?1 AND deleted_at IS NULL LIMIT 1",
                [sha],
                |_| Ok(()),
            )
            .optional()
            .map(|r| r.is_some())
            .map_err(|e| e.to_string())
    }

    /// 清空回收區：刪掉這些圖的原圖與縮圖檔（同一個檔還有別張活著的圖在用就留著）。庫裡的紀錄留著當墳碑，
    /// 跟 PLAN 寫的 `meme gc` 是同一件事：刪除早在 `Delete` 那一步就發生了，這裡只是不等 30 天就回收空間。
    /// 回傳刪掉幾個檔。
    pub fn purge(&self, store: &Store, items: &[Item]) -> Result<usize> {
        let mut removed = 0;
        for item in items.iter().filter(|i| i.deleted_at.is_some()) {
            let sha = &item.facts.sha256;
            if self.sha_in_use(&sha.to_string())? {
                continue;
            }
            for path in [store.blob_path(sha, item.facts.kind), store.thumb_path(sha)] {
                match std::fs::remove_file(&path) {
                    Ok(()) => removed += 1,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(format!("刪不掉 {}：{e}", path.display())),
                }
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use meme_core::ingest::{self, Added};
    use meme_core::model::{Op, Source};

    /// 不同顏色、不同尺寸的 PNG，sha256 都不同、pHash 也離得遠。
    pub fn png(seed: u8, w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_fn(w, h, |x, y| {
            let v = ((x * 7 + y * 13) as u8).wrapping_mul(seed | 1);
            if (x / 8 + y / 8 + u32::from(seed)) % 2 == 0 {
                image::Rgba([v, seed.wrapping_mul(37), 255 - v, 255])
            } else {
                image::Rgba([seed.wrapping_mul(91), v, 40, 255])
            }
        });
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    pub fn library(n: u8) -> (tempfile::TempDir, Store, Vec<MemeId>) {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::init(tmp.path()).unwrap();
        let mut ids = Vec::new();
        for k in 0..n {
            let added = ingest::add(
                &mut store,
                &png(k * 29 + 3, 40 + u32::from(k) * 3, 30),
                Source::Clipboard,
            )
            .unwrap();
            ids.push(match added {
                Added::New(id) | Added::NearDuplicate { id, .. } => id,
                Added::Duplicate(_) => panic!("測試圖重複了"),
            });
        }
        (tmp, store, ids)
    }

    #[test]
    fn live_lists_new_pictures_first_and_hides_the_trash() {
        let (tmp, mut store, ids) = library(4);
        let cat = Catalog::open(tmp.path()).unwrap();
        let live: Vec<MemeId> = cat
            .live(Order::Added)
            .unwrap()
            .iter()
            .map(Item::id)
            .collect();
        assert_eq!(live, ids.iter().rev().copied().collect::<Vec<_>>());

        let head = cat.head().unwrap();
        store
            .record(Op::Delete { id: ids[1] }, Time::now())
            .unwrap();
        assert!(cat.head().unwrap() > head, "寫入後 head 會變");
        let live: Vec<MemeId> = cat
            .live(Order::Added)
            .unwrap()
            .iter()
            .map(Item::id)
            .collect();
        assert!(!live.contains(&ids[1]));
        let trash = cat.trash(&store).unwrap();
        assert_eq!(trash.iter().map(Item::id).collect::<Vec<_>>(), vec![ids[1]]);
        assert_eq!(trash[0].days_left(Time::now(), 30), 30);
        assert_eq!(
            cat.usage().unwrap(),
            Usage {
                count: 3,
                bytes: cat
                    .live(Order::Added)
                    .unwrap()
                    .iter()
                    .map(|i| i.facts.bytes)
                    .sum(),
                trash: 1
            }
        );
    }

    #[test]
    fn used_pictures_sort_by_count_and_by_time() {
        let (tmp, mut store, ids) = library(3);
        let cat = Catalog::open(tmp.path()).unwrap();
        for (id, at) in [(ids[0], 10), (ids[2], 20), (ids[2], 30)] {
            store
                .record(Op::Used { id, at: Time(at) }, Time(at))
                .unwrap();
        }
        let most: Vec<MemeId> = cat
            .live(Order::MostUsed)
            .unwrap()
            .iter()
            .map(Item::id)
            .collect();
        assert_eq!(most, vec![ids[2], ids[0], ids[1]]);
        let recent: Vec<MemeId> = cat
            .recently_used(10)
            .unwrap()
            .iter()
            .map(Item::id)
            .collect();
        assert_eq!(recent, vec![ids[2], ids[0]], "沒用過的不在「最近用過」");
        let by_time: Vec<MemeId> = cat
            .live(Order::RecentlyUsed)
            .unwrap()
            .iter()
            .map(Item::id)
            .collect();
        assert_eq!(by_time, vec![ids[2], ids[0], ids[1]], "沒用過的排最後");
    }

    #[test]
    fn days_left_counts_down_from_thirty() {
        let (_tmp, _store, ids) = library(0);
        assert!(ids.is_empty());
        let (_, store, ids) = library(1);
        let mut item = Catalog::open(store.dir())
            .unwrap()
            .live(Order::Added)
            .unwrap()
            .remove(0);
        assert_eq!(item.id(), ids[0]);
        assert!(!item.expired(Time(DAY_MS * 400), 30), "沒刪的不會到期");
        item.deleted_at = Some(Time(0));
        assert_eq!(item.days_left(Time(DAY_MS * 4 + 5), 30), 26);
        assert_eq!(item.days_left(Time(DAY_MS * 4 + 5), 7), 3, "保留 7 天");
        assert_eq!(item.days_left(Time(DAY_MS * 400), 30), 0);
        assert!(!item.expired(Time(DAY_MS * 7 - 1), 7));
        assert!(item.expired(Time(DAY_MS * 7), 7), "放滿 7 天就到期");
    }

    #[test]
    fn purge_removes_the_files_and_the_trash_entry_but_keeps_shared_files() {
        let (tmp, mut store, ids) = library(2);
        let cat = Catalog::open(tmp.path()).unwrap();
        store
            .record(Op::Delete { id: ids[0] }, Time::now())
            .unwrap();
        let trash = cat.trash(&store).unwrap();
        let facts = &trash[0].facts;
        let blob = store.blob_path(&facts.sha256, facts.kind);
        assert!(blob.exists());
        assert_eq!(cat.purge(&store, &trash).unwrap(), 2, "原圖與縮圖");
        assert!(!blob.exists() && !store.thumb_path(&facts.sha256).exists());
        assert!(
            cat.trash(&store).unwrap().is_empty(),
            "清掉的不再出現在回收區"
        );
        assert_eq!(cat.live(Order::Added).unwrap().len(), 1, "活著的圖不受影響");
        assert_eq!(cat.purge(&store, &trash).unwrap(), 0, "重跑不出錯");

        let live = cat.live(Order::Added).unwrap();
        let mut fake = live[0].clone();
        fake.deleted_at = Some(Time(1));
        assert_eq!(
            cat.purge(&store, &[fake]).unwrap(),
            0,
            "還有活著的圖在用同一個檔就不刪"
        );
        assert!(
            store
                .blob_path(&live[0].facts.sha256, live[0].facts.kind)
                .exists()
        );
    }

    #[test]
    fn arrivals_count_only_new_pictures_written_by_other_devices() {
        let (tmp, mut store, ids) = library(1);
        let cat = Catalog::open(tmp.path()).unwrap();
        let head = cat.head().unwrap();
        let phone: meme_core::model::DeviceId = "phone-1234567890abcdef".parse().unwrap();
        let (pin, _) = meme_core::token::new_pin(&mut store, Time(0)).unwrap();
        meme_core::token::redeem(
            &mut store,
            &meme_core::token::PairSecret::Pin(pin),
            &phone,
            "Pixel 9",
            Time(1),
        )
        .unwrap();
        let tmp2 = tempfile::tempdir().unwrap();
        let other = Store::init(tmp2.path()).unwrap();
        let unknown = other.device().clone();
        for (k, seq, dev) in [
            (0u64, 1u64, &phone),
            (1, 2, &phone),
            (2, 3, &phone),
            (3, 1, &unknown),
        ] {
            let facts = meme_core::model::MemeFacts {
                id: MemeId::generate(),
                ..store.meme(ids[0]).unwrap().unwrap().facts.clone()
            };
            let change = meme_core::model::Change {
                device: dev.clone(),
                seq: meme_core::model::Seq(seq),
                lamport: meme_core::model::Lamport(100 + k),
                at: Time(5),
                op: Op::AddMeme(facts),
            };
            store.apply(&change).unwrap();
        }
        let id = cat.live(Order::Added).unwrap()[0].id();
        store
            .record(Op::SetFavorite { id, on: true }, Time::now())
            .unwrap();
        ingest::add(&mut store, &png(77, 50, 30), Source::Clipboard).unwrap();
        assert_eq!(
            cat.arrivals_since(head).unwrap(),
            vec![
                Arrival {
                    name: "Pixel 9".into(),
                    count: 3
                },
                Arrival {
                    name: String::new(),
                    count: 1
                }
            ],
            "自己收的圖、改收藏不算；沒配對過的裝置沒有名字"
        );
        assert!(
            cat.arrivals_since(cat.head().unwrap()).unwrap().is_empty(),
            "看過的不再算一次"
        );
    }

    #[test]
    fn derived_pictures_are_listed() {
        let (tmp, mut store, ids) = library(1);
        let cat = Catalog::open(tmp.path()).unwrap();
        assert!(cat.derived_from(ids[0]).unwrap().is_empty());
        let derived = ingest::add_derived(
            &mut store,
            &png(201, 64, 48),
            Source::Editor,
            Some(meme_core::model::Derived {
                from: ids[0],
                edit_doc: meme_core::edit::EditDoc::single(ids[0]),
            }),
        )
        .unwrap();
        let (Added::New(derived) | Added::NearDuplicate { id: derived, .. }) = derived else {
            panic!("另存的圖應該是新的：{derived:?}");
        };
        assert_eq!(cat.derived_from(ids[0]).unwrap(), vec![derived]);
        store
            .record(Op::Delete { id: derived }, Time::now())
            .unwrap();
        assert!(cat.derived_from(ids[0]).unwrap().is_empty(), "回收區的不算");
    }
}
