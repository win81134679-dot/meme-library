//! `meme bench ...`：量測用，不是日常指令。
//!
//! - `seed`：寫一個只有索引、沒有圖檔的合成庫（`Change` 直接進 sqlite），給搜尋與相似偵測量大庫用。
//! - `search`：照 `--queries` 的每一行搜 `--runs` 次，印 p50／p95／最慢，分類別看。
//! - `near`：在大庫上逐張收新圖，比舊的「每張掃全庫」與新的 BK 樹各花多久。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use clap::{Args as ClapArgs, Subcommand};
use meme_core::dedup;
use meme_core::model::{
    MediaKind, MemeFacts, MemeId, OcrLine, OcrRect, OcrText, Op, PHash, Sha256, Source, Time,
};
use meme_core::search::{self, Query, Term};
use meme_core::store::{Recorded, Store};
use meme_core::tags;

use crate::common::library_dir;

/// p95 超過這個就算失敗（快速面板要在打字時即時更新）。
const BUDGET_P95: Duration = Duration::from_millis(50);

#[derive(Subcommand)]
pub enum Bench {
    /// 建一個合成的大庫（沒有圖檔）。
    Seed(SeedArgs),
    /// 搜尋延遲。
    Search(SearchArgs),
    /// 相似偵測：舊的全庫掃描 vs 記憶體索引。
    Near(NearArgs),
}

#[derive(ClapArgs)]
pub struct SeedArgs {
    #[arg(long)]
    library: PathBuf,
    #[arg(long, default_value_t = 10_000)]
    count: u32,
    #[arg(long, default_value_t = 1)]
    seed: u64,
}

#[derive(ClapArgs)]
pub struct SearchArgs {
    /// 一行一個查詢（跟 `meme search` 同語法）；空行與 # 開頭的註解行略過。
    #[arg(long)]
    queries: PathBuf,
    #[arg(long, default_value_t = 5)]
    runs: usize,
    #[arg(long)]
    library: Option<PathBuf>,
    /// 每次最多取幾筆（GUI 一頁的量）。
    #[arg(long, default_value_t = 50)]
    limit: usize,
}

#[derive(ClapArgs)]
pub struct NearArgs {
    #[arg(long)]
    library: PathBuf,
    /// 在庫裡逐張收幾張新圖來量。
    #[arg(long, default_value_t = 200)]
    adds: u32,
    #[arg(long, default_value_t = 7)]
    seed: u64,
}

pub fn run(bench: Bench) -> Result<bool, String> {
    match bench {
        Bench::Seed(a) => seed(a).map(|()| true),
        Bench::Search(a) => search_latency(a),
        Bench::Near(a) => near(a).map(|()| true),
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 11
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a>(&mut self, xs: &'a [&'a str]) -> &'a str {
        xs[self.below(xs.len())]
    }
}

// 跟 tools\make_demo_library.py 同一批詞，所以 demo 庫與合成庫用同一份 bench_queries.txt。
const ZH: [&str; 30] = [
    "加班",
    "下班",
    "準時下班",
    "心累",
    "老闆",
    "週五",
    "薪水",
    "開會",
    "摸魚",
    "報告",
    "已讀不回",
    "收到",
    "沒問題",
    "我不行了",
    "笑死",
    "真的假的",
    "好喔",
    "謝謝",
    "颱風假",
    "期末考",
    "便當",
    "睡過頭",
    "又要改",
    "這很合理",
    "先不要",
    "等等再說",
    "放假",
    "咖啡",
    "電腦當機",
    "請假",
];
const EN: [&str; 10] = [
    "OK", "LOL", "Monday", "deadline", "Friday", "nope", "BUG", "WiFi", "meeting", "why",
];
const NUM: [&str; 7] = ["2026", "100%", "3點", "第87次", "24小時", "0分", "5分鐘"];
const TAGS: [&str; 24] = [
    "加班",
    "心累",
    "週五",
    "老闆",
    "笑死",
    "收到",
    "放假",
    "已讀不回",
    "LOL",
    "OK",
    "日常",
    "職場",
    "學生",
    "貓",
    "狗",
    "美食",
    "反應圖",
    "嘲諷",
    "懷舊",
    "迷因",
    "謝謝",
    "無言",
    "生氣",
    "開心",
];
const NOTE_TAILS: [&str; 8] = [
    "還在", "又要", "終於", "今天", "每次", "不想", "好想", "一直",
];

