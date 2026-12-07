//! 收圖：拖進來的檔、整個資料夾、剪貼簿的圖。在背景執行緒用自己的 `Store` 一張一張交給 `ingest::add`，
//! 畫面每一格收進度；很像的圖照存，排進「要怎麼處理」的佇列讓使用者選。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

use meme_core::ingest::{self, Added, IngestError};
use meme_core::model::{MemeId, Op, Source, Time};
use meme_core::store::Store;
use meme_core::tags;

const IMAGE_EXTS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];

#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// 拖進來的檔或資料夾。
    Dropped(PathBuf),
    /// 「匯入資料夾…」選的資料夾。
    Folder(PathBuf),
    /// 剪貼簿或測試餵進來的位元組。
    Bytes { bytes: Vec<u8>, url: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Progress {
    /// 這次匯入的來源怎麼稱呼（「下載\梗圖」「剪貼簿」「5 個檔」）。
    pub label: String,
    pub total: usize,
    pub done: usize,
    pub added: Vec<MemeId>,
    pub duplicates: Vec<MemeId>,
    pub near: usize,
    pub failed: Vec<Failure>,
    pub finished: bool,
    pub stopped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NearPrompt {
    pub new: MemeId,
    pub existing: MemeId,
    pub distance: u32,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NearChoice {
    /// 留新的那張，舊的進回收區；舊的標籤、備註、收藏搬到新的上。
    #[default]
    ReplaceOld,
    KeepBoth,
    /// 新的那張進回收區。
    SkipNew,
}

enum Msg {
    Progress(Progress),
    Near(NearPrompt),
}

pub struct Job {
    rx: Receiver<Msg>,
    stop: Arc<AtomicBool>,
    pub progress: Progress,
}

impl Job {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// 收這一格之前送來的進度與「很像」的提示。
    pub fn poll(&mut self) -> Vec<NearPrompt> {
        let mut near = Vec::new();
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Progress(p) => self.progress = p,
                Msg::Near(n) => near.push(n),
            }
        }
        near
    }
}

/// 開一條背景執行緒收這些圖。`wake` 在每收進一張新圖後叫（重畫、叫 OCR 起來）。
pub fn start(dir: PathBuf, inputs: Vec<Input>, wake: impl Fn() + Send + 'static) -> Job {
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let label = label_of(&inputs);
    let progress = Progress {
        label: label.clone(),
        ..Progress::default()
    };
    let job_stop = stop.clone();
    std::thread::Builder::new()
        .name("meme-import".into())
        .spawn(move || run(&dir, inputs, label, &job_stop, &tx, &wake))
        .ok();
    Job { rx, stop, progress }
}

fn run(
    dir: &Path,
    inputs: Vec<Input>,
    label: String,
    stop: &AtomicBool,
    tx: &Sender<Msg>,
    wake: &dyn Fn(),
) {
    let mut p = Progress {
        label,
        ..Progress::default()
    };
    let mut store = match Store::open(dir) {
        Ok(s) => s,
        Err(e) => {
            p.failed.push(Failure {
                name: "梗圖庫".into(),
                reason: e.to_string(),
            });
            p.finished = true;
            let _ = tx.send(Msg::Progress(p));
            wake();
            return;
        }
    };
    let units = expand(inputs);
    p.total = units.len();
    let _ = tx.send(Msg::Progress(p.clone()));
    for unit in units {
        if stop.load(Ordering::Relaxed) {
            p.stopped = true;
            break;
        }
        let (name, result) = ingest_one(&mut store, unit);
        p.done += 1;
        match result {
            Ok(Added::New(id)) => p.added.push(id),
            Ok(Added::Duplicate(id)) => p.duplicates.push(id),
            Ok(Added::NearDuplicate {
                id,
                existing,
                distance,
            }) => {
                p.added.push(id);
                p.near += 1;
                let _ = tx.send(Msg::Near(NearPrompt {
                    new: id,
                    existing,
                    distance,
                    name: name.clone(),
                }));
            }
            Err(reason) => p.failed.push(Failure { name, reason }),
        }
        let _ = tx.send(Msg::Progress(p.clone()));
        wake();
    }
    p.finished = true;
    let _ = tx.send(Msg::Progress(p));
    wake();
}

enum Unit {
    File { path: PathBuf, dropped: bool },
    Bytes { bytes: Vec<u8>, url: Option<String> },
}

fn ingest_one(store: &mut Store, unit: Unit) -> (String, Result<Added, String>) {
    match unit {
        Unit::File { path, dropped } => {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) => return (name, Err(format!("讀不到檔案：{e}"))),
            };
            let source = if dropped {
                Source::Drop {
                    original_name: name.clone(),
                }
            } else {
                Source::File {
                    path: path.display().to_string(),
                }
            };
            let result = ingest::add(store, &bytes, source).map_err(|e| reason(&path, &e));
            (name, result)
        }
        Unit::Bytes { bytes, url } => {
            let source = match url {
                Some(url) => Source::Url { url },
                None => Source::Clipboard,
            };
            let result =
                ingest::add(store, &bytes, source).map_err(|e| reason(Path::new("剪貼簿"), &e));
            ("剪貼簿的圖".into(), result)
        }
    }
}

