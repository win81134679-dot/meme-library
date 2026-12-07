//! `meme ocr --pending`：把還沒辨識的圖補完；`meme ocr --status`：印還剩幾張與用哪個語言。

use std::path::PathBuf;

use clap::Args as ClapArgs;
use meme_core::ocr::LanguageStatus;

use crate::common::open_library;

#[derive(ClapArgs)]
pub struct Args {
    /// 補跑所有還沒辨識過的圖。
    #[arg(long, required_unless_present = "status", conflicts_with = "status")]
    pending: bool,
    /// 印 OCR 三態各有幾張與引擎語言，不辨識。
    #[arg(long)]
    status: bool,
    #[arg(long)]
    library: Option<PathBuf>,
}

pub fn run(args: Args) -> Result<bool, String> {
    let store = open_library(args.library.clone())?;
    if args.status {
        let counts = store.ocr_counts().map_err(|e| e.to_string())?;
        outln!(
            "pending {}，有字 {}，沒字 {}",
            counts.not_run,
            counts.text,
            counts.empty
        );
        print_language(engine_language());
        return Ok(true);
    }
    pending(store)
}

fn print_language(status: Result<LanguageStatus, String>) {
    match status {
        Ok(status) => {
            let using = status.using.as_deref().unwrap_or("（沒有）");
            outln!("語言：{using}（這台裝了：{}）", status.installed.join("、"));
            if let Some(hint) = status.chinese_hint() {
                outln!("沒有中文辨識：{hint}");
            }
        }
        Err(e) => outln!("語言：{e}"),
    }
}

#[cfg(windows)]
fn engine_language() -> Result<LanguageStatus, String> {
    use meme_core::ocr::{Ocr, WinOcr};
    WinOcr::new()
        .map(|e| e.language())
        .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
fn engine_language() -> Result<LanguageStatus, String> {
    Err("這個平台沒有內建的文字辨識引擎".into())
}

#[cfg(windows)]
fn pending(mut store: meme_core::store::Store) -> Result<bool, String> {
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    use meme_core::ocr::{Ocr, WinOcr, run_pending};

    let engine = WinOcr::new().map_err(|e| e.to_string())?;
    print_language(Ok(engine.language()));
    let started = Instant::now();
    let report = run_pending(&mut store, &engine, &AtomicBool::new(false), |_, _| {})
        .map_err(|e| e.to_string())?;
    let mut each = report.each.clone();
    each.sort();
    let median = each.get(each.len() / 2).copied().unwrap_or(Duration::ZERO);
    outln!(
        "辨識 {} 張：有字 {}，沒字 {}，失敗 {}；耗時 {:.1} 秒，每張中位數 {:.0} ms",
        each.len(),
        report.text,
        report.empty,
        report.failed.len(),
        started.elapsed().as_secs_f64(),
        median.as_secs_f64() * 1000.0
    );
    for (id, why) in &report.failed {
        eprintln!("失敗：{id}：{why}");
    }
    let left = store.ocr_counts().map_err(|e| e.to_string())?.not_run;
    outln!("pending {left}");
    Ok(report.failed.is_empty())
}

#[cfg(not(windows))]
fn pending(_store: meme_core::store::Store) -> Result<bool, String> {
    Err("這個平台沒有內建的文字辨識引擎".into())
}
