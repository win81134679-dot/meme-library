//! 各個子指令共用的：找庫、認 id、寫 stdout。

use std::io::Write;
use std::path::PathBuf;
use std::str::FromStr;

use meme_core::model::MemeId;
use meme_core::settings::{self, Settings};
use meme_core::store::Store;

/// `--library` 沒給就用 settings.json 記的庫，再沒有用預設位置。
pub fn library_dir(explicit: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(dir) = explicit {
        return Ok(dir);
    }
    if let Some(path) = settings::default_settings_path()
        && let Some(found) = Settings::load(&path).map_err(|e| e.to_string())?
    {
        return Ok(found.library);
    }
    settings::default_library_dir()
        .ok_or_else(|| "找不到使用者的 Documents 資料夾，請用 --library 指定".into())
}

/// 打開已經存在的庫；不存在不替使用者建（建庫是 `init` 與 `add` 的事）。
pub fn open_library(explicit: Option<PathBuf>) -> Result<Store, String> {
    let dir = library_dir(explicit)?;
    Store::open(&dir).map_err(|e| e.to_string())
}

pub fn parse_id(text: &str) -> Result<MemeId, String> {
    MemeId::from_str(text).map_err(|e| format!("不是圖的 id（{text}）：{e}"))
}

/// `out!`／`outln!` 的本體。`print!` 在讀的一端關掉時會 panic（`meme dump | head -1`）；
/// 這裡照 SIGPIPE 的慣例安靜地結束行程，因為剩下的輸出已經沒人要了。
pub fn write_stdout(args: std::fmt::Arguments<'_>) {
    let mut out = std::io::stdout().lock();
    if let Err(e) = out.write_fmt(args).and_then(|()| out.flush()) {
        if e.kind() == std::io::ErrorKind::BrokenPipe {
            std::process::exit(0);
        }
        eprintln!("寫不出輸出：{e}");
        std::process::exit(1);
    }
}
