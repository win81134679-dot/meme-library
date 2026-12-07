//! 剪貼簿：複製一張圖出去（`copy_meme`、編輯器的 `copy_rgba`、`copy_animation`）、Ctrl+V 把剪貼簿的圖收進來（`read_image`）。
//!
//! 複製一律一次放三種格式（`clipboard_out`）：`CF_DIBV5`、`PNG`，有檔案可指時再加 `CF_HDROP`（動態 GIF 只有這條路會動）。

use std::path::{Path, PathBuf};

use meme_core::model::{MediaKind, MemeId, Op, Time};
use meme_core::store::Store;

use crate::clipboard_out::{self, Sink};

pub struct Copied {
    /// 給 snackbar 用的稱呼。
    pub title: String,
    /// 放進剪貼簿的格式（截圖、量測時印出來對照）。
    pub formats: Vec<&'static str>,
    /// `CF_HDROP` 指的檔。
    pub file: Option<PathBuf>,
}

/// 把這張圖放進剪貼簿並記一筆 `Used`。`attach`（設定「複製時同時附上檔案」）時另放 `CF_HDROP`，
/// 指向 `<庫>\clipboard\<標題>.<副檔名>`；副本寫不出來（例如同名的檔正被別的程式開著）就退回指庫裡的原檔。
pub fn copy_meme(
    store: &mut Store,
    id: MemeId,
    sink: Sink,
    attach: bool,
) -> Result<Copied, String> {
    let meme = store
        .meme(id)
        .map_err(|e| e.to_string())?
        .ok_or("庫裡沒有這張圖")?;
    let path = store.blob_path(&meme.facts.sha256, meme.facts.kind);
    let bytes = std::fs::read(&path).map_err(|e| format!("原圖打不開：{e}"))?;
    let file = attach.then(|| {
        named_copy(
            &store.dir().join(ANIMATION_DIR),
            &bytes,
            &file_name(&title_of(&meme), meme.facts.kind),
        )
        .unwrap_or_else(|_| path.clone())
    });
    let payload = clipboard_out::pack(&bytes, meme.facts.kind, file.as_deref())?;
    clipboard_out::write(&payload, sink)?;
    store
        .record(
            Op::Used {
                id,
                at: Time::now(),
            },
            Time::now(),
        )
        .map_err(|e| e.to_string())?;
    Ok(Copied {
        title: title_of(&meme),
        formats: payload.formats(),
        file,
    })
}

/// 編輯器畫好的靜態圖：`CF_DIBV5`＋`PNG`，沒有檔案那條。
pub fn copy_rgba(img: &image::RgbaImage, sink: Sink) -> Result<(), String> {
    clipboard_out::write(&clipboard_out::pack_rgba(img)?, sink)
}

/// 複製出去的檔（`CF_HDROP` 指的）放在庫資料夾底下這裡（不放 Temp）：編輯器的動圖固定一個檔名、每次蓋掉；
/// 圖牆複製的以標題命名、同名蓋掉，放超過 `KEEP_COPIES` 的舊副本在下一次複製時清掉。
pub const ANIMATION_DIR: &str = "clipboard";
const ANIMATION_FILE: &str = "編輯器複製.gif";
/// 剛貼出去的檔，聊天 App 可能還在讀（上傳中）；比這新的舊副本先不刪。
const KEEP_COPIES: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// 圖的標題變成檔名：去掉 Windows 不收的字元與結尾的點、空白，保留字（CON、NUL…）後面加底線，沒字就叫「梗圖」。
pub fn file_name(title: &str, kind: MediaKind) -> String {
    let cleaned: String = title
        .chars()
        .filter(|c| !c.is_control() && !r#"<>:"/\|?*…"#.contains(*c))
        .collect();
    let mut stem = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    if stem.is_empty() || stem == "這張圖" {
        stem = "梗圖".into();
    }
    let upper = stem.to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && upper.as_bytes()[3].is_ascii_digit());
    if reserved {
        stem.push('_');
    }
    format!("{stem}.{}", kind.ext())
}

