//! 給同步實機測試建庫：把 `tools\make_demo_library.py` 產的假梗圖收進庫（AddMeme＋原圖），
//! 再隨機加備註、標籤、收藏、使用、刪除與還原，直到這台自己的 `Change` 有 `--changes` 筆。
//! 正式的收圖是 M1 的 `meme add`；這支只做同步測試要的最小部分。同一個 `--seed` 產生同樣的操作序列。
//!
//!     cargo run --example seed_library -- --library out\m5-a --images out\m5-demo --changes 10000 --seed 1

use std::path::{Path, PathBuf};

use meme_core::model::{MediaKind, MemeFacts, MemeId, Op, PHash, Sha256, Source, TagId, Time};
use meme_core::store::Store;

const TAGS: [&str; 6] = ["加班", "心累", "週五", "LOL", "老闆", "收到"];
const NOTES: [&str; 5] = ["", "準時下班", "開會好累", "這很合理", "先不要"];

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

/// PNG 的 IHDR 在第 16–24 位元組：寬、高各 4 位元組 big-endian。
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((w, h))
}

fn add_image(store: &mut Store, path: &Path, rng: &mut Rng) -> Option<MemeId> {
    let bytes = std::fs::read(path).ok()?;
    let (width, height) = png_size(&bytes)?;
    let sha = Sha256::of(&bytes);
    let id = MemeId::from_parts(
        1_765_000_000_000 + rng.below(1_000_000) as u64,
        rng.next() as u128,
    );
    let facts = MemeFacts {
        id,
        sha256: sha,
        phash: PHash(rng.next()),
        kind: MediaKind::Png,
        width,
        height,
        bytes: bytes.len() as u64,
        added_at: Time::now(),
        source: Source::File {
            path: path.file_name()?.to_string_lossy().into_owned(),
        },
        derived_from: None,
    };
    store.record(Op::AddMeme(facts), Time::now()).ok()?;
    let dest = store.blob_path(&sha, MediaKind::Png);
    std::fs::create_dir_all(dest.parent()?).ok()?;
    std::fs::write(dest, &bytes).ok()?;
    Some(id)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let library = PathBuf::from(arg(&args, "--library").expect("--library <資料夾>"));
    let images = arg(&args, "--images").map(PathBuf::from);
    let target: usize =
        arg(&args, "--changes").map_or(0, |s| s.parse().expect("--changes 要是數字"));
    let mut rng = Rng(arg(&args, "--seed").map_or(1, |s| s.parse().expect("--seed 要是數字")));

    let mut store = Store::init(&library).expect("建得起庫");
    let mut ids = Vec::new();
    if let Some(dir) = images {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .expect("讀得到 --images")
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "png"))
            .collect();
        files.sort();
        for f in files {
            if let Some(id) = add_image(&mut store, &f, &mut rng) {
                ids.push(id);
            }
        }
    }
    let mut made = ids.len();
    while made < target && !ids.is_empty() {
        let id = ids[rng.below(ids.len())];
        let op = match rng.below(8) {
            0 => Op::SetNote {
                id,
                note: NOTES[rng.below(NOTES.len())].into(),
            },
            1 | 2 => Op::TagAdd {
                id,
                tag: TAGS[rng.below(TAGS.len())]
                    .parse::<TagId>()
                    .expect("標籤表是合法的"),
            },
            3 => Op::TagRemove {
                id,
                tag: TAGS[rng.below(TAGS.len())]
                    .parse::<TagId>()
                    .expect("標籤表是合法的"),
            },
            4 => Op::SetFavorite {
                id,
                on: rng.below(2) == 0,
            },
            5 => Op::Used {
                id,
                at: Time::now(),
            },
            6 => Op::Delete { id },
            _ => Op::Restore { id },
        };
        store.record(op, Time::now()).expect("記得下來");
        made += 1;
    }
    println!("庫：{}", store.dir().display());
    println!("裝置：{}", store.device());
    println!("圖 {}、這台的 Change {made}", ids.len());
}
