//! 配對 QR 碼畫成點陣圖（qrcodegen，MIT，純 Rust、沒有相依）。四周留 4 格靜區，手機相機才找得到邊。

use eframe::egui::{Color32, ColorImage};
use qrcodegen::{QrCode, QrCodeEcc};

pub const QUIET: usize = 4;

/// 每格 `scale` 像素的黑白方塊圖。內容太長（超過 QR 第 40 版的容量）回錯誤。
pub fn image(text: &str, scale: usize) -> Result<ColorImage, String> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium)
        .map_err(|_| "配對內容太長，放不進 QR 碼".to_string())?;
    let n = code.size() as usize;
    let side = (n + 2 * QUIET) * scale;
    let mut pixels = vec![Color32::WHITE; side * side];
    for y in 0..n {
        for x in 0..n {
            if code.get_module(x as i32, y as i32) {
                for dy in 0..scale {
                    let row = (y + QUIET) * scale + dy;
                    let start = row * side + (x + QUIET) * scale;
                    pixels[start..start + scale].fill(Color32::BLACK);
                }
            }
        }
    }
    Ok(ColorImage::new([side, side], pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dark(img: &ColorImage, x: usize, y: usize) -> bool {
        img.pixels[y * img.size[0] + x] == Color32::BLACK
    }

    #[test]
    fn the_image_has_a_quiet_zone_and_finder_patterns() {
        let img = image("memelib:1:eyJ2IjoxfQ", 3).unwrap();
        let side = img.size[0];
        assert_eq!(img.size, [side, side]);
        assert_eq!(side % 3, 0);
        let n = side / 3 - 2 * QUIET;
        assert!(
            n >= 21 && (n - 21).is_multiple_of(4),
            "QR 的邊長是 21 + 4k 格：{n}"
        );
        for i in 0..side {
            assert!(!dark(&img, i, 0) && !dark(&img, 0, i), "靜區是白的");
        }
        let at = |mx: usize, my: usize| dark(&img, (mx + QUIET) * 3 + 1, (my + QUIET) * 3 + 1);
        for (cx, cy) in [(0, 0), (n - 7, 0), (0, n - 7)] {
            assert!(at(cx, cy) && at(cx + 6, cy + 6), "定位圖案的外框是黑的");
            assert!(!at(cx + 1, cy + 1), "定位圖案的第二圈是白的");
            assert!(at(cx + 3, cy + 3), "定位圖案的中心是黑的");
        }
    }

    #[test]
    fn longer_payloads_get_bigger_codes_and_the_same_text_draws_the_same_picture() {
        let short = image("memelib:1:abc", 1).unwrap();
        let long = image(&format!("memelib:1:{}", "x".repeat(600)), 1).unwrap();
        assert!(long.size[0] > short.size[0]);
        assert_eq!(image("memelib:1:abc", 1).unwrap(), short);
        assert!(image(&"x".repeat(5000), 1).is_err());
    }
}