/// 在 `dir` 寫一份 `name` 的副本（先寫暫存檔再改名，蓋掉同名的），再清掉放太久的其他副本。
fn named_copy(dir: &Path, bytes: &[u8], name: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("開不了 {}：{e}", dir.display()))?;
    let path = dir.join(name);
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    std::fs::write(&part, bytes).map_err(|e| format!("副本寫不下來：{e}"))?;
    if let Err(e) = std::fs::rename(&part, &path) {
        let _ = std::fs::remove_file(&part);
        return Err(format!("副本寫不下來：{e}"));
    }
    let now = std::time::SystemTime::now();
    let entries: Vec<(String, std::time::Duration)> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| {
                let e = e.ok()?;
                let age = now
                    .duration_since(e.metadata().ok()?.modified().ok()?)
                    .ok()?;
                Some((e.file_name().to_string_lossy().into_owned(), age))
            })
            .collect()
        })
        .unwrap_or_default();
    for stale in stale_copies(&entries, name) {
        let _ = std::fs::remove_file(dir.join(stale));
    }
    Ok(path)
}

/// 該清的舊副本：剛寫的那個不動，其他放超過 `KEEP_COPIES` 的都清（含沒改名成功留下的 `.part`）。
pub fn stale_copies(entries: &[(String, std::time::Duration)], keep: &str) -> Vec<String> {
    entries
        .iter()
        .filter(|(n, age)| n != keep && *age > KEEP_COPIES)
        .map(|(n, _)| n.clone())
        .collect()
}

/// 多選的「匯出到資料夾」：原圖照標題命名複製到 `dest`；同名的加「 (2)」…，不蓋掉資料夾裡原本的檔。
pub fn export(store: &Store, ids: &[MemeId], dest: &Path) -> Result<usize, String> {
    let mut n = 0;
    for &id in ids {
        let meme = store
            .meme(id)
            .map_err(|e| e.to_string())?
            .ok_or("庫裡沒有這張圖")?;
        let name = file_name(&title_of(&meme), meme.facts.kind);
        let (stem, ext) = name.rsplit_once('.').unwrap_or((&name, ""));
        let target = (1..)
            .map(|k| {
                if k == 1 {
                    dest.join(&name)
                } else {
                    dest.join(format!("{stem} ({k}).{ext}"))
                }
            })
            .find(|p| !p.exists())
            .expect("總有一個編號沒用過");
        std::fs::copy(
            store.blob_path(&meme.facts.sha256, meme.facts.kind),
            &target,
        )
        .map_err(|e| format!("{} 匯出不了：{e}", target.display()))?;
        n += 1;
    }
    Ok(n)
}

/// 編輯器畫好的動圖：GIF 先寫進 `<庫>\clipboard\`，三種格式都放（`CF_HDROP` 指向那個檔），Discord 才貼得成動圖。
/// 回傳寫出的檔。
pub fn copy_animation(library: &Path, gif: &[u8], sink: Sink) -> Result<PathBuf, String> {
    let dir = library.join(ANIMATION_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| format!("開不了 {}：{e}", dir.display()))?;
    let path = dir.join(ANIMATION_FILE);
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    std::fs::write(&part, gif).map_err(|e| format!("動圖寫不下來：{e}"))?;
    std::fs::rename(&part, &path).map_err(|e| format!("動圖寫不下來：{e}"))?;
    clipboard_out::write(
        &clipboard_out::pack(gif, MediaKind::Gif, Some(&path))?,
        sink,
    )?;
    Ok(path)
}

/// 圖的稱呼：OCR 的字（最多 16 字），沒有字就用備註，都沒有就是「這張圖」。
pub fn title_of(meme: &meme_core::model::Meme) -> String {
    let text = meme.ocr.plain().replace('\n', " ");
    let text = if text.trim().is_empty() {
        meme.note.clone()
    } else {
        text
    };
    let text = text.trim();
    if text.is_empty() {
        return "這張圖".into();
    }
    let mut out: String = text.chars().take(16).collect();
    if text.chars().count() > 16 {
        out.push('…');
    }
    out
}

/// 剪貼簿上的兩種圖：瀏覽器放的 `PNG`（保有透明度）優先，沒有才用 `CF_DIB`（截圖工具、小畫家）。
pub fn image_bytes(png: Option<Vec<u8>>, dib: Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    if let Some(png) = png.filter(|b| !b.is_empty()) {
        return Ok(png);
    }
    match dib {
        Some(dib) => meme_core::ingest::dib_to_png(&dib).map_err(|e| e.to_string()),
        None => Err("剪貼簿裡沒有圖片（要複製圖片本身，不是檔案）".into()),
    }
}

