//! 複製到剪貼簿：一次放三種格式，讓不同 App 各取所需。
//!
//! - `CF_DIBV5`（含透明度）：LINE、Teams、Office 貼圖片走這條；Windows 會從它自動合成 `CF_DIB`、`CF_BITMAP`。
//! - `PNG` 註冊格式：Discord、瀏覽器優先讀它，透明度不會掉。
//! - `CF_HDROP`：指向 `<庫>\clipboard\` 裡以圖的標題命名的副本（`clip.rs`）；接受檔案的 App 收到的是原檔內容，
//!   附件名是標題而不是 sha256；動態 GIF 只有這條路會動。設定關掉「附上檔案」時不放。
//!
//! 打包是純函式（`pack`、`dibv5`、`dropfiles`），寫進剪貼簿只在 `write`；測試與截圖用 `Sink::Discard`，不碰使用者的剪貼簿。

use std::path::Path;
use std::sync::atomic::{AtomicIsize, Ordering};

use image::RgbaImage;
use meme_core::model::MediaKind;

pub const DIBV5_HEADER: usize = 124;
const BI_BITFIELDS: u32 = 3;
const LCS_SRGB: u32 = 0x7352_4742;
const LCS_GM_IMAGES: u32 = 4;
/// 72 DPI；貼進 Office 時決定預設的顯示大小。
const PELS_PER_METER: i32 = 2835;
const DROPFILES_HEADER: u32 = 20;

/// 這次複製要真的寫進剪貼簿，還是打包完就丟掉（截圖、量測、測試）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sink {
    System,
    Discard,
}

/// 三種格式各自的位元組，照 `SetClipboardData` 要的樣子排好。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    pub dibv5: Vec<u8>,
    pub png: Vec<u8>,
    /// 沒有檔案可指（編輯器剛算繪的圖）時是 `None`。
    pub hdrop: Option<Vec<u8>>,
}

impl Payload {
    /// 剪貼簿上會出現的格式名稱，照寫入順序。
    pub fn formats(&self) -> Vec<&'static str> {
        let mut f = vec!["CF_DIBV5", "PNG"];
        if self.hdrop.is_some() {
            f.push("CF_HDROP");
        }
        f
    }
}

/// 庫裡一張圖的三格式：`bytes` 是圖檔的內容，`file` 是 `CF_HDROP` 要指的檔（`None` 就只放兩種）。
/// PNG 原檔直接當 `PNG` 格式（不重新壓縮）；其他格式（含 GIF 的第一格）解碼後壓成 PNG。
pub fn pack(bytes: &[u8], kind: MediaKind, file: Option<&Path>) -> Result<Payload, String> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| format!("原圖打不開：{e}"))?
        .into_rgba8();
    let png = if kind == MediaKind::Png {
        bytes.to_vec()
    } else {
        encode_png(&img)?
    };
    Ok(Payload {
        dibv5: dibv5(&img),
        png,
        hdrop: file.map(|f| dropfiles(&[f])),
    })
}

/// 沒有檔案的圖（編輯器算繪的結果）：只有 `CF_DIBV5` 與 `PNG`。
pub fn pack_rgba(img: &RgbaImage) -> Result<Payload, String> {
    Ok(Payload {
        dibv5: dibv5(img),
        png: encode_png(img)?,
        hdrop: None,
    })
}

fn encode_png(img: &RgbaImage) -> Result<Vec<u8>, String> {
    use image::ImageEncoder;
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let mut out = Vec::new();
    PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive)
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| format!("壓不成 PNG：{e}"))?;
    Ok(out)
}

