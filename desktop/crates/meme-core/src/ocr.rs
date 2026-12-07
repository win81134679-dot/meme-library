//! 認圖裡的字。`Ocr` 是引擎的介面（Windows 內建的 `WinOcr` 在下面，測試用假的）；`run_pending` 把還沒跑過的圖補完；
//! `OcrWorker` 是背景執行緒，匯入不必等它。
//!
//! 結果存成 `OcrText` 的三態：沒跑（`NotRun`）、跑了沒字（`Empty`）、有字（`Text`，每行附原圖像素座標的方框）。
//! 引擎失敗時什麼都不寫，圖仍是 `NotRun`，下次 `meme ocr --pending` 會再試。OCR 結果只存本機、不同步。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::model::{MemeId, OcrLine, OcrRect, OcrText};
use crate::store::{Store, StoreError};

#[derive(Debug, thiserror::Error)]
pub enum OcrError {
    #[error("圖片解不開：{0}")]
    Decode(String),
    #[error("文字辨識引擎：{0}")]
    Engine(String),
    #[error("這台沒有可用的文字辨識引擎：{0}")]
    Unavailable(String),
}

/// 引擎用哪個語言、是不是中文。GUI 靠 `chinese_hint` 在設定頁顯示要使用者去裝語言包。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageStatus {
    /// 引擎實際用的語言標籤（例如 `zh-Hant-TW`）；沒有引擎是 `None`。
    pub using: Option<String>,
    /// 這台裝了哪些辨識語言。
    pub installed: Vec<String>,
}

impl LanguageStatus {
    pub fn is_chinese(&self) -> bool {
        self.using
            .as_deref()
            .is_some_and(|tag| tag.to_ascii_lowercase().starts_with("zh"))
    }

    /// 沒有中文辨識時該顯示給使用者的話；有中文就是 `None`。
    pub fn chinese_hint(&self) -> Option<&'static str> {
        (!self.is_chinese()).then_some(
            "到 Windows 設定 › 時間與語言 › 語言與地區 安裝繁體中文，並勾選「光學字元辨識」",
        )
    }
}

pub trait Ocr: Send + Sync {
    /// `bytes` 是原圖檔（PNG、JPEG、WebP、GIF）；方框用解碼後的原圖像素座標。
    fn recognize(&self, bytes: &[u8]) -> Result<OcrText, OcrError>;
    fn language(&self) -> LanguageStatus;
}

/// 引擎常在中文與英數的交界、或中文字之間塞空白（「第 87 次」「準 時」）；那些空白不是使用者看到的字，
/// 留著會讓搜「第87次」找不到。拿掉所有貼著 CJK 字元的空白，只有兩邊都不是 CJK 的空白（英文單字之間）留下一個。
pub fn tidy_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if let (Some(last), Some(first)) = (out.chars().next_back(), word.chars().next())
            && !is_cjk(last)
            && !is_cjk(first)
        {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

fn is_cjk(c: char) -> bool {
    matches!(u32::from(c),
        0x2E80..=0x2FDF | 0x3000..=0x303F | 0x3040..=0x30FF | 0x31F0..=0x31FF | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF)
}

#[derive(Debug, Default)]
pub struct RunReport {
    /// 這次寫成 `Text` 的張數。
    pub text: usize,
    /// 這次寫成 `Empty` 的張數。
    pub empty: usize,
    /// 失敗而仍是 `NotRun` 的圖與原因。
    pub failed: Vec<(MemeId, String)>,
    /// 每張的辨識耗時（含讀檔與解碼），依處理順序。
    pub each: Vec<Duration>,
}

impl RunReport {
    pub fn done(&self) -> usize {
        self.text + self.empty
    }
}

/// 把還沒跑過 OCR 的圖補完。`stop` 變成 `true` 就在下一張之前停。圖檔讀不到或引擎失敗不會中斷，記在 `failed`。
pub fn run_pending(
    store: &mut Store,
    ocr: &dyn Ocr,
    stop: &AtomicBool,
    mut on_each: impl FnMut(usize, usize),
) -> Result<RunReport, StoreError> {
    let pending = store.pending_ocr()?;
    let total = pending.len();
    let mut report = RunReport::default();
    for (n, (id, sha256, kind)) in pending.into_iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let started = Instant::now();
        let outcome = std::fs::read(store.blob_path(&sha256, kind))
            .map_err(|e| OcrError::Decode(format!("讀不到原圖：{e}")))
            .and_then(|bytes| ocr.recognize(&bytes));
        report.each.push(started.elapsed());
        match outcome {
            Ok(text) => {
                let text = match text {
                    OcrText::NotRun => OcrText::Empty,
                    other => other,
                };
                match text {
                    OcrText::Text(_) => report.text += 1,
                    _ => report.empty += 1,
                }
                store.set_ocr(id, &text)?;
            }
            Err(e) => report.failed.push((id, e.to_string())),
        }
        on_each(n + 1, total);
    }
    Ok(report)
}