#[cfg(windows)]
pub fn read_image() -> Result<Vec<u8>, String> {
    use clipboard_win::formats::{CF_DIB, RawData};
    use clipboard_win::{Clipboard, get, is_format_avail, register_format};

    let _open = Clipboard::new_attempts(10).map_err(|e| format!("打不開剪貼簿：{e}"))?;
    let png = register_format("PNG")
        .filter(|f| is_format_avail(f.get()))
        .and_then(|f| get::<Vec<u8>, _>(RawData(f.get())).ok());
    let dib = if is_format_avail(CF_DIB) {
        get::<Vec<u8>, _>(RawData(CF_DIB)).ok()
    } else {
        None
    };
    image_bytes(png, dib)
}

#[cfg(not(windows))]
pub fn read_image() -> Result<Vec<u8>, String> {
    Err("剪貼簿匯入只支援 Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2×1、24 位元、由下往上的 BITMAPINFOHEADER DIB：左紅右藍。
    fn dib() -> Vec<u8> {
        let mut d = Vec::new();
        d.extend(40u32.to_le_bytes());
        d.extend(2i32.to_le_bytes());
        d.extend(1i32.to_le_bytes());
        d.extend(1u16.to_le_bytes());
        d.extend(24u16.to_le_bytes());
        d.extend([0u8; 24]);
        d.extend([0, 0, 255, 255, 0, 0, 0, 0]);
        d
    }

    #[test]
    fn png_wins_and_dib_is_converted_when_there_is_no_png() {
        assert_eq!(
            image_bytes(Some(vec![1, 2, 3]), Some(dib())).unwrap(),
            vec![1, 2, 3]
        );
        let png = image_bytes(None, Some(dib())).unwrap();
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(img.dimensions(), (2, 1));
        assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0, 255], "左邊是紅的");
        assert_eq!(img.get_pixel(1, 0).0, [0, 0, 255, 255], "右邊是藍的");
        assert!(image_bytes(Some(vec![]), None).is_err());
        assert!(image_bytes(None, None).is_err());
    }

    #[test]
    fn copying_a_meme_records_one_used_and_bad_pixels_are_refused() {
        let (_tmp, mut store, ids) = crate::catalog::tests::library(1);
        let before = store.meme(ids[0]).unwrap().unwrap().use_count;
        copy_meme(&mut store, ids[0], Sink::Discard, true).unwrap();
        assert_eq!(store.meme(ids[0]).unwrap().unwrap().use_count, before + 1);
        assert!(copy_meme(&mut store, MemeId::generate(), Sink::Discard, true).is_err());
        assert!(copy_rgba(&image::RgbaImage::new(2, 2), Sink::Discard).is_ok());
    }

    #[test]
    fn the_attached_file_is_named_after_the_picture_and_old_copies_are_cleaned() {
        let (_tmp, mut store, ids) = crate::catalog::tests::library(2);
        store
            .record(
                Op::SetNote {
                    id: ids[0],
                    note: "週五: 下班?".into(),
                },
                Time::now(),
            )
            .unwrap();
        let c = copy_meme(&mut store, ids[0], Sink::Discard, true).unwrap();
        assert_eq!(c.formats, ["CF_DIBV5", "PNG", "CF_HDROP"]);
        let file = c.file.unwrap();
        assert_eq!(file, store.dir().join(ANIMATION_DIR).join("週五 下班.png"));
        let meme = store.meme(ids[0]).unwrap().unwrap();
        let blob = std::fs::read(store.blob_path(&meme.facts.sha256, meme.facts.kind)).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), blob, "副本跟原圖一樣");

        let other = copy_meme(&mut store, ids[1], Sink::Discard, true).unwrap();
        assert_eq!(
            other.file.unwrap().file_name().unwrap().to_string_lossy(),
            "梗圖.png",
            "沒字也沒備註的叫「梗圖」"
        );
        assert!(file.exists(), "剛貼出去的副本先留著（聊天 App 可能還在讀）");

        let off = copy_meme(&mut store, ids[0], Sink::Discard, false).unwrap();
        assert_eq!(off.formats, ["CF_DIBV5", "PNG"], "關掉附檔案");
        assert_eq!(off.file, None);
    }

    #[test]
    fn stale_copies_are_everything_old_except_the_one_just_written() {
        let min = |m: u64| std::time::Duration::from_secs(m * 60);
        let entries = vec![
            ("新的.png".to_string(), min(0)),
            ("剛剛那張.png".to_string(), min(3)),
            ("昨天的.gif".to_string(), min(60 * 24)),
            ("新的.png.part".to_string(), min(30)),
            ("同名舊的.png".to_string(), min(11)),
        ];
        assert_eq!(
            stale_copies(&entries, "同名舊的.png"),
            vec!["昨天的.gif".to_string(), "新的.png.part".to_string()]
        );
    }

    #[test]
    fn file_names_are_safe_on_windows() {
        assert_eq!(file_name("週五: 下班?", MediaKind::Png), "週五 下班.png");
        assert_eq!(
            file_name("距離下班還有七小時又五十八分又三…", MediaKind::Gif),
            "距離下班還有七小時又五十八分又三.gif"
        );
        assert_eq!(file_name("這張圖", MediaKind::Jpeg), "梗圖.jpg");
        assert_eq!(file_name("  ...  ", MediaKind::Webp), "梗圖.webp");
        assert_eq!(file_name("con", MediaKind::Png), "con_.png");
        assert_eq!(file_name("COM3", MediaKind::Png), "COM3_.png");
        assert_eq!(file_name("COMET", MediaKind::Png), "COMET.png");
        assert_eq!(file_name("a/b\\c|d", MediaKind::Png), "abcd.png");
    }

    #[test]
    fn export_copies_originals_by_title_without_overwriting() {
        let (_tmp, store, ids) = crate::catalog::tests::library(2);
        let dest = tempfile::tempdir().unwrap();
        std::fs::write(dest.path().join("梗圖.png"), b"keep me").unwrap();
        assert_eq!(export(&store, &ids, dest.path()).unwrap(), 2);
        assert_eq!(
            std::fs::read(dest.path().join("梗圖.png")).unwrap(),
            b"keep me",
            "原本的檔不被蓋掉"
        );
        assert!(dest.path().join("梗圖 (2).png").is_file());
        assert!(dest.path().join("梗圖 (3).png").is_file());
    }

    #[test]
    fn an_edited_animation_is_written_under_the_library_and_overwritten_next_time() {
        let tmp = tempfile::tempdir().unwrap();
        let gif = |c: [u8; 4]| {
            let mut out = Vec::new();
            let mut enc = image::codecs::gif::GifEncoder::new(&mut out);
            enc.encode_frames(
                [c, [0, 0, 0, 255]]
                    .map(|c| image::Frame::new(image::RgbaImage::from_pixel(2, 2, image::Rgba(c)))),
            )
            .unwrap();
            drop(enc);
            out
        };
        let (a, b) = (gif([255, 0, 0, 255]), gif([0, 255, 0, 255]));
        let p = copy_animation(tmp.path(), &a, Sink::Discard).unwrap();
        assert_eq!(p.parent().unwrap(), tmp.path().join(ANIMATION_DIR));
        assert_eq!(std::fs::read(&p).unwrap(), a);
        let p2 = copy_animation(tmp.path(), &b, Sink::Discard).unwrap();
        assert_eq!(p2, p, "同一個檔名");
        assert_eq!(std::fs::read(&p).unwrap(), b, "蓋掉上一次的");
        assert_eq!(std::fs::read_dir(p.parent().unwrap()).unwrap().count(), 1);
        assert!(copy_animation(tmp.path(), b"not a gif", Sink::Discard).is_err());
    }

    #[test]
    fn titles_prefer_the_picture_text_then_the_note() {
        let (_tmp, mut store, ids) = crate::catalog::tests::library(1);
        let meme = store.meme(ids[0]).unwrap().unwrap();
        assert_eq!(title_of(&meme), "這張圖");
        store
            .record(
                Op::SetNote {
                    id: ids[0],
                    note: "週五專用".into(),
                },
                Time::now(),
            )
            .unwrap();
        assert_eq!(title_of(&store.meme(ids[0]).unwrap().unwrap()), "週五專用");
        let ocr = meme_core::model::OcrText::from_lines(vec![meme_core::model::OcrLine {
            text: "距離下班還有七小時又五十八分又三秒".into(),
            rect: meme_core::model::OcrRect {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
        }]);
        store.set_ocr(ids[0], &ocr).unwrap();
        assert_eq!(
            title_of(&store.meme(ids[0]).unwrap().unwrap()),
            "距離下班還有七小時又五十八分又三…"
        );
    }
}