/// `BITMAPV5HEADER`（124 位元組、32 位元、`BI_BITFIELDS`、sRGB）＋由下往上的 BGRA 像素，透明度不預乘。
/// 完全透明的像素把顏色設成白色：不看透明度的 App 會畫出白底而不是黑底，看透明度的照樣是透明。
pub fn dibv5(img: &RgbaImage) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let pixels = w as usize * h as usize * 4;
    let mut d = Vec::with_capacity(DIBV5_HEADER + pixels);
    d.extend((DIBV5_HEADER as u32).to_le_bytes());
    d.extend((w as i32).to_le_bytes());
    d.extend((h as i32).to_le_bytes());
    d.extend(1u16.to_le_bytes());
    d.extend(32u16.to_le_bytes());
    d.extend(BI_BITFIELDS.to_le_bytes());
    d.extend((pixels as u32).to_le_bytes());
    d.extend(PELS_PER_METER.to_le_bytes());
    d.extend(PELS_PER_METER.to_le_bytes());
    d.extend(0u32.to_le_bytes());
    d.extend(0u32.to_le_bytes());
    d.extend(0x00FF_0000u32.to_le_bytes());
    d.extend(0x0000_FF00u32.to_le_bytes());
    d.extend(0x0000_00FFu32.to_le_bytes());
    d.extend(0xFF00_0000u32.to_le_bytes());
    d.extend(LCS_SRGB.to_le_bytes());
    d.extend([0u8; 36 + 12]);
    d.extend(LCS_GM_IMAGES.to_le_bytes());
    d.extend([0u8; 12]);
    debug_assert_eq!(d.len(), DIBV5_HEADER);
    for row in img.rows().rev() {
        for px in row {
            let [r, g, b, a] = px.0;
            if a == 0 {
                d.extend([255, 255, 255, 0]);
            } else {
                d.extend([b, g, r, a]);
            }
        }
    }
    d
}

/// `DROPFILES`（20 位元組，`fWide`＝1）＋每個路徑的 UTF-16 與結尾的 0，最後再一個 0 收尾。
pub fn dropfiles(paths: &[&Path]) -> Vec<u8> {
    let mut d = Vec::new();
    d.extend(DROPFILES_HEADER.to_le_bytes());
    d.extend(0i32.to_le_bytes());
    d.extend(0i32.to_le_bytes());
    d.extend(0u32.to_le_bytes());
    d.extend(1u32.to_le_bytes());
    for p in paths {
        for u in p.as_os_str().to_string_lossy().encode_utf16() {
            d.extend(u.to_le_bytes());
        }
        d.extend(0u16.to_le_bytes());
    }
    d.extend(0u16.to_le_bytes());
    d
}

/// 剪貼簿的擁有者視窗（系統匣那條執行緒的隱藏視窗）；沒有時用 0。
static OWNER: AtomicIsize = AtomicIsize::new(0);

pub fn set_owner(hwnd: isize) {
    OWNER.store(hwnd, Ordering::Relaxed);
}

