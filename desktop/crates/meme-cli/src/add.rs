//! `meme add <檔或資料夾>...`、`meme add --clipboard`：把圖交給 `ingest::add`，印統計。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clap::Args as ClapArgs;
use meme_core::ingest::{self, Added, IngestError};
use meme_core::model::Source;
use meme_core::store::Store;

use crate::clipboard;
use crate::common::library_dir;

const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

#[derive(ClapArgs)]
pub struct Args {
    /// 圖檔或資料夾（資料夾會遞迴，只收圖檔）。
    #[arg(required_unless_present = "clipboard", conflicts_with = "clipboard")]
    paths: Vec<PathBuf>,
    /// 收剪貼簿裡的圖。
    #[arg(long)]
    clipboard: bool,
    /// 庫的資料夾；不給就用 settings.json 記的，再沒有就用預設位置。庫不存在會建立。
    #[arg(long)]
    library: Option<PathBuf>,
    /// 最後多印總秒數與每張的中位數。
    #[arg(long)]
    timing: bool,
}

#[derive(Default)]
struct Tally {
    new: usize,
    duplicate: usize,
    near: usize,
    skipped: usize,
    failed: usize,
}

impl Tally {
    fn line(&self) -> String {
        let mut line = format!(
            "新增 {} 張，重複 {}，相似 {}",
            self.new, self.duplicate, self.near
        );
        if self.skipped > 0 {
            line += &format!("，略過 {} 個非圖檔", self.skipped);
        }
        if self.failed > 0 {
            line += &format!("，失敗 {}", self.failed);
        }
        line
    }
}

pub fn run(args: Args) -> Result<bool, String> {
    let dir = library_dir(args.library)?;
    let mut store = Store::init(&dir).map_err(|e| e.to_string())?;
    let started = Instant::now();
    let mut tally = Tally::default();
    let mut each = Vec::new();

    if args.clipboard {
        let image = clipboard::read()?;
        let source = match image.url {
            Some(url) => Source::Url { url },
            None => Source::Clipboard,
        };
        let one = Instant::now();
        let outcome = ingest::add(&mut store, &image.bytes, source);
        each.push(one.elapsed());
        report("剪貼簿", outcome, &mut tally);
    } else {
        for file in collect(&args.paths, &mut tally) {
            let one = Instant::now();
            let outcome = std::fs::read(&file)
                .map_err(IngestError::from)
                .and_then(|bytes| ingest::add(&mut store, &bytes, file_source(&file)));
            each.push(one.elapsed());
            report(&file.display().to_string(), outcome, &mut tally);
        }
    }

    outln!("{}", tally.line());
    if args.timing {
        let total = started.elapsed();
        each.sort();
        let median = each.get(each.len() / 2).copied().unwrap_or(Duration::ZERO);
        outln!(
            "耗時 {:.3} 秒（{} 張），每張中位數 {:.1} ms",
            total.as_secs_f64(),
            each.len(),
            median.as_secs_f64() * 1000.0
        );
    }
    Ok(tally.failed == 0)
}

fn file_source(file: &Path) -> Source {
    let absolute = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    Source::File {
        path: absolute.display().to_string(),
    }
}

/// 檔案照給的順序；資料夾遞迴展開、依路徑排序，只收副檔名是圖的。給不存在的路徑算失敗。
fn collect(paths: &[PathBuf], tally: &mut Tally) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            let mut found = Vec::new();
            walk(path, &mut found, tally);
            found.sort();
            files.extend(found);
        } else if path.is_file() {
            files.push(path.clone());
        } else {
            eprintln!("找不到：{}", path.display());
            tally.failed += 1;
        }
    }
    files
}

fn walk(dir: &Path, found: &mut Vec<PathBuf>, tally: &mut Tally) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("讀不了資料夾 {}：{e}", dir.display());
            tally.failed += 1;
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, found, tally);
        } else if is_image_name(&path) {
            found.push(path);
        } else {
            tally.skipped += 1;
        }
    }
}

fn is_image_name(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn report(name: &str, outcome: Result<Added, IngestError>, tally: &mut Tally) {
    match outcome {
        Ok(Added::New(_)) => tally.new += 1,
        Ok(Added::Duplicate(_)) => tally.duplicate += 1,
        Ok(Added::NearDuplicate {
            existing, distance, ..
        }) => {
            tally.near += 1;
            outln!("相似：{name}（跟 {existing} 差 {distance} 位元）");
        }
        Err(IngestError::UnsupportedFormat) => {
            eprintln!("略過（不是支援的圖片）：{name}");
            tally.skipped += 1;
        }
        Err(e) => {
            eprintln!("失敗：{name}：{e}");
            tally.failed += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_names_are_matched_by_extension_ignoring_case() {
        for name in ["a.PNG", "b.jpeg", "c.Jpg", "d.gif", "e.webp"] {
            assert!(is_image_name(Path::new(name)), "{name}");
        }
        for name in ["a.txt", "b", "c.png.part", "d.bmp"] {
            assert!(!is_image_name(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn summary_line_matches_the_documented_format() {
        let t = Tally {
            new: 197,
            near: 3,
            ..Tally::default()
        };
        assert_eq!(t.line(), "新增 197 張，重複 0，相似 3");
        let t = Tally {
            duplicate: 200,
            skipped: 1,
            failed: 2,
            ..Tally::default()
        };
        assert_eq!(
            t.line(),
            "新增 0 張，重複 200，相似 0，略過 1 個非圖檔，失敗 2"
        );
    }
}
