//! 收圖的唯一入口：`add(store, bytes, source)`。拖放、剪貼簿、分享表、右鍵、`meme add` 都走這裡，
//! 格式判斷與解碼都在這一層，往下只有 `MemeFacts`。
//!
//! 每一步都能被重跑：blob 與縮圖先寫 `.part` 再改名，最後才記 `AddMeme`。所以不管在哪一步當掉，下次重跑看到的
//! 不是完整的檔就是什麼都沒有；已經記下的圖 sha256 相同，回 `Duplicate`。

use std::io::{Cursor, Write};
use std::path::Path;
use std::time::Duration;

use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::{DynamicImage, ExtendedColorType, ImageEncoder, ImageFormat};

use crate::dedup;
use crate::model::{Derived, MediaKind, MemeFacts, MemeId, Sha256, Source, Time};
use crate::store::{Recorded, Store, StoreError};

/// 縮圖的長邊像素數。
pub const THUMB_EDGE: u32 = 320;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Added {
    New(MemeId),
    /// sha256 相同：庫裡已經有這張，什麼都沒寫。
    Duplicate(MemeId),
    /// 照樣存了（`id`），但跟 `existing` 很像（pHash 距離 `distance`），讓畫面問「要留嗎」。
    NearDuplicate {
        id: MemeId,
        existing: MemeId,
        distance: u32,
    },
}