enum Msg {
    Wake,
    Stop,
}

/// 背景補跑 OCR 的執行緒：自己開一個 `Store`（sqlite 是 WAL，跟前景的寫入互相等待），
/// 收到 `wake` 就把還沒跑過的圖補完，沒事就睡。前景匯入一張圖不等它。
pub struct OcrWorker {
    tx: Sender<Msg>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    last_error: Arc<Mutex<Option<String>>>,
}

impl OcrWorker {
    /// 開機就會先補一輪（上次留下的 `NotRun`）。
    pub fn start(dir: PathBuf, ocr: Arc<dyn Ocr>) -> OcrWorker {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let last_error = Arc::new(Mutex::new(None));
        let handle = std::thread::Builder::new()
            .name("meme-ocr".into())
            .spawn({
                let stop = Arc::clone(&stop);
                let last_error = Arc::clone(&last_error);
                move || worker_loop(&dir, ocr.as_ref(), &rx, &stop, &last_error)
            })
            .ok();
        let worker = OcrWorker {
            tx,
            stop,
            handle,
            last_error,
        };
        worker.wake();
        worker
    }

    /// 有新圖進來了：叫它起來補跑。重複叫沒關係。
    pub fn wake(&self) {
        let _ = self.tx.send(Msg::Wake);
    }

    /// 最近一輪補跑碰到的庫層級錯誤（打不開庫、寫不進去）；圖層級的失敗不在這裡。
    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().ok().and_then(|e| e.clone())
    }

    /// 停在正在辨識的那一張之後，等執行緒結束。
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Msg::Stop);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for OcrWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn worker_loop(
    dir: &std::path::Path,
    ocr: &dyn Ocr,
    rx: &Receiver<Msg>,
    stop: &AtomicBool,
    last_error: &Mutex<Option<String>>,
) {
    let set_error = |e: Option<String>| {
        if let Ok(mut slot) = last_error.lock() {
            *slot = e;
        }
    };
    while let Ok(msg) = rx.recv() {
        if matches!(msg, Msg::Stop) || stop.load(Ordering::Relaxed) {
            return;
        }
        // 一次收完排著的 Wake：補跑會把它們都做完。
        while let Ok(extra) = rx.try_recv() {
            if matches!(extra, Msg::Stop) {
                return;
            }
        }
        let result =
            Store::open(dir).and_then(|mut store| run_pending(&mut store, ocr, stop, |_, _| {}));
        set_error(result.err().map(|e| e.to_string()));
    }
}

/// 把另一輪辨識的行併進來。位置重疊過半、而且其中一行的字完全包含在另一行裡的，當成同一行、留長的；
/// 位置重疊但字不一樣的兩行**都留**：引擎對同一個字有時一輪讀對、一輪讀錯，哪一輪對沒有信心分數可以判斷，
/// 全留下來搜尋才找得到（代價是方框重疊的兩行，編輯器要改字時由使用者挑）。
pub fn merge_lines(mut base: Vec<OcrLine>, extra: Vec<OcrLine>) -> Vec<OcrLine> {
    for line in extra {
        let mut covered = false;
        for existing in base.iter_mut().filter(|b| overlaps(&b.rect, &line.rect)) {
            if existing.text.contains(&line.text) {
                covered = true;
            } else if line.text.contains(&existing.text) {
                *existing = line.clone();
                covered = true;
            }
        }
        if !covered {
            base.push(line);
        }
    }
    base.dedup_by(|a, b| a.text == b.text && overlaps(&a.rect, &b.rect));
    base.sort_by(|a, b| {
        a.rect
            .y
            .total_cmp(&b.rect.y)
            .then(a.rect.x.total_cmp(&b.rect.x))
    });
    base
}

