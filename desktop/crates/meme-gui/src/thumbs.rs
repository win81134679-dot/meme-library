//! 縮圖紋理：背景執行緒解 `thumbs\<sha256>.webp`，畫面執行緒每格最多上傳幾張到 GPU，LRU 留最近看過的 400 張。
//! 詳細面板的大圖另有一個只留 3 張的快取，從原圖解到長邊 1200。
//!
//! 想要的清單每一格重排：圖牆把看得到的列（前後各多兩列）交過來，還沒解的照順序排隊，捲走了就從佇列拿掉，
//! 所以快速捲過一萬張不會在背後堆一長串用不到的解碼。

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use meme_core::model::MemeId;

use crate::lru::Lru;

pub const THUMB_CAPACITY: usize = 400;
const BIG_CAPACITY: usize = 3;
pub const BIG_EDGE: u32 = 1200;
/// 每格最多上傳幾張；一次上傳太多那一格會掉格。
const UPLOADS_PER_FRAME: usize = 12;
const WORKERS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    pub id: MemeId,
    pub big: bool,
}

#[derive(Debug, Clone)]
pub struct Request {
    pub key: Key,
    /// 依序試，第一個解得開的就用（縮圖不在時退回原圖）。
    pub paths: Vec<PathBuf>,
}

type Decoded = (Key, Result<ColorImage, String>);

struct Shared {
    queue: Mutex<VecDeque<Request>>,
    ready: Condvar,
}

pub struct Thumbs {
    thumbs: Lru<MemeId, TextureHandle>,
    bigs: Lru<MemeId, TextureHandle>,
    shared: Arc<Shared>,
    rx: Receiver<Decoded>,
    /// 已經交給背景、還沒收到結果的。
    in_flight: HashSet<Key>,
    failed: HashSet<Key>,
    waiting: VecDeque<Decoded>,
    frame_wants: Vec<Request>,
    bytes: usize,
    pub bytes_peak: usize,
    /// 開程式以來上傳到 GPU 幾張（量測時看有沒有真的在載圖）。
    pub uploads: usize,
}

impl Thumbs {
    pub fn new(ctx: &egui::Context) -> Thumbs {
        let shared = Arc::new(Shared {
            queue: Mutex::new(VecDeque::new()),
            ready: Condvar::new(),
        });
        let (tx, rx) = mpsc::channel();
        for n in 0..WORKERS {
            let (shared, tx, ctx): (_, Sender<Decoded>, _) =
                (shared.clone(), tx.clone(), ctx.clone());
            let _ = std::thread::Builder::new()
                .name(format!("meme-thumb-{n}"))
                .spawn(move || worker(&shared, &tx, &ctx));
        }
        Thumbs {
            thumbs: Lru::new(THUMB_CAPACITY),
            bigs: Lru::new(BIG_CAPACITY),
            shared,
            rx,
            in_flight: HashSet::new(),
            failed: HashSet::new(),
            waiting: VecDeque::new(),
            frame_wants: Vec::new(),
            bytes: 0,
            bytes_peak: 0,
            uploads: 0,
        }
    }

    fn cache(&mut self, big: bool) -> &mut Lru<MemeId, TextureHandle> {
        if big {
            &mut self.bigs
        } else {
            &mut self.thumbs
        }
    }

    pub fn get(&mut self, key: Key) -> Option<TextureHandle> {
        self.cache(key.big).get(&key.id).cloned()
    }

    pub fn failed(&self, key: Key) -> bool {
        self.failed.contains(&key)
    }

    pub fn loaded(&self) -> usize {
        self.thumbs.len() + self.bigs.len()
    }

    /// 這一格想要的圖，越前面越先解（同一格裡可以叫好幾次，`flush` 時才一起排隊）。
    pub fn want(&mut self, requests: impl IntoIterator<Item = Request>) {
        self.frame_wants.extend(requests);
    }

    /// 每格結尾呼叫：上一格還沒輪到的拿掉，換成這一格要的。已經在快取、正在解、解不開的跳過。
    pub fn flush(&mut self) {
        let requests = std::mem::take(&mut self.frame_wants);
        let mut queue = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
        for stale in queue.drain(..) {
            self.in_flight.remove(&stale.key);
        }
        for req in requests {
            let k = req.key;
            let cached = if k.big {
                self.bigs.contains(&k.id)
            } else {
                self.thumbs.contains(&k.id)
            };
            if cached || self.in_flight.contains(&k) || self.failed.contains(&k) {
                continue;
            }
            self.in_flight.insert(k);
            queue.push_back(req);
        }
        drop(queue);
        self.shared.ready.notify_all();
    }

    /// 每格開頭呼叫：收背景解好的圖，最多上傳 `UPLOADS_PER_FRAME` 張。回傳還有沒有沒處理完的（要再重畫）。
    pub fn upload(&mut self, ctx: &egui::Context) -> bool {
        while let Ok(d) = self.rx.try_recv() {
            self.waiting.push_back(d);
        }
        for _ in 0..UPLOADS_PER_FRAME {
            let Some((key, result)) = self.waiting.pop_front() else {
                break;
            };
            self.in_flight.remove(&key);
            match result {
                Ok(img) => {
                    let options = if key.big {
                        TextureOptions {
                            mipmap_mode: Some(egui::TextureFilter::Linear),
                            ..TextureOptions::LINEAR
                        }
                    } else {
                        TextureOptions::LINEAR
                    };
                    let tex = ctx.load_texture(format!("{:?}", key), img, options);
                    self.uploads += 1;
                    self.bytes += tex.byte_size();
                    for (_, old) in self.cache(key.big).insert(key.id, tex) {
                        self.bytes = self.bytes.saturating_sub(old.byte_size());
                    }
                    self.bytes_peak = self.bytes_peak.max(self.bytes);
                }
                Err(_) => {
                    self.failed.insert(key);
                }
            }
        }
        !self.waiting.is_empty() || !self.in_flight.is_empty()
    }

    /// 這張圖換了內容（重新匯入、改了縮圖）或被清掉：下次重解。
    pub fn forget(&mut self, id: MemeId) {
        for big in [false, true] {
            if let Some(old) = self.cache(big).remove(&id) {
                self.bytes = self.bytes.saturating_sub(old.byte_size());
            }
            self.failed.remove(&Key { id, big });
        }
    }

    /// 讀不到的那幾格下次畫到時再讀一次（同步剛補上原圖或縮圖）。
    pub fn retry_failed(&mut self) {
        self.failed.clear();
    }

    pub fn clear(&mut self) {
        self.thumbs.clear();
        self.bigs.clear();
        self.failed.clear();
        self.bytes = 0;
    }
}

fn worker(shared: &Shared, tx: &Sender<Decoded>, ctx: &egui::Context) {
    loop {
        let req = {
            let mut q = shared.queue.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(r) = q.pop_front() {
                    break r;
                }
                q = shared.ready.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let edge = if req.key.big {
            BIG_EDGE
        } else {
            meme_core::ingest::THUMB_EDGE
        };
        let result = req
            .paths
            .iter()
            .find_map(|p| decode(p, edge).ok())
            .ok_or_else(|| "解不開".to_string());
        if tx.send((req.key, result)).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

pub fn decode(path: &std::path::Path, max_edge: u32) -> Result<ColorImage, String> {
    let img = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?;
    let img = if img.width().max(img.height()) > max_edge {
        img.thumbnail(max_edge, max_edge)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}
