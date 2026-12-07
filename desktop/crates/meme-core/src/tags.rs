//! 標籤：扁平的名字集合，沒有階層；「收藏」是 `Op::SetFavorite` 的布林，不是一個叫「收藏」的標籤。
//!
//! 標籤的身分仍是它的名字（`TagId`，大小寫原樣保留，跨裝置同步靠它）；「LOL」與「lol」、「ＬＯＬ」要不要當成同一個，
//! 在這裡決定：**比對時不分大小寫、全形半形視為相同**（`fold`）。加標籤時如果庫裡已經有 fold 後相同的名字，
//! 就沿用最早出現的那個拼法，所以使用者打 `lol` 不會在畫面上多出第二個標籤。

use crate::model::{MemeId, Op, ParseError, TagId, Time};
use crate::store::{Store, StoreError};

#[derive(Debug, thiserror::Error)]
pub enum TagError {
    #[error("標籤名字不能是空的")]
    Empty,
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<ParseError> for TagError {
    fn from(_: ParseError) -> Self {
        TagError::Empty
    }
}

type Result<T> = std::result::Result<T, TagError>;

/// 比對用的樣子：全形英數與標點（U+FF01–FF5E）換成半形、全形空白換成空白、轉小寫。
/// 一個字元換一個字元，所以 fold 前後的字元位置一一對得上（搜尋結果用它從原文切出命中片段）。
pub fn fold(s: &str) -> String {
    half_width(s).chars().map(lower_char).collect()
}

/// 全形英數與標點（U+FF01–FF5E）換成半形、全形空白換成空白；大小寫不動。新標籤用這個樣子存。
pub fn half_width(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{3000}' => ' ',
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(u32::from(c) - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect()
}

fn lower_char(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

/// 使用者打的名字變成 `TagId`：全形字轉半形（`ＬＯＬ` 存成 `LOL`，全形 ＃ 也是開頭的 #），大小寫照打的。
pub fn parse(name: &str) -> Result<TagId> {
    let name = half_width(name);
    Ok(name.parse()?)
}

/// 庫裡已經有的、fold 後跟 `name` 相同的標籤（最早出現的拼法）；沒有就是 `name` 本身。
pub fn canonical(store: &Store, name: &str) -> Result<TagId> {
    let wanted = parse(name)?;
    let key = fold(wanted.as_str());
    let mut stmt = store
        .conn()
        .prepare("SELECT name FROM tags ORDER BY id")
        .map_err(StoreError::from)?;
    let names = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(StoreError::from)?;
    for existing in names {
        let existing = existing.map_err(StoreError::from)?;
        if fold(&existing) == key
            && let Ok(tag) = existing.parse()
        {
            return Ok(tag);
        }
    }
    Ok(wanted)
}

/// 幫一張圖加標籤，回實際用的拼法。已經有了就再寫一筆也無妨（`Lww` 收斂）。
pub fn add(store: &mut Store, id: MemeId, name: &str, at: Time) -> Result<TagId> {
    require_meme(store, id)?;
    let tag = canonical(store, name)?;
    store.record(
        Op::TagAdd {
            id,
            tag: tag.clone(),
        },
        at,
    )?;
    Ok(tag)
}

/// 拿掉一張圖的標籤（不分大小寫、全半形）。這張圖沒有這個標籤時回 `None`、什麼都不寫。
pub fn remove(store: &mut Store, id: MemeId, name: &str, at: Time) -> Result<Option<TagId>> {
    let key = fold(parse(name)?.as_str());
    let meme = require_meme(store, id)?;
    let Some(tag) = meme.tags.into_iter().find(|t| fold(t.as_str()) == key) else {
        return Ok(None);
    };
    store.record(
        Op::TagRemove {
            id,
            tag: tag.clone(),
        },
        at,
    )?;
    Ok(Some(tag))
}

fn require_meme(store: &Store, id: MemeId) -> Result<crate::model::Meme> {
    store
        .meme(id)?
        .ok_or_else(|| TagError::Store(StoreError::UnknownMeme(id)))
}

/// 庫裡每個標籤與用到它的圖數（不含回收區的圖），多的在前、同數量依名字。
pub fn all(store: &Store) -> Result<Vec<(TagId, u64)>> {
    let mut stmt = store
        .conn()
        .prepare(
            "SELECT t.name, count(*) AS n FROM meme_tags mt
             JOIN tags t ON t.id = mt.tag_id
             JOIN memes m ON m.id = mt.meme_id
             WHERE mt.present = 1 AND m.deleted_at IS NULL AND m.facts IS NOT NULL
             GROUP BY t.id ORDER BY n DESC, t.name",
        )
        .map_err(StoreError::from)?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map_err(StoreError::from)?;
    let mut out = Vec::new();
    for row in rows {
        let (name, n) = row.map_err(StoreError::from)?;
        let tag = name
            .parse()
            .map_err(|e| TagError::Store(StoreError::Corrupt(format!("標籤 {name:?}：{e}"))))?;
        out.push((tag, u64::try_from(n).unwrap_or(0)));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MediaKind, MemeFacts, PHash, Sha256, Source};

    pub(crate) fn store_with(n: u128) -> (tempfile::TempDir, Store, Vec<MemeId>) {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::init(tmp.path()).unwrap();
        let ids = (1..=n)
            .map(|i| {
                let id = MemeId::from_parts(1_765_000_000_000 + i as u64, i);
                let facts = MemeFacts {
                    id,
                    sha256: Sha256::from_bytes([i as u8; 32]),
                    phash: PHash(i as u64),
                    kind: MediaKind::Png,
                    width: 10,
                    height: 10,
                    bytes: 1,
                    added_at: Time(i as i64),
                    source: Source::Clipboard,
                    derived_from: None,
                };
                store.record(Op::AddMeme(facts), Time(i as i64)).unwrap();
                id
            })
            .collect();
        (tmp, store, ids)
    }

    #[test]
    fn fold_ignores_case_and_full_width_but_keeps_positions() {
        assert_eq!(fold("ＬＯＬ　Ok！"), "lol ok!");
        assert_eq!(fold("加班"), "加班");
        for s in ["İstanbul", "ΑΣ", "ＡＢＣ加班", "ß"] {
            assert_eq!(fold(s).chars().count(), s.chars().count(), "{s}");
        }
    }

    #[test]
    fn a_brand_new_tag_is_stored_in_half_width_but_keeps_its_case() {
        let (_tmp, mut store, ids) = store_with(1);
        let tag = add(&mut store, ids[0], "＃Ｍｏｎｄａｙ", Time(10)).unwrap();
        assert_eq!(tag.as_str(), "Monday");
    }

    #[test]
    fn a_new_spelling_reuses_the_first_one_in_the_library() {
        let (_tmp, mut store, ids) = store_with(2);
        assert_eq!(
            add(&mut store, ids[0], "LOL", Time(10)).unwrap().as_str(),
            "LOL"
        );
        assert_eq!(
            add(&mut store, ids[1], "ｌｏｌ", Time(11))
                .unwrap()
                .as_str(),
            "LOL"
        );
        assert_eq!(
            add(&mut store, ids[1], "#lol", Time(12)).unwrap().as_str(),
            "LOL"
        );
        let all = all(&store).unwrap();
        assert_eq!(all.len(), 1, "三種拼法只有一個標籤：{all:?}");
        assert_eq!(all[0].1, 2);
    }

    #[test]
    fn remove_finds_the_tag_whatever_its_spelling_and_is_a_no_op_when_absent() {
        let (_tmp, mut store, ids) = store_with(1);
        add(&mut store, ids[0], "Monday", Time(10)).unwrap();
        assert_eq!(
            remove(&mut store, ids[0], "ＭＯＮＤＡＹ", Time(11))
                .unwrap()
                .unwrap()
                .as_str(),
            "Monday"
        );
        assert!(store.meme(ids[0]).unwrap().unwrap().tags.is_empty());
        assert_eq!(
            remove(&mut store, ids[0], "Monday", Time(12)).unwrap(),
            None
        );
    }

    #[test]
    fn empty_names_and_unknown_memes_are_refused() {
        let (_tmp, mut store, ids) = store_with(1);
        assert!(matches!(
            add(&mut store, ids[0], " # ", Time(1)),
            Err(TagError::Empty)
        ));
        assert!(matches!(
            add(&mut store, MemeId::from_parts(9, 9), "x", Time(1)),
            Err(TagError::Store(StoreError::UnknownMeme(_)))
        ));
    }

    #[test]
    fn favourite_is_a_boolean_and_never_becomes_a_tag() {
        let (_tmp, mut store, ids) = store_with(1);
        store
            .record(
                Op::SetFavorite {
                    id: ids[0],
                    on: true,
                },
                Time(5),
            )
            .unwrap();
        let meme = store.meme(ids[0]).unwrap().unwrap();
        assert!(meme.favorite);
        assert!(meme.tags.is_empty());
        assert!(all(&store).unwrap().is_empty());
    }

    #[test]
    fn trashed_memes_do_not_count_toward_a_tag() {
        let (_tmp, mut store, ids) = store_with(2);
        add(&mut store, ids[0], "加班", Time(10)).unwrap();
        add(&mut store, ids[1], "加班", Time(11)).unwrap();
        store.record(Op::Delete { id: ids[1] }, Time(12)).unwrap();
        assert_eq!(all(&store).unwrap()[0].1, 1);
    }
}
