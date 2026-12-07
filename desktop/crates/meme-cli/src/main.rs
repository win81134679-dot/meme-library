//! `meme`：梗圖庫的命令列。給測試、腳本與右鍵選單用，GUI 是 `meme-gui`。
//! 每個子指令的 `--library` 都可以不給：不給就用 settings.json 記的庫，再沒有用預設位置（`common::library_dir`）。

/// 取代 `print!`／`println!`：讀的一端關掉時安靜結束，不 panic（見 `common::write_stdout`）。
macro_rules! out {
    ($($arg:tt)*) => { $crate::common::write_stdout(format_args!($($arg)*)) };
}

macro_rules! outln {
    () => { $crate::common::write_stdout(format_args!("\n")) };
    ($($arg:tt)*) => { $crate::common::write_stdout(format_args!("{}\n", format_args!($($arg)*))) };
}

mod add;
mod bench;
mod clipboard;
mod common;
mod devices;
mod ocr;
mod search;
mod tag;

use std::net::IpAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use clap::{Parser, Subcommand};
use meme_core::model::Time;
use meme_core::store::Store;
use meme_core::sync::{self, SyncOptions};
use meme_core::token::{self, DeviceToken, PairSecret, Pin};
use meme_server::{bind, client, server};

use crate::common::{library_dir, open_library};

#[derive(Parser)]
#[command(name = "meme", version = meme_core::VERSION, about = "梗圖庫的命令列")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 建一個新的庫（已經是庫就只是打開確認，不動資料）。
    Init {
        /// 庫的資料夾；不給就用 settings.json 記的，再沒有就用預設位置。
        #[arg(long)]
        library: Option<PathBuf>,
    },
    /// 把圖收進庫：檔案、資料夾（遞迴）或剪貼簿。同一張重跑只會回報「重複」。
    Add(add::Args),
    /// 搜尋：空白分隔的詞全部要中；`#標籤` 只比標籤。
    Search(search::Args),
    /// 幫一張圖加標籤。
    Tag(tag::TagArgs),
    /// 拿掉一張圖的標籤。
    Untag(tag::TagArgs),
    /// 列出庫裡的標籤與張數。
    Tags(tag::TagsArgs),
    /// 設定一張圖的備註。
    Note(tag::NoteArgs),
    /// 圖上文字辨識：`--pending` 補跑、`--status` 看進度與語言。
    Ocr(ocr::Args),
    /// 量測用（不是日常指令）。
    #[command(subcommand)]
    Bench(bench::Bench),
    /// 開同步伺服器，直到按 Ctrl+C。沒給 --bind 就綁本機的區網位址（192.168.25.x 優先），不綁 0.0.0.0。
    Serve {
        /// 庫的資料夾；不給就用 settings.json 記的，再沒有就用預設位置。
        #[arg(long)]
        library: Option<PathBuf>,
        #[arg(long, default_value_t = meme_server::PORT)]
        port: u16,
        /// 可以給好幾次，例如 --bind 127.0.0.1。
        #[arg(long)]
        bind: Vec<IpAddr>,
    },
    /// 產生配對碼（6 碼、5 分鐘內有效、錯 5 次作廢），印在第一行。
    PairPin {
        /// 庫的資料夾；不給就用 settings.json 記的，再沒有就用預設位置。
        #[arg(long)]
        library: Option<PathBuf>,
    },
    /// 產生配對 QR 碼的內容（`memelib:1:…`，預設 10 分鐘、最長 60 分鐘、只能配一台），印在第一行，第二行是到期時間。
    PairQr(devices::PairQrArgs),
    /// 列出配對中的裝置：id、名稱、配對時間、最後同步。
    Devices(devices::DevicesArgs),
    /// 移除一台裝置的配對：它之後的請求一律被拒絕，要再同步得重新配對。
    Unpair(devices::UnpairArgs),
    /// 用電腦上顯示的配對碼跟對方配對，印出權杖。
    Pair {
        /// 庫的資料夾；不給就用 settings.json 記的，再沒有就用預設位置。
        #[arg(long)]
        library: Option<PathBuf>,
        #[arg(long)]
        peer: String,
        #[arg(long)]
        pin: Pin,
        #[arg(long, default_value = "meme-cli")]
        name: String,
    },
    /// 跟對方同步一輪：拉對方的 Change 與原圖、推自己的。
    Sync {
        /// 庫的資料夾；不給就用 settings.json 記的，再沒有就用預設位置。
        #[arg(long)]
        library: Option<PathBuf>,
        #[arg(long)]
        peer: String,
        #[arg(long)]
        token: DeviceToken,
    },
    /// 用程式裡的發佈公鑰驗一份 update.json 與它的 .sig（tools\publish_release.py 發佈前用），印出版本與檔案。
    VerifyUpdate {
        manifest: PathBuf,
        signature: PathBuf,
    },
    /// 印出整個庫使用者看得到的狀態（決定性，給兩個庫比對用）。
    Dump {
        /// 庫的資料夾；不給就用 settings.json 記的，再沒有就用預設位置。
        #[arg(long)]
        library: Option<PathBuf>,
    },
}