/// 交集面積佔較小那個方框的一半以上。
fn overlaps(a: &OcrRect, b: &OcrRect) -> bool {
    let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    if w <= 0.0 || h <= 0.0 {
        return false;
    }
    w * h * 2.0 >= (a.w * a.h).min(b.w * b.h)
}

#[cfg(windows)]
pub use win::WinOcr;

#[cfg(windows)]
mod win {
    use image::{DynamicImage, GenericImageView, Rgba, RgbaImage, imageops::FilterType};
    use windows::Foundation::Rect;
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::{OcrEngine, OcrResult};
    use windows::Storage::Streams::DataWriter;
    use windows::core::HSTRING;

    use super::*;

    /// Windows 內建的辨識（`Windows.Media.Ocr`）：免費、離線、不裝模型。語言先找 `zh-Hant-TW`，
    /// 沒有就用其他已安裝的中文，再沒有才用使用者設定檔的語言（這時 `language().is_chinese()` 是 `false`）。
    pub struct WinOcr {
        engine: OcrEngine,
        status: LanguageStatus,
    }

    // OcrEngine 是 agile 的 WinRT 物件，可以跨執行緒用；windows crate 沒替它標 Send／Sync，所以在這裡負責擔保。
    unsafe impl Send for WinOcr {}
    unsafe impl Sync for WinOcr {}

    fn engine_err(e: windows::core::Error) -> OcrError {
        OcrError::Engine(e.message())
    }

    impl WinOcr {
        pub fn new() -> Result<WinOcr, OcrError> {
            let langs = OcrEngine::AvailableRecognizerLanguages().map_err(engine_err)?;
            let mut installed = Vec::new();
            for lang in &langs {
                installed.push(lang.LanguageTag().map_err(engine_err)?.to_string_lossy());
            }
            let pick = installed
                .iter()
                .find(|t| t.eq_ignore_ascii_case("zh-Hant-TW"))
                .or_else(|| {
                    installed
                        .iter()
                        .find(|t| t.to_ascii_lowercase().starts_with("zh-hant"))
                })
                .or_else(|| {
                    installed
                        .iter()
                        .find(|t| t.to_ascii_lowercase().starts_with("zh"))
                });
            let engine = match pick {
                Some(tag) => {
                    let lang = Language::CreateLanguage(&HSTRING::from(tag.as_str()))
                        .map_err(engine_err)?;
                    OcrEngine::TryCreateFromLanguage(&lang).map_err(engine_err)?
                }
                None => OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| {
                    OcrError::Unavailable("使用者設定檔的語言都沒有辨識語言包".into())
                })?,
            };
            let using = engine
                .RecognizerLanguage()
                .and_then(|l| l.LanguageTag())
                .map(|t| t.to_string_lossy())
                .ok();
            Ok(WinOcr {
                engine,
                status: LanguageStatus { using, installed },
            })
        }

