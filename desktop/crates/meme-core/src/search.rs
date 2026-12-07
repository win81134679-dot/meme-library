//! 全文搜尋。語法：空白（含全形空白）分隔的詞**全部**要命中；`#標籤` 只比標籤名；其餘的詞比備註、OCR 的字與標籤名，
//! 一律是子字串比對、不分大小寫、全形半形視為相同（`tags::fold`）。
//!
//! 1 到 2 個字的詞走 `LIKE '%詞%'`（FTS5 的 trigram 要至少 3 個字才有東西可比），3 個字以上走 FTS5 trigram。
//! 回收區的圖不出現。排序：標籤完全命中 > 備註命中 > 標籤部分命中 > OCR 命中，每個詞取它最好的那一欄、各詞相加，
//! 同分看最近使用、再看收進來的先後。每筆結果附命中的欄位與片段，畫面要標出「這張是因為哪裡中的」。

use std::collections::HashMap;

use rusqlite::params_from_iter;

use crate::model::{MemeId, Time};
use crate::store::{Store, StoreError};
use crate::tags::fold;

type Result<T> = std::result::Result<T, StoreError>;

const SCORE_TAG_EXACT: u32 = 4;
const SCORE_NOTE: u32 = 3;
const SCORE_TAG_PART: u32 = 2;
const SCORE_OCR: u32 = 1;

/// 命中片段在命中字之前、之後各留多少字。
const SNIPPET_BEFORE: usize = 10;
const SNIPPET_AFTER: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Term {
    /// 比備註、OCR、標籤名。內容是 fold 過的。
    Text(String),
    /// `#標籤`：只比標籤名。內容是 fold 過的、不含 `#`。
    Tag(String),
}

impl Term {
    pub fn needle(&self) -> &str {
        match self {
            Term::Text(s) | Term::Tag(s) => s,
        }
    }

    /// 3 個字以上才走 FTS5 trigram；更短的 trigram 比不出東西，改走 `LIKE`。
    pub fn uses_fts(&self) -> bool {
        self.needle().chars().count() >= 3
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Query {
    pub terms: Vec<Term>,
}

impl Query {
    /// 使用者打的一行字。沒有內容的詞（單獨一個 `#`）與重複的詞丟掉；全空就是沒有詞，搜不到任何東西。
    pub fn parse(input: &str) -> Query {
        let mut terms: Vec<Term> = Vec::new();
        for word in input.split_whitespace() {
            let word = fold(word);
            let term = match word.strip_prefix('#') {
                Some(tag) => Term::Tag(tag.trim_start_matches('#').to_string()),
                None => Term::Text(word),
            };
            if !term.needle().is_empty() && !terms.contains(&term) {
                terms.push(term);
            }
        }
        Query { terms }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Tag,
    Note,
    Ocr,
}

/// 命中的那一小段原文。`start..end` 是 `text` 裡的字元位置（不是位元組）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub text: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldMatch {
    pub term: String,
    pub field: Field,
    /// 標籤才有意義：這個詞等於整個標籤名。
    pub exact: bool,
    pub snippet: Snippet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub id: MemeId,
    pub score: u32,
    pub last_used_at: Option<Time>,
    /// 每個詞在每個命中的欄位各一筆，分數高的欄位在前。
    pub matches: Vec<FieldMatch>,
}

struct Candidate {
    pos: i64,
    id: MemeId,
    last_used_at: Option<Time>,
    added_at: i64,
    score: u32,
    /// 每個詞命中了哪些欄位：(備註, 標籤部分, 標籤完全, OCR)。
    flags: Vec<Flags>,
}

#[derive(Clone, Copy, Default)]
struct Flags {
    note: bool,
    tag: bool,
    tag_exact: bool,
    ocr: bool,
}

impl Flags {
    fn score(self) -> u32 {
        let mut best = 0;
        if self.tag_exact {
            best = best.max(SCORE_TAG_EXACT);
        }
        if self.note {
            best = best.max(SCORE_NOTE);
        }
        if self.tag {
            best = best.max(SCORE_TAG_PART);
        }
        if self.ocr {
            best = best.max(SCORE_OCR);
        }
        best
    }
}

/// 搜尋。`limit` 是最多回幾筆（排序後取前面）。
pub fn search(store: &Store, query: &Query, limit: usize) -> Result<Vec<Hit>> {
    let mut candidates: Option<HashMap<i64, Candidate>> = None;
    for (n, term) in query.terms.iter().enumerate() {
        let rows = term_rows(store, term)?;
        candidates = Some(match candidates {
            None => rows
                .into_iter()
                .map(|r| {
                    let mut flags = vec![Flags::default(); query.terms.len()];
                    flags[n] = r.flags;
                    let cand = Candidate {
                        pos: r.pos,
                        id: r.id,
                        last_used_at: r.last_used_at,
                        added_at: r.added_at,
                        score: 0,
                        flags,
                    };
                    (r.pos, cand)
                })
                .collect(),
            Some(mut prev) => {
                let hit: HashMap<i64, Flags> = rows.into_iter().map(|r| (r.pos, r.flags)).collect();
                prev.retain(|pos, cand| {
                    let Some(&f) = hit.get(pos) else { return false };
                    cand.flags[n] = f;
                    true
                });
                prev
            }
        });
    }
    let mut found: Vec<Candidate> = candidates.unwrap_or_default().into_values().collect();
    for c in &mut found {
        c.score = c.flags.iter().map(|f| f.score()).sum();
    }
    found.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(b.last_used_at.cmp(&a.last_used_at))
            .then(b.added_at.cmp(&a.added_at))
            .then(b.pos.cmp(&a.pos))
    });
    found.truncate(limit);
    found
        .into_iter()
        .map(|c| {
            let matches = describe(store, &c, &query.terms)?;
            Ok(Hit {
                id: c.id,
                score: c.score,
                last_used_at: c.last_used_at,
                matches,
            })
        })
        .collect()
}