fn phrase(rng: &mut Rng) -> String {
    match rng.below(4) {
        0 => rng.pick(&ZH).to_string(),
        1 => format!("{} {}", rng.pick(&ZH), rng.pick(&EN)),
        2 => format!("{}{}", rng.pick(&NUM), rng.pick(&ZH)),
        _ => format!("{}{}", rng.pick(&ZH), rng.pick(&ZH)),
    }
}

fn seed(args: SeedArgs) -> Result<(), String> {
    let mut store = Store::init(&args.library).map_err(|e| e.to_string())?;
    let mut rng = Rng(args.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let started = Instant::now();
    for i in 0..args.count {
        let id = MemeId::from_parts(1_765_000_000_000 + u64::from(i), u128::from(rng.next()));
        let mut sha = [0u8; 32];
        for chunk in sha.chunks_mut(8) {
            chunk.copy_from_slice(&rng.next().to_le_bytes());
        }
        let facts = MemeFacts {
            id,
            sha256: Sha256::from_bytes(sha),
            phash: PHash(rng.next() ^ (rng.next() << 40)),
            kind: MediaKind::Png,
            width: 640,
            height: 480,
            bytes: 1000,
            added_at: Time(1_765_000_000_000 + i64::from(i)),
            source: Source::Clipboard,
            derived_from: None,
        };
        let at = Time(1_765_000_000_000 + i64::from(i));
        store
            .record(Op::AddMeme(facts), at)
            .map_err(|e| e.to_string())?;
        if rng.below(10) < 4 {
            let note = format!("{}{}", rng.pick(&NOTE_TAILS), rng.pick(&ZH));
            store
                .record(Op::SetNote { id, note }, at)
                .map_err(|e| e.to_string())?;
        }
        for _ in 0..rng.below(4) {
            tags::add(&mut store, id, rng.pick(&TAGS), at).map_err(|e| e.to_string())?;
        }
        if rng.below(10) < 8 {
            let lines = (0..=rng.below(3))
                .map(|k| OcrLine {
                    text: phrase(&mut rng),
                    rect: OcrRect {
                        x: 10.0,
                        y: 10.0 + 60.0 * k as f32,
                        w: 300.0,
                        h: 50.0,
                    },
                })
                .collect();
            store
                .set_ocr(id, &OcrText::from_lines(lines))
                .map_err(|e| e.to_string())?;
        }
    }
    outln!(
        "合成庫：{} 張，{:.1} 秒，{}",
        args.count,
        started.elapsed().as_secs_f64(),
        args.library.display()
    );
    Ok(())
}

fn percentile(sorted: &[Duration], p: f64) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// 延遲依詞的種類分開看：走 LIKE 的短詞與走 FTS 的長詞成本結構不同，混在一起 p95 只是其中較慢那類的數字。
fn class_of(query: &Query) -> &'static str {
    if query.terms.len() > 1 {
        "多個詞"
    } else {
        match query.terms.first() {
            Some(Term::Tag(_)) => "#標籤",
            Some(t) if t.needle().chars().count() == 1 => "1 字（LIKE）",
            Some(t) if !t.uses_fts() => "2 字（LIKE）",
            Some(_) => "3 字以上（FTS）",
            None => "空",
        }
    }
}

