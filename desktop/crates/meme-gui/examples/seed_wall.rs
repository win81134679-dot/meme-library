//! 量圖牆效能用的大庫：拿一個已經收好假圖的庫（`tools\make_demo_library.py` → `meme add`）當來源，
//! 輪流複製它的縮圖、照原圖的長寬比記成 N 張新圖。只有縮圖、沒有原圖（M3 的量測只看縮圖）。
//!
//!     cargo run -p meme-gui --example seed_wall -- --from out\m3\demo --to out\m3\bench10k --count 10000

use std::path::PathBuf;

use meme_core::model::{MemeId, Op, Sha256, Time};
use meme_core::store::Store;

fn main() -> Result<(), String> {
    let mut from = None;
    let mut to = None;
    let mut count = 10_000u32;
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let value = it.next().ok_or(format!("{flag} 後面要接值"))?;
        match flag.as_str() {
            "--from" => from = Some(PathBuf::from(value)),
            "--to" => to = Some(PathBuf::from(value)),
            "--count" => count = value.parse().map_err(|_| "--count 要是數字")?,
            other => return Err(format!("不認得 {other}")),
        }
    }
    let (from, to) = (from.ok_or("要 --from")?, to.ok_or("要 --to")?);
    let src = Store::open(&from).map_err(|e| e.to_string())?;
    let mut facts = Vec::new();
    for (id, _) in src.phashes().map_err(|e| e.to_string())? {
        if let Some(m) = src.meme(id).map_err(|e| e.to_string())? {
            facts.push(m.facts);
        }
    }
    if facts.is_empty() {
        return Err("來源庫是空的".into());
    }
    let mut store = Store::init(&to).map_err(|e| e.to_string())?;
    let started = std::time::Instant::now();
    for i in 0..count {
        let base = &facts[i as usize % facts.len()];
        let mut sha = *base.sha256.as_bytes();
        for (k, b) in i.to_le_bytes().iter().enumerate() {
            sha[k] ^= b;
        }
        sha[31] ^= 0x5A;
        let sha = Sha256::from_bytes(sha);
        let thumb = store.thumb_path(&sha);
        if !thumb.exists() {
            std::fs::copy(src.thumb_path(&base.sha256), &thumb).map_err(|e| e.to_string())?;
        }
        let mut f = base.clone();
        f.id = MemeId::from_parts(
            1_765_000_000_000 + u64::from(i),
            u128::from(i) << 17 | 0xBEEF,
        );
        f.sha256 = sha;
        f.added_at = Time(1_765_000_000_000 + i64::from(i) * 1000);
        f.derived_from = None;
        store
            .record(Op::AddMeme(f), Time::now())
            .map_err(|e| e.to_string())?;
    }
    println!(
        "seeded {count} memes from {} sources into {} in {:.1}s",
        facts.len(),
        to.display(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}