struct Row {
    pos: i64,
    id: MemeId,
    last_used_at: Option<Time>,
    added_at: i64,
    flags: Flags,
}

/// 一個詞命中的所有（沒刪除的）圖與命中的欄位。
fn term_rows(store: &Store, term: &Term) -> Result<Vec<Row>> {
    let needle = term.needle();
    let tags_only = matches!(term, Term::Tag(_));
    // 欄位旗標用 instr（不用逸出 % 與 _，也不分大小寫的問題：fts 表裡的字已經 fold 過了）。
    let flags = "instr(search.note, ?1) > 0, instr(search.tags, ?1) > 0,
                 instr(char(10) || search.tags || char(10), char(10) || ?1 || char(10)) > 0,
                 instr(search.ocr, ?1) > 0";
    let (filter, pattern) = if term.uses_fts() {
        let phrase = format!("\"{}\"", needle.replace('"', "\"\""));
        let column = if tags_only { "{tags} : " } else { "" };
        ("search MATCH ?2".to_string(), format!("{column}{phrase}"))
    } else {
        let like = format!("%{}%", escape_like(needle));
        let cols: &[&str] = if tags_only {
            &["search.tags"]
        } else {
            &["search.note", "search.tags", "search.ocr"]
        };
        let any = cols
            .iter()
            .map(|c| format!("{c} LIKE ?2 ESCAPE '\\'"))
            .collect::<Vec<_>>()
            .join(" OR ");
        (format!("({any})"), like)
    };
    let sql = format!(
        "SELECT m.pos, m.id, m.last_used_at, m.added_at, {flags}
         FROM search JOIN memes m ON m.pos = search.rowid
         WHERE {filter} AND m.deleted_at IS NULL AND m.facts IS NOT NULL"
    );
    let mut stmt = store.conn().prepare_cached(&sql)?;
    let rows = stmt.query_map(params_from_iter([needle, pattern.as_str()]), |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<i64>>(2)?,
            r.get::<_, i64>(3)?,
            Flags {
                note: r.get(4)?,
                tag: r.get(5)?,
                tag_exact: r.get(6)?,
                ocr: r.get(7)?,
            },
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (pos, id, last_used, added_at, mut flags) = row?;
        if tags_only {
            // 旗標是對整張 fts 表算的；`#詞` 只認標籤那兩個。
            flags.note = false;
            flags.ocr = false;
        }
        let id = id
            .parse()
            .map_err(|e| StoreError::Corrupt(format!("圖的 id：{e}")))?;
        out.push(Row {
            pos,
            id,
            last_used_at: last_used.map(Time),
            added_at,
            flags,
        });
    }
    Ok(out)
}