impl Added {
    /// 結果是哪一張：新存的，或庫裡原本就有的那張。
    pub fn id(&self) -> MemeId {
        match self {
            Added::New(id) | Added::Duplicate(id) | Added::NearDuplicate { id, .. } => *id,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    /// 不是 PNG、JPEG、WebP、GIF（資料夾批次匯入時用來「跳過非圖檔」）。
    #[error("不是支援的圖片格式（支援 PNG、JPEG、WebP、GIF）")]
    UnsupportedFormat,
    #[error("圖片解不開：{0}")]
    Decode(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// 收一張圖。`bytes` 是原檔內容，原樣存進 `blobs\`。
pub fn add(store: &mut Store, bytes: &[u8], source: Source) -> Result<Added, IngestError> {
    add_derived(store, bytes, source, None)
}

/// 同 `add`，但這張是從庫裡另一張改出來的（編輯器另存）：`derived_from` 記來源與整份編輯文件。
pub fn add_derived(
    store: &mut Store,
    bytes: &[u8],
    source: Source,
    derived_from: Option<Derived>,
) -> Result<Added, IngestError> {
    let (format, kind) = sniff(bytes)?;
    let sha256 = Sha256::of(bytes);
    if let Some(existing) = store.find_by_sha256(&sha256)? {
        return Ok(Added::Duplicate(existing));
    }

    let img = image::load_from_memory_with_format(bytes, format)
        .map_err(|e| IngestError::Decode(e.to_string()))?;
    let (width, height) = (img.width(), img.height());
    let thumb = if width.max(height) > THUMB_EDGE {
        img.thumbnail(THUMB_EDGE, THUMB_EDGE)
    } else {
        img
    };
    // 雜湊算在縮圖上：比對的只是大致的樣子，在 320 px 上算比在原圖上快很多。
    let phash = dedup::phash(&thumb);

    let blob = store.blob_path(&sha256, kind);
    write_once(&blob, || Ok(bytes.to_vec()))?;
    write_once(&store.thumb_path(&sha256), || encode_thumb(&thumb))?;

    let near = store.nearest_phash(phash)?;
    let facts = MemeFacts {
        id: MemeId::generate(),
        sha256,
        phash,
        kind,
        width,
        height,
        bytes: bytes.len() as u64,
        added_at: Time::now(),
        source,
        derived_from,
    };
    let id = facts.id;
    match store.record_new_meme(facts, Time::now())? {
        Recorded::Existing(existing) => Ok(Added::Duplicate(existing)),
        Recorded::New(_) => Ok(match near {
            Some((existing, distance)) => Added::NearDuplicate {
                id,
                existing,
                distance,
            },
            None => Added::New(id),
        }),
    }
}

/// 照原圖重做一張縮圖（設定頁「重建縮圖」）：跟收圖同一套大小與編碼，寫到暫存檔再改名蓋掉舊的。
/// 原圖不在（清過回收區）回 `Ok(false)`。
pub fn rebuild_thumb(store: &Store, sha256: &Sha256, kind: MediaKind) -> Result<bool, IngestError> {
    let bytes = match std::fs::read(store.blob_path(sha256, kind)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let (format, _) = sniff(&bytes)?;
    let img = image::load_from_memory_with_format(&bytes, format)
        .map_err(|e| IngestError::Decode(e.to_string()))?;
    let thumb = if img.width().max(img.height()) > THUMB_EDGE {
        img.thumbnail(THUMB_EDGE, THUMB_EDGE)
    } else {
        img
    };
    let path = store.thumb_path(sha256);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut part = path.as_os_str().to_owned();
    part.push(".rebuild");
    std::fs::write(&part, encode_thumb(&thumb)?)?;
    std::fs::rename(&part, &path)?;
    Ok(true)
}

/// 剪貼簿的 DIB（`CF_DIB`：資訊標頭＋調色盤＋像素，沒有 14 位元組的檔頭）轉成 PNG 位元組，再交給 `add`。
pub fn dib_to_png(dib: &[u8]) -> Result<Vec<u8>, IngestError> {
    let bad = |what: &str| IngestError::Decode(format!("剪貼簿的點陣圖{what}"));
    let word = |at: usize| -> Option<u32> {
        dib.get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("4 個位元組")))
    };
    let header = word(0).ok_or_else(|| bad("太短"))?;
    if header < 40 {
        return Err(bad("的標頭不是 BITMAPINFOHEADER 以上"));
    }
    let bit_count = dib
        .get(14..16)
        .map(|b| u32::from(u16::from_le_bytes([b[0], b[1]])))
        .ok_or_else(|| bad("太短"))?;
    let compression = word(16).ok_or_else(|| bad("太短"))?;
    let colors_used = word(32).ok_or_else(|| bad("太短"))?;

    let palette = match colors_used {
        0 if bit_count <= 8 => 4 * (1u32 << bit_count),
        n => 4 * n,
    };
    // 40 位元組的標頭後面，BI_BITFIELDS 接 3 個遮罩、BI_ALPHABITFIELDS 接 4 個；更大的標頭已經內含遮罩。
    let masks = match (header, compression) {
        (40, 3) => 12,
        (40, 6) => 16,
        _ => 0,
    };
    let pixel_offset = 14u32
        .checked_add(header)
        .and_then(|n| n.checked_add(palette))
        .and_then(|n| n.checked_add(masks))
        .ok_or_else(|| bad("的標頭不合理"))?;

    let mut bmp = Vec::with_capacity(dib.len() + 14);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&u32::try_from(dib.len() + 14).unwrap_or(0).to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&pixel_offset.to_le_bytes());
    bmp.extend_from_slice(dib);

    let img = image::load_from_memory_with_format(&bmp, ImageFormat::Bmp)
        .map_err(|e| IngestError::Decode(e.to_string()))?;
    let rgba = img.to_rgba8();
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            ExtendedColorType::Rgba8,
        )
        .map_err(|e| IngestError::Decode(e.to_string()))?;
    Ok(png)
}

fn sniff(bytes: &[u8]) -> Result<(ImageFormat, MediaKind), IngestError> {
    match image::guess_format(bytes) {
        Ok(ImageFormat::Png) => Ok((ImageFormat::Png, MediaKind::Png)),
        Ok(ImageFormat::Jpeg) => Ok((ImageFormat::Jpeg, MediaKind::Jpeg)),
        Ok(ImageFormat::WebP) => Ok((ImageFormat::WebP, MediaKind::Webp)),
        Ok(ImageFormat::Gif) => Ok((ImageFormat::Gif, MediaKind::Gif)),
        _ => Err(IngestError::UnsupportedFormat),
    }
}

/// 縮圖是無損 WebP：image 的 WebP 編碼器只會無損，縮圖本來就小。
fn encode_thumb(thumb: &DynamicImage) -> Result<Vec<u8>, IngestError> {
    let rgba = thumb.to_rgba8();
    let mut out = Cursor::new(Vec::new());
    WebPEncoder::new_lossless(&mut out)
        .write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            ExtendedColorType::Rgba8,
        )
        .map_err(|e| IngestError::Decode(e.to_string()))?;
    Ok(out.into_inner())
}