        fn to_bitmap(img: &RgbaImage) -> Result<SoftwareBitmap, OcrError> {
            // 引擎吃 BGRA；透明的地方墊白色，不然白字透明底的圖會整張消失。
            let mut raw = Vec::with_capacity(img.as_raw().len());
            for Rgba([r, g, b, a]) in img.pixels() {
                let a32 = u32::from(*a);
                let over = |c: u8| ((u32::from(c) * a32 + 255 * (255 - a32)) / 255) as u8;
                raw.extend_from_slice(&[over(*b), over(*g), over(*r), 255]);
            }
            let writer = DataWriter::new().map_err(engine_err)?;
            writer.WriteBytes(&raw).map_err(engine_err)?;
            let buffer = writer.DetachBuffer().map_err(engine_err)?;
            let width =
                i32::try_from(img.width()).map_err(|_| OcrError::Decode("圖太寬".into()))?;
            let height =
                i32::try_from(img.height()).map_err(|_| OcrError::Decode("圖太高".into()))?;
            SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, width, height)
                .map_err(engine_err)
        }
    }

    impl Ocr for WinOcr {
        fn recognize(&self, bytes: &[u8]) -> Result<OcrText, OcrError> {
            let img =
                image::load_from_memory(bytes).map_err(|e| OcrError::Decode(e.to_string()))?;
            let (orig_w, orig_h) = img.dimensions();
            let max = OcrEngine::MaxImageDimension().map_err(engine_err)?;
            let (img, shrink) = if orig_w.max(orig_h) > max {
                let k = f64::from(max) / f64::from(orig_w.max(orig_h));
                let shrunk: DynamicImage = img.resize(
                    ((f64::from(orig_w) * k) as u32).max(1),
                    ((f64::from(orig_h) * k) as u32).max(1),
                    FilterType::Triangle,
                );
                (shrunk, 1.0 / k)
            } else {
                (img, 1.0)
            };
            let base = img.to_rgba8();
            let mut lines = Vec::new();
            for pass in passes() {
                let Some((prepared, enlarge)) = pass.prepare(&base) else {
                    continue;
                };
                let found = self.run(&prepared, shrink / enlarge)?;
                lines = merge_lines(lines, found);
            }
            Ok(OcrText::from_lines(lines))
        }

        fn language(&self) -> LanguageStatus {
            self.status.clone()
        }
    }

    impl WinOcr {
        /// 辨識一張已經備好的圖；方框乘上 `scale` 換回原圖的像素座標。
        fn run(&self, img: &RgbaImage, scale: f64) -> Result<Vec<OcrLine>, OcrError> {
            let bitmap = Self::to_bitmap(img)?;
            let result: OcrResult = self
                .engine
                .RecognizeAsync(&bitmap)
                .and_then(|op| op.join())
                .map_err(engine_err)?;
            let s = scale as f32;
            let mut lines = Vec::new();
            for line in &result.Lines().map_err(engine_err)? {
                let text = tidy_line(&line.Text().map_err(engine_err)?.to_string_lossy());
                let rect = union_of(
                    line.Words()
                        .map_err(engine_err)?
                        .into_iter()
                        .filter_map(|w| w.BoundingRect().ok()),
                );
                if let (false, Some(r)) = (text.is_empty(), rect) {
                    lines.push(OcrLine {
                        text,
                        rect: OcrRect {
                            x: r.X * s,
                            y: r.Y * s,
                            w: r.Width * s,
                            h: r.Height * s,
                        },
                    });
                }
            }
            Ok(lines)
        }
    }

    /// 同一張圖餵給引擎幾種樣子，結果合併。
    #[derive(Debug, Clone, Copy)]
    enum Pass {
        Original,
        /// 只留亮度 ≥ 門檻的像素（畫成黑字白底），其餘全白；梗圖最常見的白字黑框字幕在原圖上被框線與底圖干擾，
        /// 這樣引擎看到的是乾淨的黑字。深色字的圖由 `Original` 那一輪負責。
        BrightText(u8),
        /// 先放大兩倍再交給引擎。
        Enlarged(&'static Pass),
    }

    static BRIGHT: Pass = Pass::BrightText(230);

    /// 長邊超過這個就不做放大那一輪。
    const ENLARGE_LIMIT: u32 = 2000;

    impl Pass {
        /// 準備好的圖與它相對原圖放大了幾倍。
        fn prepare(self, img: &RgbaImage) -> Option<(RgbaImage, f64)> {
            Some(match self {
                Pass::Original => (img.clone(), 1.0),
                Pass::BrightText(threshold) => (
                    RgbaImage::from_fn(img.width(), img.height(), |x, y| {
                        let Rgba([r, g, b, a]) = *img.get_pixel(x, y);
                        let a = u32::from(a);
                        let over = |c: u8| (u32::from(c) * a + 255 * (255 - a)) / 255;
                        let lum = (over(r) * 30 + over(g) * 59 + over(b) * 11) / 100;
                        if lum >= u32::from(threshold) {
                            Rgba([0, 0, 0, 255])
                        } else {
                            Rgba([255, 255, 255, 255])
                        }
                    }),
                    1.0,
                ),
                Pass::Enlarged(inner) => {
                    // 兩倍之後的點陣圖是 4 位元組 × 長 × 寬；大圖的字本來就夠大，不放大。
                    if img.width().max(img.height()) > ENLARGE_LIMIT {
                        return None;
                    }
                    let (small, _) = inner.prepare(img)?;
                    (
                        image::imageops::resize(
                            &small,
                            small.width() * 2,
                            small.height() * 2,
                            FilterType::Lanczos3,
                        ),
                        2.0,
                    )
                }
            })
        }
    }

    /// 三輪的結果合併（原圖、白字隔離、白字隔離後放大）。實測在 demo 圖上整張命中率依序是
    /// 50.5%、85.0%、96.0%（見 PLAN 附錄 A 第 1 題）；放大那輪最貴（每張約 90 ms），所以放在最後。
    fn passes() -> [Pass; 3] {
        [
            Pass::Original,
            Pass::BrightText(230),
            Pass::Enlarged(&BRIGHT),
        ]
    }

    fn union_of(rects: impl Iterator<Item = Rect>) -> Option<Rect> {
        rects.reduce(|a, b| {
            let (x0, y0) = (a.X.min(b.X), a.Y.min(b.Y));
            let (x1, y1) = (
                (a.X + a.Width).max(b.X + b.Width),
                (a.Y + a.Height).max(b.Y + b.Height),
            );
            Rect {
                X: x0,
                Y: y0,
                Width: x1 - x0,
                Height: y1 - y0,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingest::{self, Added};
    use crate::model::Source;
    use image::codecs::png::PngEncoder;
    use image::{ExtendedColorType, ImageEncoder, Rgba, RgbaImage};
    use std::collections::HashMap;

    fn picture(seed: u8) -> Vec<u8> {
        let img = RgbaImage::from_fn(64, 48, |x, y| {
            Rgba([
                (x as u8).wrapping_mul(seed),
                (y as u8).wrapping_add(seed),
                seed.wrapping_mul(37),
                255,
            ])
        });
        let mut out = Vec::new();
        PngEncoder::new(&mut out)
            .write_image(img.as_raw(), 64, 48, ExtendedColorType::Rgba8)
            .unwrap();
        out
    }

    fn line(text: &str) -> OcrLine {
        OcrLine {
            text: text.into(),
            rect: OcrRect {
                x: 1.0,
                y: 2.0,
                w: 30.0,
                h: 8.0,
            },
        }
    }

    /// 依圖檔位元組回事先排好的結果；沒排的當失敗。
    struct Fake {
        by_bytes: HashMap<Vec<u8>, Result<OcrText, String>>,
        calls: Mutex<usize>,
    }

    impl Ocr for Fake {
        fn recognize(&self, bytes: &[u8]) -> Result<OcrText, OcrError> {
            *self.calls.lock().unwrap() += 1;
            match self.by_bytes.get(bytes) {
                Some(Ok(t)) => Ok(t.clone()),
                Some(Err(e)) => Err(OcrError::Engine(e.clone())),
                None => Err(OcrError::Engine("沒排結果".into())),
            }
        }
        fn language(&self) -> LanguageStatus {
            LanguageStatus {
                using: Some("en-US".into()),
                installed: vec!["en-US".into()],
            }
        }
    }

    fn library_with(n: u8) -> (tempfile::TempDir, Store, Vec<(MemeId, Vec<u8>)>) {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::init(tmp.path()).unwrap();
        let mut out = Vec::new();
        for seed in 1..=n {
            let bytes = picture(seed.wrapping_mul(53));
            let (Added::New(id) | Added::NearDuplicate { id, .. }) =
                ingest::add(&mut store, &bytes, Source::Clipboard).unwrap()
            else {
                panic!("第 {seed} 張不該重複")
            };
            out.push((id, bytes));
        }
        (tmp, store, out)
    }

    fn never_stop() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn the_three_states_are_told_apart_and_a_failure_stays_not_run() {
        let (_tmp, mut store, pics) = library_with(3);
        let fake = Fake {
            by_bytes: HashMap::from([
                (
                    pics[0].1.clone(),
                    Ok(OcrText::from_lines(vec![line("準時下班")])),
                ),
                (pics[1].1.clone(), Ok(OcrText::from_lines(vec![]))),
                (pics[2].1.clone(), Err("引擎當了".into())),
            ]),
            calls: Mutex::new(0),
        };
        assert_eq!(store.ocr_counts().unwrap().not_run, 3);
        let report = run_pending(&mut store, &fake, &never_stop(), |_, _| {}).unwrap();
        assert_eq!((report.text, report.empty, report.failed.len()), (1, 1, 1));
        assert_eq!(report.failed[0].0, pics[2].0);
        let state = |i: usize| store.meme(pics[i].0).unwrap().unwrap().ocr;
        assert_eq!(state(0).plain(), "準時下班");
        assert_eq!(state(1), OcrText::Empty);
        assert_eq!(
            state(2),
            OcrText::NotRun,
            "失敗的不能被寫成 Empty，否則補跑永遠補不到它"
        );
        let counts = store.ocr_counts().unwrap();
        assert_eq!((counts.not_run, counts.empty, counts.text), (1, 1, 1));
    }

    #[test]
    fn rerunning_only_retries_what_is_still_not_run() {
        let (_tmp, mut store, pics) = library_with(2);
        let mut by = HashMap::from([
            (
                pics[0].1.clone(),
                Ok(OcrText::from_lines(vec![line("笑死")])),
            ),
            (pics[1].1.clone(), Err("暫時壞了".to_string())),
        ]);
        let fake = Fake {
            by_bytes: by.clone(),
            calls: Mutex::new(0),
        };
        run_pending(&mut store, &fake, &never_stop(), |_, _| {}).unwrap();
        assert_eq!(*fake.calls.lock().unwrap(), 2);

        by.insert(
            pics[1].1.clone(),
            Ok(OcrText::from_lines(vec![line("收到")])),
        );
        let fake = Fake {
            by_bytes: by,
            calls: Mutex::new(0),
        };
        let report = run_pending(&mut store, &fake, &never_stop(), |_, _| {}).unwrap();
        assert_eq!(*fake.calls.lock().unwrap(), 1, "已經有結果的不重跑");
        assert_eq!(report.text, 1);
        assert_eq!(store.ocr_counts().unwrap().not_run, 0);
    }

    #[test]
    fn stop_flag_ends_the_run_before_the_next_picture() {
        let (_tmp, mut store, pics) = library_with(3);
        let by_bytes = pics
            .iter()
            .map(|(_, b)| (b.clone(), Ok(OcrText::Empty)))
            .collect();
        let fake = Fake {
            by_bytes,
            calls: Mutex::new(0),
        };
        let stop = AtomicBool::new(false);
        let report = run_pending(&mut store, &fake, &stop, |done, _| {
            if done == 1 {
                stop.store(true, Ordering::Relaxed);
            }
        })
        .unwrap();
        assert_eq!(report.done(), 1);
        assert_eq!(store.ocr_counts().unwrap().not_run, 2);
    }

    #[test]
    fn the_worker_fills_in_pictures_added_while_it_is_running() {
        let (tmp, mut store, pics) = library_with(2);
        let mut by_bytes: HashMap<_, _> = pics
            .iter()
            .map(|(_, b)| (b.clone(), Ok(OcrText::from_lines(vec![line("先跑的")]))))
            .collect();
        let late = picture(211);
        by_bytes.insert(late.clone(), Ok(OcrText::from_lines(vec![line("後來的")])));
        let fake = Arc::new(Fake {
            by_bytes,
            calls: Mutex::new(0),
        });
        let worker = OcrWorker::start(tmp.path().to_path_buf(), fake);

        let Added::New(late_id) = ingest::add(&mut store, &late, Source::Clipboard).unwrap() else {
            panic!("應該是新的")
        };
        worker.wake();
        let deadline = Instant::now() + Duration::from_secs(10);
        while store.ocr_counts().unwrap().not_run > 0 {
            assert!(
                Instant::now() < deadline,
                "背景補跑 10 秒內沒完成：{:?}",
                worker.last_error()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(store.meme(late_id).unwrap().unwrap().ocr.plain(), "後來的");
        assert_eq!(
            store.meme(pics[0].0).unwrap().unwrap().ocr.plain(),
            "先跑的"
        );
        assert_eq!(worker.last_error(), None);
        worker.stop();
    }

    #[test]
    fn ingest_does_not_wait_for_ocr() {
        let (_tmp, mut store, _) = library_with(1);
        let again = picture(97);
        let Added::New(id) = ingest::add(&mut store, &again, Source::Clipboard).unwrap() else {
            panic!("應該是新的")
        };
        assert_eq!(store.meme(id).unwrap().unwrap().ocr, OcrText::NotRun);
    }

    #[test]
    fn spaces_touching_chinese_go_but_spaces_between_latin_words_stay() {
        assert_eq!(tidy_line("準 時 下 班"), "準時下班");
        assert_eq!(tidy_line("第 87 次 準時"), "第87次準時");
        assert_eq!(tidy_line("加班  OK"), "加班OK");
        assert_eq!(tidy_line("Friday  night 下班"), "Friday night下班");
        assert_eq!(tidy_line("  收到 "), "收到");
        assert_eq!(tidy_line(" "), "");
    }

    #[test]
    fn language_status_asks_for_the_chinese_pack_only_when_the_engine_is_not_chinese() {
        let en = LanguageStatus {
            using: Some("en-US".into()),
            installed: vec!["en-US".into()],
        };
        assert!(!en.is_chinese());
        assert!(en.chinese_hint().unwrap().contains("繁體中文"));
        let zh = LanguageStatus {
            using: Some("zh-Hant-TW".into()),
            installed: vec!["zh-Hant-TW".into()],
        };
        assert!(zh.is_chinese() && zh.chinese_hint().is_none());
        let none = LanguageStatus {
            using: None,
            installed: vec![],
        };
        assert!(none.chinese_hint().is_some());
    }

    fn at(text: &str, x: f32, y: f32) -> OcrLine {
        OcrLine {
            text: text.into(),
            rect: OcrRect {
                x,
                y,
                w: 100.0,
                h: 20.0,
            },
        }
    }

    #[test]
    fn merging_passes_keeps_every_reading_of_the_same_place_that_differs_and_drops_repeats() {
        let first = vec![at("準時下班", 0.0, 0.0), at("摸奃", 0.0, 50.0)];
        let second = vec![
            at("準時下班", 2.0, 1.0),
            at("摸魚", 1.0, 49.0),
            at("準時下", 0.0, 0.0),
            at("Friday", 0.0, 100.0),
        ];
        let merged = merge_lines(first, second);
        let mut texts: Vec<_> = merged.iter().map(|l| l.text.as_str()).collect();
        texts.sort_unstable();
        let mut want = ["準時下班", "摸奃", "摸魚", "Friday"];
        want.sort_unstable();
        assert_eq!(texts, want, "同位置同字或較短的只留一份，不同的字兩份都留");

        let longer = merge_lines(vec![at("準時", 0.0, 0.0)], vec![at("準時下班", 0.0, 0.0)]);
        assert_eq!(longer.len(), 1);
        assert_eq!(longer[0].text, "準時下班", "短的被長的包含時換成長的");

        let apart = merge_lines(vec![at("笑死", 0.0, 0.0)], vec![at("笑死", 0.0, 300.0)]);
        assert_eq!(apart.len(), 2, "位置不同的同一句是兩行");
    }
}