type CliResult = Result<(), Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    match Cli::parse().command {
        Command::Add(args) => finish(add::run(args)),
        Command::Ocr(args) => finish(ocr::run(args)),
        Command::Bench(bench) => finish(bench::run(bench)),
        Command::Search(args) => finish(search::run(args).map(|()| true)),
        Command::Tag(args) => finish(tag::tag(args).map(|()| true)),
        Command::Untag(args) => finish(tag::untag(args).map(|()| true)),
        Command::Tags(args) => finish(tag::list(args).map(|()| true)),
        Command::Note(args) => finish(tag::note(args).map(|()| true)),
        Command::Init { library } => finish(init(library).map(|()| true)),
        Command::Serve {
            library,
            port,
            bind,
        } => finish(serve(library, port, bind).map(|()| true)),
        Command::PairPin { library } => finish(pair_pin(library).map(|()| true)),
        Command::PairQr(args) => finish(devices::pair_qr(args).map(|()| true)),
        Command::Devices(args) => finish(devices::list(args).map(|()| true)),
        Command::Unpair(args) => finish(devices::unpair(args).map(|()| true)),
        Command::Pair {
            library,
            peer,
            pin,
            name,
        } => finish(pair(library, &peer, pin, &name).map(|()| true)),
        Command::Sync {
            library,
            peer,
            token,
        } => finish(run_sync(library, &peer, &token).map(|()| true)),
        Command::Dump { library } => finish(dump(library).map(|()| true)),
        Command::VerifyUpdate {
            manifest,
            signature,
        } => finish(verify_update(&manifest, &signature).map(|()| true)),
    }
}

fn verify_update(manifest: &std::path::Path, signature: &std::path::Path) -> CliResult {
    use meme_core::update::{self, TrustedKey};
    let m = update::verify(
        &std::fs::read(manifest)?,
        &std::fs::read(signature)?,
        &TrustedKey::release(),
    )?;
    outln!(
        "簽章正確：update.json {}（發佈 {}）",
        m.version,
        m.published
    );
    for (label, asset) in [("windows", &m.windows), ("android", &m.android)] {
        if let Some(a) = asset {
            outln!("{label}: {} {} 位元組 {}", a.name.as_str(), a.size, a.url);
        }
    }
    Ok(())
}

/// `Ok(false)` 是「跑完了但有東西沒成功」（結束碼 1，訊息已經印過）。
fn finish<E: std::fmt::Display>(result: Result<bool, E>) -> ExitCode {
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn init(library: Option<PathBuf>) -> CliResult {
    let store = Store::init(&library_dir(library)?)?;
    outln!("庫：{}", store.dir().display());
    outln!("裝置：{}", store.device());
    Ok(())
}

fn serve(library: Option<PathBuf>, port: u16, explicit: Vec<IpAddr>) -> CliResult {
    let store = open_library(library)?;
    let addrs = if explicit.is_empty() {
        bind::local_lan_addrs()?
    } else {
        explicit
            .into_iter()
            .map(bind::check_explicit)
            .collect::<Result<_, _>>()?
    };
    if addrs.is_empty() {
        return Err("找不到區網位址可以綁；用 --bind 指定，例如 --bind 192.168.25.4".into());
    }
    let device = store.device().clone();
    let host = server::Host::new(store, Box::new(|line| eprintln!("{line}")));
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async move {
        let mut listeners = Vec::new();
        for ip in addrs {
            let listener = tokio::net::TcpListener::bind((ip, port)).await?;
            outln!("listening on http://{}", listener.local_addr()?);
            listeners.push(listener);
        }
        outln!("裝置：{device}");
        server::serve(listeners, host).await
    })?;
    Ok(())
}

fn pair_pin(library: Option<PathBuf>) -> CliResult {
    let mut store = open_library(library)?;
    let (pin, _expires) = token::new_pin(&mut store, Time::now())?;
    outln!("{pin}");
    eprintln!(
        "配對碼 {} 分鐘內有效，錯 {} 次作廢。",
        token::PIN_TTL_MS / 60_000,
        token::MAX_PIN_FAILURES
    );
    Ok(())
}

fn pair(library: Option<PathBuf>, peer: &str, pin: Pin, name: &str) -> CliResult {
    let store = open_library(library)?;
    let resp = client::pair(peer, &PairSecret::Pin(pin), store.device(), name)?;
    outln!("{}", resp.token);
    match resp.name {
        Some(name) => eprintln!("已跟「{name}」（{}）配對。", resp.device),
        None => eprintln!("已跟 {} 配對。", resp.device),
    }
    Ok(())
}

fn run_sync(library: Option<PathBuf>, peer: &str, token: &DeviceToken) -> CliResult {
    let mut store = open_library(library)?;
    let started = Instant::now();
    let mut remote = client::HttpPeer::new(peer, token);
    let r = sync::run(&mut store, &mut remote, SyncOptions::default())?;
    outln!(
        "拉 {} 筆新的（重複 {}）、推 {} 筆；原圖下載 {}、上傳 {}、對方也沒有 {}；縮圖 {}；{:.3} 秒",
        r.pulled_new,
        r.pulled_duplicate,
        r.pushed,
        r.blobs_down,
        r.blobs_up,
        r.blobs_unavailable,
        r.thumbs_down,
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

fn dump(library: Option<PathBuf>) -> CliResult {
    out!("{}", sync::dump(&open_library(library)?)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::Cli;

    #[test]
    fn no_subcommand_requires_library_on_the_command_line() {
        let token = "0".repeat(64);
        let cases: [&[&str]; 15] = [
            &["init"],
            &["add", "x.png"],
            &["search", "加班"],
            &["tag", "id", "lol"],
            &["tags"],
            &["note", "id", "備註"],
            &["ocr", "--status"],
            &["serve"],
            &["pair-pin"],
            &["pair-qr"],
            &["devices"],
            &["unpair", "phone-1"],
            &["pair", "--peer", "http://127.0.0.1:1", "--pin", "012345"],
            &["sync", "--peer", "http://127.0.0.1:1", "--token", &token],
            &["dump"],
        ];
        for args in cases {
            let argv = std::iter::once("meme").chain(args.iter().copied());
            if let Err(e) = Cli::try_parse_from(argv) {
                panic!("{args:?}：{e}");
            }
        }
    }
}
