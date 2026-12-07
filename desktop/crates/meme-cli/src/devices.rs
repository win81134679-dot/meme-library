//! 已配對裝置的管理（`meme devices`、`meme unpair`）與發 QR 配對碼（`meme pair-qr`）。
//! GUI 設定頁呼叫的是同一組 `meme_core` 函式：`token::paired_devices`、`token::unpair`、`pairing::issue_payload`。

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use meme_core::model::{DeviceId, Time};
use meme_core::pairing;
use meme_core::token;
use meme_server::bind;
use qrcodegen::{QrCode, QrCodeEcc};

use crate::CliResult;
use crate::common::open_library;

#[derive(clap::Args)]
pub struct DevicesArgs {
    /// 庫的資料夾；不給就用 settings.json 記的，再沒有就用預設位置。
    #[arg(long)]
    library: Option<PathBuf>,
}

#[derive(clap::Args)]
pub struct UnpairArgs {
    /// 要移除的裝置 id（`meme devices` 第一欄）。
    device: DeviceId,
    /// 庫的資料夾；不給就用 settings.json 記的，再沒有就用預設位置。
    #[arg(long)]
    library: Option<PathBuf>,
}

#[derive(clap::Args)]
pub struct PairQrArgs {
    /// 庫的資料夾；不給就用 settings.json 記的，再沒有就用預設位置。
    #[arg(long)]
    library: Option<PathBuf>,
    /// 手機要連的位址（IP:埠），可以給好幾次；不給就用 `meme serve` 預設會綁的區網位址加 --port。
    #[arg(long)]
    addr: Vec<SocketAddr>,
    #[arg(long, default_value_t = meme_server::PORT)]
    port: u16,
    /// 有效分鐘數，最長 60。
    #[arg(long, default_value_t = pairing::QR_TTL.as_secs() / 60)]
    minutes: u64,
    /// 在終端機畫出 QR 碼（亮的格子用方塊字，照深色底的終端機畫）。
    #[arg(long)]
    ascii: bool,
}

pub fn list(args: DevicesArgs) -> CliResult {
    let store = open_library(args.library)?;
    let devices = token::paired_devices(&store)?;
    if devices.is_empty() {
        outln!("還沒有配對的裝置");
        return Ok(());
    }
    let now = Time::now();
    for d in devices {
        let synced = d
            .last_sync_at
            .map_or_else(|| "還沒同步過".to_string(), |t| ago(now, t));
        outln!(
            "{}\t{}\t配對於 {}\t最後同步 {}",
            d.id,
            d.name,
            ago(now, d.paired_at),
            synced
        );
    }
    Ok(())
}

pub fn unpair(args: UnpairArgs) -> CliResult {
    let mut store = open_library(args.library)?;
    match token::unpair(&mut store, &args.device)? {
        Some(d) => {
            outln!("已移除 {}（{}）的配對", d.name, d.id);
            eprintln!("它之後的請求都會被拒絕；要再同步得重新配對。");
            Ok(())
        }
        None => Err(format!("沒有配對中的裝置叫 {}；用 meme devices 看名單", args.device).into()),
    }
}

pub fn pair_qr(args: PairQrArgs) -> CliResult {
    let mut store = open_library(args.library)?;
    let addrs = if args.addr.is_empty() {
        bind::local_lan_addrs()?
            .into_iter()
            .map(|ip| SocketAddr::new(ip, args.port))
            .collect()
    } else {
        args.addr
    };
    if addrs.is_empty() {
        return Err(
            "找不到區網位址；用 --addr 指定手機要連的位址，例如 --addr 192.168.25.4:45790".into(),
        );
    }
    let name = store.display_name()?;
    let ttl = Duration::from_secs(args.minutes.saturating_mul(60));
    let payload = pairing::issue_payload(&mut store, &name, addrs, None, ttl)?;
    let code = payload.encode();
    outln!("{code}");
    outln!(
        "到期 {}（Unix 毫秒，{} 分鐘後）",
        payload.expires_at.0,
        args.minutes
    );
    if args.ascii {
        out!("{}", ascii_qr(&code)?);
    }
    let shown: Vec<String> = payload.addrs.iter().map(|a| a.to_string()).collect();
    eprintln!(
        "電腦「{name}」，位址 {}。這張 QR 碼只能配一台，用過或過期就作廢。",
        shown.join("、")
    );
    Ok(())
}