fn escape_like(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// 對最後要回的那幾筆讀回原文，切出每個命中欄位的片段。
fn describe(store: &Store, cand: &Candidate, terms: &[Term]) -> Result<Vec<FieldMatch>> {
    let (note, ocr): (String, String) = store.conn().query_row(
        "SELECT note, ocr FROM memes WHERE pos = ?1",
        [cand.pos],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let ocr: crate::model::OcrText = serde_json::from_str(&ocr)?;
    let ocr = ocr.plain();
    let mut stmt = store.conn().prepare_cached(
        "SELECT t.name FROM meme_tags mt JOIN tags t ON t.id = mt.tag_id
         WHERE mt.meme_id = ?1 AND mt.present = 1 ORDER BY t.name",
    )?;
    let tag_names = stmt
        .query_map([cand.id.to_string()], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut out = Vec::new();
    for (term, flags) in terms.iter().zip(&cand.flags) {
        let needle = term.needle();
        let mut mine: Vec<(u32, FieldMatch)> = Vec::new();
        if flags.tag || flags.tag_exact {
            for name in &tag_names {
                let folded = fold(name);
                if let Some(snippet) = snippet_of(name, needle) {
                    mine.push((
                        if folded == needle {
                            SCORE_TAG_EXACT
                        } else {
                            SCORE_TAG_PART
                        },
                        FieldMatch {
                            term: needle.to_string(),
                            field: Field::Tag,
                            exact: folded == needle,
                            snippet,
                        },
                    ));
                }
            }
        }
        if flags.note
            && let Some(snippet) = snippet_of(&note, needle)
        {
            mine.push((SCORE_NOTE, field_match(needle, Field::Note, snippet)));
        }
        if flags.ocr
            && let Some(snippet) = snippet_of(&ocr, needle)
        {
            mine.push((SCORE_OCR, field_match(needle, Field::Ocr, snippet)));
        }
        mine.sort_by_key(|a| std::cmp::Reverse(a.0));
        out.extend(mine.into_iter().map(|(_, m)| m));
    }
    Ok(out)
}

fn field_match(term: &str, field: Field, snippet: Snippet) -> FieldMatch {
    FieldMatch {
        term: term.to_string(),
        field,
        exact: false,
        snippet,
    }
}

/// 在 `text` 裡找 `needle`（已 fold）第一次出現的地方，切出同一行的前後文。
/// `fold` 是一個字元換一個字元，所以在 fold 後的字串找到的位置就是原文的位置。
pub fn snippet_of(text: &str, needle: &str) -> Option<Snippet> {
    let orig: Vec<char> = text.chars().collect();
    let folded: Vec<char> = fold(text).chars().collect();
    let want: Vec<char> = needle.chars().collect();
    if want.is_empty() || folded.len() < want.len() {
        return None;
    }
    let at = (0..=folded.len() - want.len()).find(|&i| folded[i..i + want.len()] == want[..])?;
    let line_start = orig[..at]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |p| p + 1);
    let line_end = orig[at + want.len()..]
        .iter()
        .position(|&c| c == '\n')
        .map_or(orig.len(), |p| at + want.len() + p);
    let start = line_start.max(at.saturating_sub(SNIPPET_BEFORE));
    let end = line_end.min(at + want.len() + SNIPPET_AFTER);
    let mut shown = String::new();
    let mut lead = 0;
    if start > line_start {
        shown.push('…');
        lead = 1;
    }
    shown.extend(&orig[start..end]);
    if end < line_end {
        shown.push('…');
    }
    Some(Snippet {
        text: shown,
        start: at - start + lead,
        end: at - start + lead + want.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        MediaKind, MemeFacts, OcrLine, OcrRect, OcrText, Op, PHash, Sha256, Source,
    };
    use crate::tags;

    struct Lib {
        _tmp: tempfile::TempDir,
        store: Store,
        next: u128,
    }

    impl Lib {
        fn new() -> Lib {
            let tmp = tempfile::tempdir().unwrap();
            let store = Store::init(tmp.path()).unwrap();
            Lib {
                _tmp: tmp,
                store,
                next: 1,
            }
        }

        fn meme(&mut self) -> MemeId {
            let i = self.next;
            self.next += 1;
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
            self.store
                .record(Op::AddMeme(facts), Time(i as i64))
                .unwrap();
            id
        }

        fn note(&mut self, id: MemeId, note: &str) {
            self.store
                .record(
                    Op::SetNote {
                        id,
                        note: note.into(),
                    },
                    Time(100),
                )
                .unwrap();
        }

        fn tag(&mut self, id: MemeId, name: &str) {
            tags::add(&mut self.store, id, name, Time(100)).unwrap();
        }

        fn ocr(&mut self, id: MemeId, lines: &[&str]) {
            let lines = lines
                .iter()
                .map(|t| OcrLine {
                    text: (*t).into(),
                    rect: OcrRect {
                        x: 0.0,
                        y: 0.0,
                        w: 1.0,
                        h: 1.0,
                    },
                })
                .collect();
            self.store.set_ocr(id, &OcrText::from_lines(lines)).unwrap();
        }

        fn find(&self, q: &str) -> Vec<MemeId> {
            search(&self.store, &Query::parse(q), 100)
                .unwrap()
                .into_iter()
                .map(|h| h.id)
                .collect()
        }

        fn hits(&self, q: &str) -> Vec<Hit> {
            search(&self.store, &Query::parse(q), 100).unwrap()
        }
    }

    #[test]
    fn terms_of_one_or_two_characters_use_like_and_three_or_more_use_fts() {
        assert!(!Term::Text("加".into()).uses_fts());
        assert!(!Term::Text("下班".into()).uses_fts());
        assert!(Term::Text("準時下".into()).uses_fts());
        assert!(!Term::Text("ok".into()).uses_fts());
        assert!(Term::Text("lol".into()).uses_fts());
    }

    #[test]
    fn a_single_character_finds_notes_and_ocr_that_contain_it() {
        let mut lib = Lib::new();
        let a = lib.meme();
        lib.note(a, "週五還在加班");
        let b = lib.meme();
        lib.ocr(b, &["老闆說今天加碼"]);
        let c = lib.meme();
        lib.note(c, "放假");
        let found = lib.find("加");
        assert!(
            found.contains(&a) && found.contains(&b) && !found.contains(&c),
            "{found:?}"
        );
    }

    #[test]
    fn three_or_more_characters_use_trigrams_and_match_inside_words() {
        let mut lib = Lib::new();
        let a = lib.meme();
        lib.ocr(a, &["老闆又改需求"]);
        let b = lib.meme();
        lib.ocr(b, &["老闆今天請客"]);
        assert_eq!(lib.find("又改需"), vec![a]);
        assert_eq!(lib.find("老闆又改需求"), vec![a]);
        let both = lib.find("老闆");
        assert!(
            both.len() == 2 && both.contains(&a) && both.contains(&b),
            "{both:?}"
        );
        assert_eq!(lib.find("需求改").len(), 0, "子字串不是亂序");
    }

    #[test]
    fn a_hash_tag_term_compares_tag_names_only() {
        let mut lib = Lib::new();
        let in_note = lib.meme();
        lib.note(in_note, "加班");
        let in_ocr = lib.meme();
        lib.ocr(in_ocr, &["加班到半夜"]);
        let tagged = lib.meme();
        lib.tag(tagged, "加班");
        assert_eq!(lib.find("#加班"), vec![tagged]);
        assert_eq!(lib.find("＃加班"), vec![tagged], "全形 # 也行");
        let plain = lib.find("加班");
        assert_eq!(plain.len(), 3);
        assert_eq!(plain[0], tagged, "標籤完全命中排最前面");
    }

    #[test]
    fn a_hash_tag_term_matches_part_of_a_tag_name_too() {
        let mut lib = Lib::new();
        let a = lib.meme();
        lib.tag(a, "週五加班");
        assert_eq!(lib.find("#加班"), vec![a]);
        assert_eq!(lib.find("#加班到底"), Vec::<MemeId>::new());
    }

    #[test]
    fn every_term_must_match_and_they_may_match_in_different_fields() {
        let mut lib = Lib::new();
        let a = lib.meme();
        lib.note(a, "下班");
        lib.ocr(a, &["老闆"]);
        let b = lib.meme();
        lib.note(b, "下班");
        let c = lib.meme();
        lib.tag(c, "心累");
        lib.note(c, "下班");
        assert_eq!(lib.find("下班 老闆"), vec![a]);
        assert_eq!(lib.find("下班 心累 #心累"), vec![c]);
        assert_eq!(lib.find("下班 下班").len(), 3, "重複的詞只算一次");
        assert_eq!(lib.find("下班　老闆"), vec![a], "全形空白也是分隔");
    }

    #[test]
    fn trashed_memes_do_not_appear_and_come_back_when_restored() {
        let mut lib = Lib::new();
        let a = lib.meme();
        lib.note(a, "準時下班");
        lib.tag(a, "下班");
        lib.ocr(a, &["下班了"]);
        for q in ["下", "下班", "準時下", "#下班"] {
            assert_eq!(lib.find(q), vec![a], "{q}");
        }
        lib.store.record(Op::Delete { id: a }, Time(200)).unwrap();
        for q in ["下", "下班", "準時下", "#下班"] {
            assert!(lib.find(q).is_empty(), "刪除後 {q}");
        }
        lib.store.record(Op::Restore { id: a }, Time(300)).unwrap();
        assert_eq!(lib.find("下班"), vec![a]);
    }

    #[test]
    fn ranking_is_exact_tag_then_note_then_ocr_and_ties_go_to_the_recently_used() {
        let mut lib = Lib::new();
        let ocr_hit = lib.meme();
        lib.ocr(ocr_hit, &["颱風假"]);
        let note_hit = lib.meme();
        lib.note(note_hit, "颱風假");
        let tag_hit = lib.meme();
        lib.tag(tag_hit, "颱風假");
        assert_eq!(lib.find("颱風假"), vec![tag_hit, note_hit, ocr_hit]);

        let older = lib.meme();
        lib.note(older, "颱風假");
        let used = lib.meme();
        lib.note(used, "颱風假");
        lib.store
            .record(
                Op::Used {
                    id: used,
                    at: Time(500),
                },
                Time(500),
            )
            .unwrap();
        let found = lib.find("颱風假");
        assert_eq!(
            &found[1..3],
            &[used, older][..],
            "同樣是備註命中，用過的在前；沒用過的新的在舊的前"
        );
    }

    #[test]
    fn matching_ignores_case_and_full_width_in_the_query_the_tag_and_the_text() {
        let mut lib = Lib::new();
        let a = lib.meme();
        lib.tag(a, "LOL");
        let b = lib.meme();
        lib.note(b, "Ｏｋ 收到");
        lib.ocr(b, &["MONDAY"]);
        assert_eq!(lib.find("lol"), vec![a]);
        assert_eq!(lib.find("ＬＯＬ"), vec![a]);
        assert_eq!(lib.find("#Lol"), vec![a]);
        assert_eq!(lib.find("ok"), vec![b]);
        assert_eq!(lib.find("monday"), vec![b]);
    }

    #[test]
    fn like_wildcards_in_the_query_are_literal() {
        let mut lib = Lib::new();
        let a = lib.meme();
        lib.note(a, "100%");
        let b = lib.meme();
        lib.note(b, "100 分");
        let c = lib.meme();
        lib.note(c, "a_b");
        let d = lib.meme();
        lib.note(d, "axb");
        assert_eq!(lib.find("0%"), vec![a]);
        assert_eq!(lib.find("a_"), vec![c]);
        assert_eq!(lib.find("%"), vec![a]);
        assert_eq!(lib.find("_"), vec![c]);
    }

    #[test]
    fn hits_say_which_field_matched_and_show_the_text_around_it() {
        let mut lib = Lib::new();
        let a = lib.meme();
        lib.note(a, "週五還在加班");
        lib.tag(a, "加班");
        lib.ocr(
            a,
            &[
                "第一行",
                "老闆說今天無論如何一定要加班到十二點才可以回家睡覺然後明天還要早起開會報告",
            ],
        );
        let hit = &lib.hits("加班")[0];
        let fields: Vec<_> = hit.matches.iter().map(|m| (m.field, m.exact)).collect();
        assert_eq!(
            fields,
            vec![
                (Field::Tag, true),
                (Field::Note, false),
                (Field::Ocr, false)
            ]
        );
        let note = &hit.matches[1].snippet;
        assert_eq!(
            (note.text.as_str(), note.start, note.end),
            ("週五還在加班", 4, 6)
        );
        let ocr = &hit.matches[2].snippet;
        assert!(
            ocr.text.starts_with('…') && ocr.text.ends_with('…'),
            "{}",
            ocr.text
        );
        assert!(
            !ocr.text.contains("第一行"),
            "片段只取命中的那一行：{}",
            ocr.text
        );
        let shown: String = ocr
            .text
            .chars()
            .skip(ocr.start)
            .take(ocr.end - ocr.start)
            .collect();
        assert_eq!(shown, "加班");
        assert_eq!(hit.score, 4, "同一個詞只算它最好的那一欄");
    }

    #[test]
    fn a_snippet_of_a_full_width_text_keeps_the_original_characters() {
        let s = snippet_of("ＬＯＬ 笑死", "lol").unwrap();
        assert_eq!((s.text.as_str(), s.start, s.end), ("ＬＯＬ 笑死", 0, 3));
        assert_eq!(snippet_of("abc", "x"), None);
    }

    #[test]
    fn empty_and_hash_only_queries_find_nothing() {
        let mut lib = Lib::new();
        let a = lib.meme();
        lib.note(a, "# 什麼");
        assert!(Query::parse("  ").terms.is_empty());
        assert!(Query::parse("# ##").terms.is_empty());
        assert!(lib.find("").is_empty());
        assert!(lib.find("#").is_empty());
    }

    #[test]
    fn limit_keeps_the_best_ones() {
        let mut lib = Lib::new();
        let ocr_only = lib.meme();
        lib.ocr(ocr_only, &["笑死"]);
        let tagged = lib.meme();
        lib.tag(tagged, "笑死");
        let got = search(&lib.store, &Query::parse("笑死"), 1).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, tagged);
    }

    #[test]
    fn removed_tags_and_replaced_ocr_stop_matching() {
        let mut lib = Lib::new();
        let a = lib.meme();
        lib.tag(a, "心累");
        lib.ocr(a, &["舊的字"]);
        tags::remove(&mut lib.store, a, "心累", Time(300)).unwrap();
        lib.ocr(a, &["新的字"]);
        assert!(lib.find("#心累").is_empty());
        assert!(lib.find("舊的").is_empty());
        assert_eq!(lib.find("新的"), vec![a]);
    }

    #[test]
    fn fts5_trigram_cannot_answer_one_or_two_character_terms_which_is_why_they_use_like() {
        let mut lib = Lib::new();
        let a = lib.meme();
        lib.note(a, "準時下班");
        let fts = |q: &str| -> i64 {
            lib.store
                .conn()
                .query_row(
                    "SELECT count(*) FROM search WHERE search MATCH ?1",
                    [format!("\"{q}\"")],
                    |r| r.get(0),
                )
                .unwrap()
        };
        assert_eq!(fts("下班"), 0, "trigram 的索引單位是 3 個字");
        assert_eq!(fts("時下班"), 1);
        assert_eq!(
            lib.find("下班"),
            vec![a],
            "同一個詞經由搜尋走 LIKE 就找得到"
        );
    }
}
