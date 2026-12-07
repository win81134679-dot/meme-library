//! `meme tag <id> <標籤...>`、`meme untag <id> <標籤...>`、`meme tags`、`meme note <id> <文字...>`。

use std::path::PathBuf;

use clap::Args as ClapArgs;
use meme_core::model::{Op, Time};
use meme_core::tags;

use crate::common::{open_library, parse_id};

#[derive(ClapArgs)]
pub struct TagArgs {
    /// 圖的 id（`meme search` 印的那串）。
    id: String,
    /// 一個或多個標籤；開頭的 # 可有可無。
    #[arg(required = true)]
    names: Vec<String>,
    #[arg(long)]
    library: Option<PathBuf>,
}

pub fn tag(args: TagArgs) -> Result<(), String> {
    let id = parse_id(&args.id)?;
    let mut store = open_library(args.library)?;
    for name in &args.names {
        let used = tags::add(&mut store, id, name, Time::now()).map_err(|e| e.to_string())?;
        outln!("加上標籤：{used}");
    }
    Ok(())
}

pub fn untag(args: TagArgs) -> Result<(), String> {
    let id = parse_id(&args.id)?;
    let mut store = open_library(args.library)?;
    for name in &args.names {
        match tags::remove(&mut store, id, name, Time::now()).map_err(|e| e.to_string())? {
            Some(removed) => outln!("移除標籤：{removed}"),
            None => outln!("這張圖沒有標籤：{name}"),
        }
    }
    Ok(())
}

#[derive(ClapArgs)]
pub struct TagsArgs {
    #[arg(long)]
    library: Option<PathBuf>,
}

pub fn list(args: TagsArgs) -> Result<(), String> {
    let store = open_library(args.library)?;
    for (tag, n) in tags::all(&store).map_err(|e| e.to_string())? {
        outln!("{n:>5}  {tag}");
    }
    Ok(())
}

#[derive(ClapArgs)]
pub struct NoteArgs {
    id: String,
    /// 備註的字（多個詞用空白接起來）；給空字串就是清掉備註。
    #[arg(required = true)]
    text: Vec<String>,
    #[arg(long)]
    library: Option<PathBuf>,
}

pub fn note(args: NoteArgs) -> Result<(), String> {
    let id = parse_id(&args.id)?;
    let mut store = open_library(args.library)?;
    if store.meme(id).map_err(|e| e.to_string())?.is_none() {
        return Err(format!("庫裡沒有這張圖：{id}"));
    }
    let note = args.text.join(" ");
    store
        .record(
            Op::SetNote {
                id,
                note: note.clone(),
            },
            Time::now(),
        )
        .map_err(|e| e.to_string())?;
    if note.is_empty() {
        outln!("已清掉備註");
    } else {
        outln!("備註：{note}");
    }
    Ok(())
}