/// 拖進來的檔一律試（不支援的要列進「沒匯入」告訴使用者）；資料夾裡只挑圖檔，其他檔安靜略過。
fn expand(inputs: Vec<Input>) -> Vec<Unit> {
    let mut out = Vec::new();
    for input in inputs {
        match input {
            Input::Dropped(path) if path.is_dir() => {
                out.extend(images_in(&path).into_iter().map(|p| Unit::File {
                    path: p,
                    dropped: true,
                }));
            }
            Input::Dropped(path) => out.push(Unit::File {
                path,
                dropped: true,
            }),
            Input::Folder(path) => out.extend(images_in(&path).into_iter().map(|p| Unit::File {
                path: p,
                dropped: false,
            })),
            Input::Bytes { bytes, url } => out.push(Unit::Bytes { bytes, url }),
        }
    }
    out
}

/// 資料夾（含子資料夾）裡副檔名是圖的檔，照路徑排序。
pub fn images_in(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() => stack.push(path),
                Ok(t) if t.is_file() && is_image_name(&path) => found.push(path),
                _ => {}
            }
        }
    }
    found.sort();
    found
}

fn is_image_name(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// 沒匯入的原因，寫成使用者知道下一步怎麼做的話。
pub fn reason(path: &Path, err: &IngestError) -> String {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match err {
        IngestError::UnsupportedFormat => match ext.as_str() {
            "heic" | "heif" => "還不支援 HEIC，先用相簿另存成 JPEG".into(),
            "mp4" | "mov" | "webm" => "影片要等之後的版本".into(),
            _ => "不是圖片，或是還不支援的格式（支援 PNG、JPEG、WebP、GIF）".into(),
        },
        IngestError::Decode(_) => "檔案損毀，打不開".into(),
        IngestError::Io(e) => format!("讀不到檔案：{e}"),
        IngestError::Store(e) => format!("寫不進梗圖庫：{e}"),
    }
}

fn label_of(inputs: &[Input]) -> String {
    match inputs {
        [Input::Bytes { .. }] => "剪貼簿".into(),
        [Input::Folder(p)] | [Input::Dropped(p)] if p.is_dir() => short_dir(p),
        [Input::Dropped(p)] => p
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        many => format!("{} 個檔", many.len()),
    }
}

/// 「下載\梗圖」：最後兩層就夠認得。
fn short_dir(p: &Path) -> String {
    let parts: Vec<String> = p
        .components()
        .rev()
        .take(2)
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.into_iter().rev().collect::<Vec<_>>().join("\\")
}

/// 照使用者對「很像」的選擇處理。都是一般的 `Op`，所以同步到手機也一樣。
pub fn resolve_near(
    store: &mut Store,
    prompt: &NearPrompt,
    choice: NearChoice,
) -> Result<(), String> {
    let now = Time::now();
    match choice {
        NearChoice::KeepBoth => Ok(()),
        NearChoice::SkipNew => store
            .record(Op::Delete { id: prompt.new }, now)
            .map(|_| ())
            .map_err(|e| e.to_string()),
        NearChoice::ReplaceOld => {
            let old = store
                .meme(prompt.existing)
                .map_err(|e| e.to_string())?
                .ok_or("庫裡已經沒有那張舊的了")?;
            for tag in &old.tags {
                tags::add(store, prompt.new, tag.as_str(), now).map_err(|e| e.to_string())?;
            }
            if !old.note.is_empty() {
                store
                    .record(
                        Op::SetNote {
                            id: prompt.new,
                            note: old.note.clone(),
                        },
                        now,
                    )
                    .map_err(|e| e.to_string())?;
            }
            if old.favorite {
                store
                    .record(
                        Op::SetFavorite {
                            id: prompt.new,
                            on: true,
                        },
                        now,
                    )
                    .map_err(|e| e.to_string())?;
            }
            store
                .record(
                    Op::Delete {
                        id: prompt.existing,
                    },
                    now,
                )
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::tests::{library, png};
    use std::time::{Duration, Instant};

    fn wait(job: &mut Job) -> Vec<NearPrompt> {
        let started = Instant::now();
        let mut near = Vec::new();
        while !job.progress.finished {
            near.extend(job.poll());
            assert!(started.elapsed() < Duration::from_secs(30), "匯入沒結束");
            std::thread::sleep(Duration::from_millis(5));
        }
        near.extend(job.poll());
        near
    }

    #[test]
    fn dropped_files_and_folders_are_imported_and_bad_files_are_listed_with_a_reason() {
        let (tmp, _store, _) = library(0);
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("a.png"), png(1, 50, 40)).unwrap();
        std::fs::create_dir(src.path().join("子資料夾")).unwrap();
        std::fs::write(src.path().join("子資料夾").join("b.png"), png(2, 60, 40)).unwrap();
        std::fs::write(
            src.path().join("子資料夾").join("說明.txt"),
            b"not an image",
        )
        .unwrap();
        std::fs::write(src.path().join("IMG_2231.heic"), b"ftypheic....").unwrap();
        std::fs::write(src.path().join("壞掉了.png"), b"\x89PNG\r\n\x1a\nbroken").unwrap();

        let mut job = start(
            tmp.path().to_path_buf(),
            vec![
                Input::Dropped(src.path().join("子資料夾")),
                Input::Dropped(src.path().join("a.png")),
                Input::Dropped(src.path().join("IMG_2231.heic")),
                Input::Dropped(src.path().join("壞掉了.png")),
                Input::Dropped(src.path().join("a.png")),
            ],
            || {},
        );
        wait(&mut job);
        let p = &job.progress;
        assert_eq!(p.total, 5, "資料夾裡的 txt 不算；拖進來的檔每個都算");
        assert_eq!(p.done, 5);
        assert_eq!(p.added.len(), 2);
        assert_eq!(p.duplicates.len(), 1, "同一張拖兩次，第二次是重複");
        assert_eq!(
            p.failed,
            vec![
                Failure {
                    name: "IMG_2231.heic".into(),
                    reason: "還不支援 HEIC，先用相簿另存成 JPEG".into()
                },
                Failure {
                    name: "壞掉了.png".into(),
                    reason: "檔案損毀，打不開".into()
                },
            ]
        );
        assert_eq!(p.label, "5 個檔");
        let store = Store::open(tmp.path()).unwrap();
        for id in &p.added {
            assert!(store.meme(*id).unwrap().is_some(), "收進去的讀得回來");
        }
    }

    #[test]
    fn stop_ends_the_import_early() {
        let (tmp, _store, _) = library(0);
        let src = tempfile::tempdir().unwrap();
        for k in 0..40u8 {
            std::fs::write(
                src.path().join(format!("{k:02}.png")),
                png(k * 3 + 1, 300, 200),
            )
            .unwrap();
        }
        let mut job = start(
            tmp.path().to_path_buf(),
            vec![Input::Folder(src.path().into())],
            || {},
        );
        job.stop();
        wait(&mut job);
        assert!(job.progress.stopped, "停止匯入會被記下來");
        assert!(job.progress.done < 40, "停在中途：{}", job.progress.done);
    }

    #[test]
    fn clipboard_bytes_go_through_the_same_path() {
        let (tmp, _store, _) = library(0);
        let mut job = start(
            tmp.path().to_path_buf(),
            vec![Input::Bytes {
                bytes: png(9, 30, 30),
                url: Some("https://example.com/a.png".into()),
            }],
            || {},
        );
        wait(&mut job);
        assert_eq!(job.progress.label, "剪貼簿");
        let store = Store::open(tmp.path()).unwrap();
        let meme = store.meme(job.progress.added[0]).unwrap().unwrap();
        assert_eq!(
            meme.facts.source,
            Source::Url {
                url: "https://example.com/a.png".into()
            }
        );
    }

    #[test]
    fn near_duplicates_ask_and_each_choice_does_what_it_says() {
        for choice in [
            NearChoice::ReplaceOld,
            NearChoice::KeepBoth,
            NearChoice::SkipNew,
        ] {
            let (tmp, mut store, _) = library(0);
            let base = image::RgbaImage::from_fn(640, 480, |x, y| {
                let (fx, fy) = (x * 100 / 640, y * 100 / 480);
                if fx > 20 && fx < 60 && fy > 30 && fy < 80 {
                    image::Rgba([230, 90, 40, 255])
                } else {
                    image::Rgba([(fx * 2) as u8, 60, (fy * 2) as u8, 255])
                }
            });
            let encode = |img: &image::RgbaImage| {
                let mut out = Vec::new();
                img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
                    .unwrap();
                out
            };
            let old = match ingest::add(&mut store, &encode(&base), Source::Clipboard).unwrap() {
                Added::New(id) => id,
                other => panic!("{other:?}"),
            };
            tags::add(&mut store, old, "上班", Time::now()).unwrap();
            store
                .record(
                    Op::SetNote {
                        id: old,
                        note: "週五專用".into(),
                    },
                    Time::now(),
                )
                .unwrap();
            let mut jpeg = Vec::new();
            image::DynamicImage::ImageRgba8(base.clone())
                .to_rgb8()
                .write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(
                    &mut jpeg, 60,
                ))
                .unwrap();
            let mut job = start(
                tmp.path().to_path_buf(),
                vec![Input::Bytes {
                    bytes: jpeg,
                    url: None,
                }],
                || {},
            );
            let near = wait(&mut job);
            assert_eq!(
                near.len(),
                1,
                "同一張圖重新壓成 JPEG 被認成很像：{:?}",
                job.progress
            );
            assert_eq!(near[0].existing, old);
            resolve_near(&mut store, &near[0], choice).unwrap();
            let new = store.meme(near[0].new).unwrap().unwrap();
            let old_now = store.meme(old).unwrap().unwrap();
            match choice {
                NearChoice::ReplaceOld => {
                    assert!(old_now.deleted_at.is_some(), "舊的進回收區");
                    assert!(new.deleted_at.is_none());
                    assert_eq!(new.note, "週五專用", "備註搬過來");
                    assert!(new.tags.iter().any(|t| t.as_str() == "上班"), "標籤搬過來");
                }
                NearChoice::KeepBoth => {
                    assert!(old_now.deleted_at.is_none() && new.deleted_at.is_none());
                }
                NearChoice::SkipNew => {
                    assert!(new.deleted_at.is_some(), "新的進回收區");
                    assert!(old_now.deleted_at.is_none());
                }
            }
        }
    }

    #[test]
    fn reasons_tell_what_to_do_next() {
        let unsupported = IngestError::UnsupportedFormat;
        assert_eq!(
            reason(Path::new("跳舞.mp4"), &unsupported),
            "影片要等之後的版本"
        );
        assert!(reason(Path::new("x.bmp"), &unsupported).contains("支援 PNG"));
        assert_eq!(short_dir(Path::new(r"C:\Users\me\下載\梗圖")), r"下載\梗圖");
    }
}