fn ago(now: Time, then: Time) -> String {
    let secs = (now.0 - then.0).max(0) / 1000;
    match secs {
        0..60 => "剛剛".into(),
        60..3600 => format!("{} 分鐘前", secs / 60),
        3600..86_400 => format!("{} 小時前", secs / 3600),
        _ => format!("{} 天前", secs / 86_400),
    }
}

/// 四周留的靜區格數（同 GUI 的 QR 圖），手機相機才找得到邊。
const QUIET: i32 = 4;

/// QR 碼每格是不是暗的，含靜區；`[y][x]`。
fn modules(code: &QrCode) -> Vec<Vec<bool>> {
    let n = code.size();
    (-QUIET..n + QUIET)
        .map(|y| (-QUIET..n + QUIET).map(|x| code.get_module(x, y)).collect())
        .collect()
}

/// 一個字元疊兩列格子（上半、下半），亮的畫成方塊：深色底的終端機上看起來就是白底黑碼。
fn ascii_qr(text: &str) -> Result<String, String> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium)
        .map_err(|_| "配對內容太長，放不進 QR 碼".to_string())?;
    let grid = modules(&code);
    let mut out = String::new();
    for pair in grid.chunks(2) {
        for x in 0..pair[0].len() {
            let top = !pair[0][x];
            let bottom = pair.get(1).is_some_and(|row| !row[x]);
            out.push(match (top, bottom) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_terminal_drawing_gives_back_every_module_of_the_code() {
        let text = "memelib:1:eyJ2IjoxLCJwY19uYW1lIjoi5oiR55qE6Zu76IWmIn0";
        let drawn = ascii_qr(text).unwrap();
        let code = QrCode::encode_text(text, QrCodeEcc::Medium).unwrap();
        let side = (code.size() + 2 * QUIET) as usize;
        let rows: Vec<Vec<char>> = drawn.lines().map(|l| l.chars().collect()).collect();
        assert_eq!(rows.len(), side.div_ceil(2));
        assert!(rows.iter().all(|r| r.len() == side));
        let mut light = vec![vec![false; side]; side];
        for (i, row) in rows.iter().enumerate() {
            for (x, c) in row.iter().enumerate() {
                let (top, bottom) = match c {
                    '█' => (true, true),
                    '▀' => (true, false),
                    '▄' => (false, true),
                    ' ' => (false, false),
                    other => panic!("不該出現的字元 {other:?}"),
                };
                light[2 * i][x] = top;
                if 2 * i + 1 < side {
                    light[2 * i + 1][x] = bottom;
                }
            }
        }
        for (y, row) in light.iter().enumerate() {
            for (x, lit) in row.iter().enumerate() {
                let dark = code.get_module(x as i32 - QUIET, y as i32 - QUIET);
                assert_eq!(*lit, !dark, "({x}, {y})");
            }
        }
        assert!(rows[0].iter().all(|c| *c == '█'), "最上面是整列亮的靜區");
    }

    #[test]
    fn ages_read_as_plain_words() {
        let now = Time(10_000_000_000);
        assert_eq!(ago(now, Time(now.0 - 5_000)), "剛剛");
        assert_eq!(ago(now, Time(now.0 - 3 * 60_000)), "3 分鐘前");
        assert_eq!(ago(now, Time(now.0 - 5 * 3_600_000)), "5 小時前");
        assert_eq!(ago(now, Time(now.0 - 2 * 86_400_000)), "2 天前");
        assert_eq!(
            ago(now, Time(now.0 + 1_000)),
            "剛剛",
            "時鐘被調過也不出負數"
        );
    }
}
