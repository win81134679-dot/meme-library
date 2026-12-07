//! `meme search <詞...> [--json]`：全部的詞都要命中；`#標籤` 只比標籤。

use std::path::PathBuf;
use std::time::Instant;

use clap::Args as ClapArgs;
use meme_core::search::{self, Field, FieldMatch, Hit, Query};
use serde_json::json;

use crate::common::open_library;

#[derive(ClapArgs)]
pub struct Args {
    /// 搜尋的詞（空白分隔，全部要中）；`#加班` 只比標籤。
    #[arg(required = true)]
    terms: Vec<String>,
    /// 輸出 JSON（一個陣列，給程式讀）。
    #[arg(long)]
    json: bool,
    /// 最多列幾張。
    #[arg(long, default_value_t = 50)]
    limit: usize,
    #[arg(long)]
    library: Option<PathBuf>,
}

pub fn run(args: Args) -> Result<(), String> {
    let store = open_library(args.library)?;
    let query = Query::parse(&args.terms.join(" "));
    let started = Instant::now();
    let hits = search::search(&store, &query, args.limit).map_err(|e| e.to_string())?;
    let took = started.elapsed();
    if args.json {
        let all: Vec<_> = hits.iter().map(to_json).collect();
        outln!("{}", serde_json::Value::Array(all));
        return Ok(());
    }
    for hit in &hits {
        outln!("{}", line(hit));
    }
    outln!(
        "找到 {} 張（{:.1} ms）",
        hits.len(),
        took.as_secs_f64() * 1000.0
    );
    Ok(())
}

fn field_name(field: Field) -> &'static str {
    match field {
        Field::Tag => "tag",
        Field::Note => "note",
        Field::Ocr => "ocr",
    }
}

fn field_label(field: Field) -> &'static str {
    match field {
        Field::Tag => "標籤",
        Field::Note => "備註",
        Field::Ocr => "圖上的字",
    }
}

fn to_json(hit: &Hit) -> serde_json::Value {
    json!({
        "id": hit.id.to_string(),
        "score": hit.score,
        "last_used_at": hit.last_used_at.map(|t| t.0),
        "matches": hit.matches.iter().map(|m| json!({
            "term": m.term,
            "field": field_name(m.field),
            "exact": m.exact,
            "snippet": { "text": m.snippet.text, "start": m.snippet.start, "end": m.snippet.end },
        })).collect::<Vec<_>>(),
    })
}

/// 一張圖一行：id、分數、每個命中的欄位與片段（命中的字用【】框起來）。
fn line(hit: &Hit) -> String {
    let parts: Vec<String> = hit.matches.iter().map(shown).collect();
    format!("{}  分數 {}  {}", hit.id, hit.score, parts.join("  "))
}

fn shown(m: &FieldMatch) -> String {
    let chars: Vec<char> = m.snippet.text.chars().collect();
    let before: String = chars[..m.snippet.start].iter().collect();
    let mid: String = chars[m.snippet.start..m.snippet.end].iter().collect();
    let after: String = chars[m.snippet.end..].iter().collect();
    let exact = if m.exact { "（完全相同）" } else { "" };
    format!("{}{exact}：{before}【{mid}】{after}", field_label(m.field))
}

#[cfg(test)]
mod tests {
    use super::*;
    use meme_core::search::Snippet;

    #[test]
    fn a_match_is_shown_with_its_field_and_the_hit_in_brackets() {
        let m = FieldMatch {
            term: "加班".into(),
            field: Field::Note,
            exact: false,
            snippet: Snippet {
                text: "週五還在加班".into(),
                start: 4,
                end: 6,
            },
        };
        assert_eq!(shown(&m), "備註：週五還在【加班】");
        let tag = FieldMatch {
            exact: true,
            field: Field::Tag,
            ..m
        };
        assert_eq!(shown(&tag), "標籤（完全相同）：週五還在【加班】");
    }
}