/// 超過這個時間的 `.part` 視為上次當掉留下的。正常寫一張圖遠小於這個數字。
const STALE_PART: Duration = Duration::from_secs(10);
const WRITE_ATTEMPTS: u32 = 400;

/// 檔名就是內容的雜湊，所以已經有就是同一份。`.part` 用 `create_new` 當鎖：建得起來的人寫、改名；
/// 已經有別人的 `.part` 就等它改名完成，等到它過期（上次當掉留下的）才清掉重來。
/// 右鍵多選會同時叫起好幾個行程收同一張，所以不能一看到 `.part` 就刪。
fn write_once(
    path: &Path,
    content: impl FnOnce() -> Result<Vec<u8>, IngestError>,
) -> Result<(), IngestError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = part_path(path);
    let mut content = Some(content);
    let mut bytes: Option<Vec<u8>> = None;
    for _ in 0..WRITE_ATTEMPTS {
        if path.is_file() {
            return Ok(());
        }
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part)
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if is_stale(&part) {
                    let _ = std::fs::remove_file(&part);
                } else {
                    std::thread::sleep(Duration::from_millis(25));
                }
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        if bytes.is_none() {
            bytes = Some(match content.take() {
                Some(make) => make()?,
                None => Vec::new(),
            });
        }
        let written = file.write_all(bytes.as_deref().unwrap_or_default());
        drop(file);
        if let Err(e) = written {
            let _ = std::fs::remove_file(&part);
            return Err(e.into());
        }
        // 改名失敗多半是別的行程把這個過期判斷成「上次當掉的」清掉了；回頭看檔在不在，不在就重寫。
        if std::fs::rename(&part, path).is_ok() {
            return Ok(());
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        format!("寫不出 {}：另一個行程一直占著 .part", path.display()),
    )
    .into())
}

fn is_stale(part: &Path) -> bool {
    std::fs::metadata(part)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age > STALE_PART)
}