fn search_latency(args: SearchArgs) -> Result<bool, String> {
    let dir = library_dir(args.library)?;
    let store = Store::open(&dir).map_err(|e| e.to_string())?;
    let text = std::fs::read_to_string(&args.queries)
        .map_err(|e| format!("讀不到 {}：{e}", args.queries.display()))?;
    let queries: Vec<Query> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("##"))
        .map(Query::parse)
        .filter(|q| !q.terms.is_empty())
        .collect();
    if queries.is_empty() {
        return Err("查詢檔裡沒有查詢".into());
    }
    // 先各跑一輪暖身：sqlite 的頁面快取與預備好的陳述式不算進延遲。
    for q in &queries {
        search::search(&store, q, args.limit).map_err(|e| e.to_string())?;
    }
    let mut all = Vec::new();
    let mut by_class: BTreeMap<&str, Vec<Duration>> = BTreeMap::new();
    let mut by_class_hits: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    for _ in 0..args.runs {
        for q in &queries {
            let started = Instant::now();
            let hits = search::search(&store, q, args.limit).map_err(|e| e.to_string())?;
            let took = started.elapsed();
            all.push(took);
            let class = class_of(q);
            by_class.entry(class).or_default().push(took);
            let e = by_class_hits.entry(class).or_default();
            e.0 += hits.len() as u64;
            e.1 += 1;
        }
    }
    let memes = store
        .ocr_counts()
        .map(|c| c.not_run + c.empty + c.text)
        .map_err(|e| e.to_string())?;
    outln!(
        "庫 {memes} 張；{} 個查詢 × {} 次 = {} 次量測（每次取前 {} 筆）",
        queries.len(),
        args.runs,
        all.len(),
        args.limit
    );
    all.sort();
    let report = |label: &str, xs: &mut Vec<Duration>, hits: Option<(u64, u64)>| {
        xs.sort();
        let avg_hits = hits.map_or(String::new(), |(h, n)| {
            format!("  平均 {:.0} 筆", h as f64 / n.max(1) as f64)
        });
        outln!(
            "{label:<14} n={:<5} p50 {:>6.2} ms  p95 {:>6.2} ms  最慢 {:>6.2} ms{avg_hits}",
            xs.len(),
            ms(percentile(xs, 50.0)),
            ms(percentile(xs, 95.0)),
            ms(xs.last().copied().unwrap_or_default()),
        );
    };
    for (class, xs) in &mut by_class {
        report(class, xs, by_class_hits.get(class).copied());
    }
    report("全部", &mut all.clone(), None);
    let p95 = percentile(&all, 95.0);
    let ok = p95 <= BUDGET_P95;
    outln!(
        "p95 = {:.2} ms，預算 {} ms：{}",
        ms(p95),
        BUDGET_P95.as_millis(),
        if ok { "通過" } else { "失敗" }
    );
    Ok(ok)
}

fn near(args: NearArgs) -> Result<(), String> {
    let mut store = Store::open(&args.library).map_err(|e| e.to_string())?;
    let size = store.phashes().map_err(|e| e.to_string())?.len();
    let mut rng = Rng(args.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let (mut old, mut new) = (Vec::new(), Vec::new());
    let mut disagree = 0;
    let mut near_hits = 0;
    for i in 0..args.adds {
        // 一半是庫裡已有的雜湊翻幾個位元（會有相似命中），一半是全新的。
        let hash = if i % 2 == 0 {
            let pool = store.phashes().map_err(|e| e.to_string())?;
            let (_, base) = pool[rng.below(pool.len())];
            PHash(base.0 ^ (1u64 << rng.below(64)) ^ (1u64 << rng.below(64)))
        } else {
            PHash(rng.next() ^ (rng.next() << 40))
        };
        let t = Instant::now();
        let by_scan = dedup::nearest(&store.phashes().map_err(|e| e.to_string())?, hash);
        old.push(t.elapsed());
        let t = Instant::now();
        let by_index = store.nearest_phash(hash).map_err(|e| e.to_string())?;
        new.push(t.elapsed());
        if by_scan != by_index {
            disagree += 1;
        }
        near_hits += usize::from(by_index.is_some());
        let mut sha = [0u8; 32];
        for chunk in sha.chunks_mut(8) {
            chunk.copy_from_slice(&rng.next().to_le_bytes());
        }
        let facts = MemeFacts {
            id: MemeId::generate(),
            sha256: Sha256::from_bytes(sha),
            phash: hash,
            kind: MediaKind::Png,
            width: 1,
            height: 1,
            bytes: 1,
            added_at: Time::now(),
            source: Source::Clipboard,
            derived_from: None,
        };
        match store
            .record_new_meme(facts, Time::now())
            .map_err(|e| e.to_string())?
        {
            Recorded::New(_) => {}
            Recorded::Existing(_) => return Err("合成的 sha256 不該重複".into()),
        }
    }
    old.sort();
    new.sort();
    outln!(
        "庫 {size} 張起算，逐張收 {} 張新圖，其中 {near_hits} 張找得到相似",
        args.adds
    );
    for (label, xs) in [("舊：phashes() 掃全庫", &old), ("新：記憶體 BK 樹", &new)] {
        outln!(
            "{label:<22} 中位數 {:>8.3} ms  p95 {:>8.3} ms  最慢 {:>8.3} ms  合計 {:>8.1} ms",
            ms(percentile(xs, 50.0)),
            ms(percentile(xs, 95.0)),
            ms(xs.last().copied().unwrap_or_default()),
            xs.iter().map(|d| ms(*d)).sum::<f64>(),
        );
    }
    outln!("兩種答案不同的次數：{disagree}");
    if disagree > 0 {
        return Err("BK 樹與全庫掃描的答案不一致".into());
    }
    Ok(())
}