/// 清空剪貼簿後一次放進三種格式。
#[cfg(windows)]
pub fn write(payload: &Payload, sink: Sink) -> Result<(), String> {
    use clipboard_win::formats::{CF_DIBV5, CF_HDROP};
    use clipboard_win::{Clipboard, raw, register_format};
    if sink == Sink::Discard {
        return Ok(());
    }
    let png = register_format("PNG").ok_or("登記不了 PNG 剪貼簿格式")?;
    let owner = OWNER.load(Ordering::Relaxed) as clipboard_win::types::HWND;
    let _open = Clipboard::new_attempts_for(owner, 10).map_err(|e| format!("打不開剪貼簿：{e}"))?;
    raw::empty().map_err(|e| format!("清不掉剪貼簿：{e}"))?;
    raw::set_without_clear(CF_DIBV5, &payload.dibv5).map_err(|e| format!("放不進圖片：{e}"))?;
    raw::set_without_clear(png.get(), &payload.png).map_err(|e| format!("放不進 PNG：{e}"))?;
    if let Some(h) = &payload.hdrop {
        raw::set_without_clear(CF_HDROP, h).map_err(|e| format!("放不進檔案：{e}"))?;
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn write(_payload: &Payload, sink: Sink) -> Result<(), String> {
    match sink {
        Sink::Discard => Ok(()),
        Sink::System => Err("複製圖片只支援 Windows".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u32_at(d: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(d[at..at + 4].try_into().unwrap())
    }

    fn i32_at(d: &[u8], at: usize) -> i32 {
        i32::from_le_bytes(d[at..at + 4].try_into().unwrap())
    }

    /// 2×2：上排 紅、半透明綠；下排 藍、全透明。
    fn sample() -> RgbaImage {
        RgbaImage::from_raw(
            2,
            2,
            vec![
                255, 0, 0, 255, 0, 255, 0, 128, //
                0, 0, 255, 255, 10, 20, 30, 0,
            ],
        )
        .unwrap()
    }

    #[test]
    fn dibv5_has_the_v5_header_and_bottom_up_bgra_with_alpha() {
        let d = dibv5(&sample());
        assert_eq!(d.len(), 124 + 2 * 2 * 4);
        assert_eq!(u32_at(&d, 0), 124, "bV5Size");
        assert_eq!(i32_at(&d, 4), 2, "寬");
        assert_eq!(i32_at(&d, 8), 2, "正的高度＝由下往上");
        assert_eq!(u16::from_le_bytes([d[14], d[15]]), 32, "32 位元");
        assert_eq!(u32_at(&d, 16), 3, "BI_BITFIELDS");
        assert_eq!(u32_at(&d, 20), 16, "像素位元組數");
        assert_eq!(
            [
                u32_at(&d, 40),
                u32_at(&d, 44),
                u32_at(&d, 48),
                u32_at(&d, 52)
            ],
            [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000],
            "RGBA 遮罩"
        );
        assert_eq!(&d[56..60], b"BGRs", "LCS_sRGB 的位元組順序");
        assert_eq!(u32_at(&d, 108), 4, "LCS_GM_IMAGES");
        let px = &d[124..];
        assert_eq!(&px[0..4], [255, 0, 0, 255], "第一列是最下排：藍");
        assert_eq!(
            &px[4..8],
            [255, 255, 255, 0],
            "全透明的像素顏色換成白、透明度留 0"
        );
        assert_eq!(&px[8..12], [0, 0, 255, 255], "上排的紅放在後面");
        assert_eq!(&px[12..16], [0, 255, 0, 128], "半透明照原樣，不預乘");
    }

    #[test]
    fn dropfiles_is_a_wide_double_null_terminated_list() {
        let d = dropfiles(&[Path::new(r"C:\庫\blobs\ab.gif"), Path::new(r"D:\x.png")]);
        assert_eq!(u32_at(&d, 0), 20, "pFiles 指到標頭之後");
        assert_eq!(u32_at(&d, 16), 1, "fWide");
        let wide: Vec<u16> = d[20..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        let text = String::from_utf16(&wide).unwrap();
        assert_eq!(text, "C:\\庫\\blobs\\ab.gif\0D:\\x.png\0\0");
    }

    fn png_bytes(img: &RgbaImage) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn a_png_keeps_its_original_bytes_and_points_at_the_file() {
        let bytes = png_bytes(&sample());
        let path = Path::new(r"C:\庫\blobs\ab.png");
        let p = pack(&bytes, MediaKind::Png, Some(path)).unwrap();
        assert_eq!(p.png, bytes, "PNG 原檔不重新壓縮");
        assert_eq!(p.dibv5, dibv5(&sample()));
        assert_eq!(p.hdrop, Some(dropfiles(&[path])));
        assert_eq!(p.formats(), ["CF_DIBV5", "PNG", "CF_HDROP"]);
        let without = pack(&bytes, MediaKind::Png, None).unwrap();
        assert_eq!(
            without.formats(),
            ["CF_DIBV5", "PNG"],
            "關掉附檔案就不放 CF_HDROP"
        );
    }

    #[test]
    fn a_gif_gets_its_first_frame_as_pictures_and_the_file_for_motion() {
        let mut gif = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new(&mut gif);
            let frames = [[255u8, 0, 0, 255], [0, 0, 255, 255]]
                .map(|c| image::Frame::new(RgbaImage::from_pixel(3, 2, image::Rgba(c))));
            enc.encode_frames(frames).unwrap();
        }
        let path = Path::new(r"C:\庫\blobs\cd.gif");
        let p = pack(&gif, MediaKind::Gif, Some(path)).unwrap();
        assert_eq!(p.formats(), ["CF_DIBV5", "PNG", "CF_HDROP"]);
        let first = image::load_from_memory(&p.png).unwrap().to_rgba8();
        assert_eq!(first.dimensions(), (3, 2));
        assert_eq!(first.get_pixel(0, 0).0, [255, 0, 0, 255], "PNG 是第一格");
        assert_eq!(i32_at(&p.dibv5, 4), 3);
        assert_eq!(p.hdrop, Some(dropfiles(&[path])), "檔案那條指向 GIF 原檔");
    }

    #[test]
    fn rendered_pictures_have_no_file_and_broken_bytes_are_an_error() {
        let p = pack_rgba(&sample()).unwrap();
        assert_eq!(p.formats(), ["CF_DIBV5", "PNG"]);
        let back = image::load_from_memory(&p.png).unwrap().to_rgba8();
        assert_eq!(back, sample(), "PNG 來回不失真");
        assert!(pack(b"not a picture", MediaKind::Png, Some(Path::new("x.png"))).is_err());
    }

    #[test]
    fn discard_never_touches_the_clipboard() {
        let p = pack_rgba(&sample()).unwrap();
        assert_eq!(write(&p, Sink::Discard), Ok(()));
    }
}