fn part_path(path: &Path) -> std::path::PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::codecs::jpeg::JpegEncoder;
    use image::{Delay, Frame, Rgba, RgbaImage};

    fn library() -> (tempfile::TempDir, Store) {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::init(&tmp.path().join("梗圖庫")).unwrap();
        (tmp, store)
    }

    /// 有結構的圖（不是雜訊）：pHash 看的是低頻，重新編碼不該改變它。
    fn scene(w: u32, h: u32, seed: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            let (fx, fy) = (x * 100 / w, y * 100 / h);
            let blob = match seed {
                0 => fx > 20 && fx < 60 && fy > 30 && fy < 80,
                1 => fx > 55 && fx < 95 && fy > 5 && fy < 40,
                _ => (fx / 50 + fy / 25) % 2 == 0,
            };
            if blob {
                Rgba([230, 90, 40, 255])
            } else {
                Rgba([(fx * 2) as u8, 60, (fy * 2) as u8, 255])
            }
        })
    }

    fn png(img: &RgbaImage) -> Vec<u8> {
        let mut out = Vec::new();
        PngEncoder::new(&mut out)
            .write_image(
                img.as_raw(),
                img.width(),
                img.height(),
                ExtendedColorType::Rgba8,
            )
            .unwrap();
        out
    }

    fn jpeg_of(img: &RgbaImage, quality: u8) -> Vec<u8> {
        let rgb = DynamicImage::ImageRgba8(img.clone()).to_rgb8();
        let mut out = Vec::new();
        JpegEncoder::new_with_quality(&mut out, quality)
            .write_image(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                ExtendedColorType::Rgb8,
            )
            .unwrap();
        out
    }

    #[test]
    fn a_broken_or_missing_thumbnail_is_rebuilt_from_the_original() {
        let (_tmp, mut store) = library();
        let id = add(&mut store, &png(&scene(900, 600, 0)), Source::Clipboard)
            .unwrap()
            .id();
        let facts = store.meme(id).unwrap().unwrap().facts;
        let thumb = store.thumb_path(&facts.sha256);
        let good = std::fs::read(&thumb).unwrap();
        std::fs::write(&thumb, b"broken").unwrap();
        assert!(rebuild_thumb(&store, &facts.sha256, facts.kind).unwrap());
        assert_eq!(std::fs::read(&thumb).unwrap(), good, "跟收圖時做的一模一樣");
        std::fs::remove_file(&thumb).unwrap();
        assert!(rebuild_thumb(&store, &facts.sha256, facts.kind).unwrap());
        let img = image::load_from_memory(&std::fs::read(&thumb).unwrap()).unwrap();
        assert_eq!(
            img.width().max(img.height()),
            THUMB_EDGE,
            "長邊縮到縮圖大小"
        );
        std::fs::remove_file(store.blob_path(&facts.sha256, facts.kind)).unwrap();
        assert!(
            !rebuild_thumb(&store, &facts.sha256, facts.kind).unwrap(),
            "原圖不在就跳過"
        );
    }

    fn files_under(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut found = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for entry in std::fs::read_dir(d).unwrap() {
                let p = entry.unwrap().path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    found.push(p);
                }
            }
        }
        found
    }

    fn file_source() -> Source {
        Source::File {
            path: "x.png".into(),
        }
    }

    #[test]
    fn same_picture_as_png_and_recompressed_jpeg_is_a_near_duplicate() {
        let (_tmp, mut store) = library();
        let img = scene(640, 480, 0);
        let first = add(&mut store, &png(&img), file_source()).unwrap();
        let Added::New(original) = first else {
            panic!("第一張該是 New：{first:?}");
        };
        let second = add(&mut store, &jpeg_of(&img, 60), file_source()).unwrap();
        let Added::NearDuplicate {
            id,
            existing,
            distance,
        } = second
        else {
            panic!("重新編碼的 JPEG 該是 NearDuplicate：{second:?}");
        };
        assert_eq!(existing, original);
        assert!(distance <= 6, "距離 {distance}");
        assert_ne!(id, original, "相似的照樣存成另一張");
        let (a, b) = (
            store.meme(original).unwrap().unwrap(),
            store.meme(id).unwrap().unwrap(),
        );
        assert_ne!(a.facts.sha256, b.facts.sha256);
        assert_eq!(b.facts.kind, MediaKind::Jpeg);
    }

    #[test]
    fn different_pictures_are_both_new() {
        let (_tmp, mut store) = library();
        assert!(matches!(
            add(&mut store, &png(&scene(300, 300, 0)), file_source()).unwrap(),
            Added::New(_)
        ));
        let other = add(&mut store, &png(&scene(300, 300, 2)), file_source()).unwrap();
        assert!(matches!(other, Added::New(_)), "{other:?}");
    }

    #[test]
    fn adding_the_same_bytes_again_changes_nothing() {
        let (_tmp, mut store) = library();
        let bytes = png(&scene(500, 400, 1));
        let Added::New(id) = add(&mut store, &bytes, file_source()).unwrap() else {
            panic!("第一次該是 New");
        };
        let lib = store.dir().to_path_buf();
        let before = files_under(&lib.join("blobs")).len() + files_under(&lib.join("thumbs")).len();
        for _ in 0..2 {
            assert_eq!(
                add(&mut store, &bytes, file_source()).unwrap(),
                Added::Duplicate(id)
            );
        }
        let after = files_under(&lib.join("blobs")).len() + files_under(&lib.join("thumbs")).len();
        assert_eq!((before, after), (2, 2), "blobs 與 thumbs 各一個檔");
        assert_eq!(store.phashes().unwrap().len(), 1);
    }

    #[test]
    fn broken_image_is_a_decode_error_and_leaves_nothing_behind() {
        let (_tmp, mut store) = library();
        let mut truncated = png(&scene(200, 200, 0));
        truncated.truncate(truncated.len() / 2);
        let mut headless_jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0];
        headless_jpeg.extend_from_slice(&[7; 50]);
        for bytes in [truncated, headless_jpeg] {
            let err = add(&mut store, &bytes, file_source()).unwrap_err();
            assert!(matches!(err, IngestError::Decode(_)), "{err:?}");
        }
        assert!(files_under(&store.dir().join("blobs")).is_empty());
        assert!(files_under(&store.dir().join("thumbs")).is_empty());
        assert!(store.phashes().unwrap().is_empty());
    }

    #[test]
    fn non_images_are_unsupported_not_decode_errors() {
        let (_tmp, mut store) = library();
        for bytes in [&b""[..], b"hello", b"%PDF-1.7 ..."] {
            let err = add(&mut store, bytes, file_source()).unwrap_err();
            assert!(matches!(err, IngestError::UnsupportedFormat), "{err:?}");
        }
    }

    #[test]
    fn leftover_part_files_from_a_crashed_run_are_cleaned_up() {
        let (_tmp, mut store) = library();
        let bytes = png(&scene(400, 300, 0));
        let sha = Sha256::of(&bytes);
        let blob = store.blob_path(&sha, MediaKind::Png);
        let thumb = store.thumb_path(&sha);
        std::fs::create_dir_all(blob.parent().unwrap()).unwrap();
        let (blob_part, thumb_part) = (part_path(&blob), part_path(&thumb));
        for part in [&blob_part, &thumb_part] {
            std::fs::write(part, b"half written").unwrap();
            let long_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
            std::fs::File::options()
                .write(true)
                .open(part)
                .unwrap()
                .set_modified(long_ago)
                .unwrap();
        }

        let added = add(&mut store, &bytes, file_source()).unwrap();
        assert!(matches!(added, Added::New(_)));
        assert!(!blob_part.exists() && !thumb_part.exists());
        assert_eq!(std::fs::read(&blob).unwrap(), bytes);
        assert!(
            files_under(store.dir())
                .iter()
                .all(|p| p.extension().is_none_or(|e| e != "part"))
        );
    }

    #[test]
    fn a_fresh_part_file_is_a_live_writer_to_wait_for_not_to_delete() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("x.bin");
        let part = part_path(&path);
        std::fs::write(&part, b"in progress").unwrap();
        let (final_path, part_path) = (path.clone(), part.clone());
        let other_writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            let survived = part_path.exists();
            std::fs::write(&final_path, b"done").unwrap();
            std::fs::remove_file(&part_path).unwrap();
            survived
        });
        write_once(&path, || Ok(b"mine".to_vec())).unwrap();
        assert!(other_writer.join().unwrap(), "別人正在寫的 .part 不能被刪");
        assert_eq!(std::fs::read(&path).unwrap(), b"done");
    }

    #[test]
    fn a_blob_left_by_a_crash_before_the_change_was_recorded_is_adopted() {
        let (_tmp, mut store) = library();
        let bytes = png(&scene(400, 300, 1));
        let sha = Sha256::of(&bytes);
        let blob = store.blob_path(&sha, MediaKind::Png);
        std::fs::create_dir_all(blob.parent().unwrap()).unwrap();
        std::fs::write(&blob, &bytes).unwrap();
        assert!(matches!(
            add(&mut store, &bytes, file_source()).unwrap(),
            Added::New(_)
        ));
        assert!(store.thumb_path(&sha).is_file());
    }

    #[test]
    fn animated_gif_is_stored_byte_for_byte_with_a_first_frame_thumbnail() {
        let (_tmp, mut store) = library();
        let mut gif = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut gif);
            enc.set_repeat(Repeat::Infinite).unwrap();
            for seed in 0..3 {
                let frame = Frame::from_parts(
                    scene(480, 360, seed),
                    0,
                    0,
                    Delay::from_numer_denom_ms(100, 1),
                );
                enc.encode_frame(frame).unwrap();
            }
        }
        let Added::New(id) = add(&mut store, &gif, file_source()).unwrap() else {
            panic!("該是 New");
        };
        let meme = store.meme(id).unwrap().unwrap();
        assert_eq!(meme.facts.kind, MediaKind::Gif);
        assert_eq!((meme.facts.width, meme.facts.height), (480, 360));
        assert_eq!(meme.facts.bytes, gif.len() as u64);
        let stored = std::fs::read(store.blob_path(&meme.facts.sha256, MediaKind::Gif)).unwrap();
        assert_eq!(stored, gif, "原檔位元組原樣存");

        let thumb = std::fs::read(store.thumb_path(&meme.facts.sha256)).unwrap();
        assert_eq!(&thumb[..4], b"RIFF");
        assert_eq!(&thumb[8..12], b"WEBP");
        let decoded = image::load_from_memory_with_format(&thumb, ImageFormat::WebP).unwrap();
        assert_eq!(decoded.width().max(decoded.height()), THUMB_EDGE);
        let first = DynamicImage::ImageRgba8(scene(480, 360, 0)).thumbnail(THUMB_EDGE, THUMB_EDGE);
        let (a, b) = (decoded.to_rgba8(), first.to_rgba8());
        assert_eq!(a.dimensions(), b.dimensions());
        let off: u64 = a
            .pixels()
            .zip(b.pixels())
            .map(|(p, q)| {
                p.0.iter()
                    .zip(q.0)
                    .map(|(x, y)| u64::from(x.abs_diff(y)))
                    .sum::<u64>()
            })
            .sum();
        let mean = off as f64 / (a.width() * a.height() * 4) as f64;
        assert!(mean < 12.0, "縮圖該是第一格；跟第一格每個色版平均差 {mean}");
    }

    #[test]
    fn small_images_are_not_enlarged_and_stay_correct_kinds() {
        let (_tmp, mut store) = library();
        let img = scene(100, 60, 0);
        let Added::New(id) = add(&mut store, &png(&img), file_source()).unwrap() else {
            panic!("該是 New");
        };
        let meme = store.meme(id).unwrap().unwrap();
        assert_eq!((meme.facts.width, meme.facts.height), (100, 60));
        let thumb = std::fs::read(store.thumb_path(&meme.facts.sha256)).unwrap();
        let decoded = image::load_from_memory_with_format(&thumb, ImageFormat::WebP).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (100, 60));
    }

    #[test]
    fn dib_from_the_clipboard_becomes_the_same_picture_as_png() {
        // 3×2、24 位元、由下往上、每列補到 4 的倍數（9 → 12 位元組）。像素 BGR：
        let rows: [[[u8; 3]; 3]; 2] = [
            [[10, 20, 30], [40, 50, 60], [70, 80, 90]],
            [[200, 100, 50], [1, 2, 3], [255, 255, 255]],
        ];
        let mut dib = Vec::new();
        dib.extend_from_slice(&40u32.to_le_bytes());
        dib.extend_from_slice(&3i32.to_le_bytes());
        dib.extend_from_slice(&2i32.to_le_bytes());
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&24u16.to_le_bytes());
        dib.extend_from_slice(&[0; 24]);
        for row in rows.iter().rev() {
            for bgr in row {
                dib.extend_from_slice(bgr);
            }
            dib.extend_from_slice(&[0; 3]);
        }
        let png_bytes = dib_to_png(&dib).unwrap();
        let img = image::load_from_memory_with_format(&png_bytes, ImageFormat::Png)
            .unwrap()
            .to_rgba8();
        assert_eq!(img.dimensions(), (3, 2));
        for (y, row) in rows.iter().enumerate() {
            for (x, bgr) in row.iter().enumerate() {
                let p = img.get_pixel(x as u32, y as u32).0;
                assert_eq!(p, [bgr[2], bgr[1], bgr[0], 255], "({x},{y})");
            }
        }
        let (_tmp, mut store) = library();
        assert!(matches!(
            add(&mut store, &png_bytes, Source::Clipboard).unwrap(),
            Added::New(_)
        ));
    }

    #[test]
    fn truncated_or_headerless_dib_is_a_decode_error() {
        assert!(matches!(dib_to_png(&[]), Err(IngestError::Decode(_))));
        assert!(matches!(
            dib_to_png(&[1, 2, 3, 4]),
            Err(IngestError::Decode(_))
        ));
        let mut short = Vec::new();
        short.extend_from_slice(&40u32.to_le_bytes());
        short.extend_from_slice(&[0; 36]);
        assert!(matches!(dib_to_png(&short), Err(IngestError::Decode(_))));
    }
}
