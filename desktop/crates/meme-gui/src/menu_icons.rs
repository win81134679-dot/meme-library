//! 系統匣右鍵選單每一列左邊的小圖示（草圖桌面-09）。Win32 選單只收點陣圖，所以這裡用 tiny-skia 照 `icons.rs`
//! 同一套 24 格線條畫成 32 位元、預乘透明度、BGRA 的像素，`tray.rs` 再包成 DIB 交給選單。

use tiny_skia::{LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuIcon {
    /// 快速面板：放大鏡。
    Search,
    /// 把剪貼簿的圖收進來：往下收進托盤。
    Import,
    /// 開啟梗圖庫：四格。
    Grid,
    /// 立即同步：繞一圈的箭頭。
    Sync,
    /// 暫停同步：兩條直線。
    Pause,
    /// 繼續同步：三角形。
    Play,
    /// 檢查更新：圓圈裡往上的箭頭。
    Update,
    /// 結束：叉。
    Quit,
}

/// `size`×`size` 的 BGRA（預乘）像素，由上往下。`rgb` 是線條顏色（選單文字色）。
pub fn pixels(icon: MenuIcon, size: u32, rgb: [u8; 3]) -> Vec<u8> {
    let Some(mut pm) = Pixmap::new(size, size) else {
        return Vec::new();
    };
    let s = size as f32 / 24.0;
    let mut pb = PathBuilder::new();
    let line = |pb: &mut PathBuilder, pts: &[(f32, f32)]| {
        if let Some((&(x, y), rest)) = pts.split_first() {
            pb.move_to(x, y);
            for &(x, y) in rest {
                pb.line_to(x, y);
            }
        }
    };
    match icon {
        MenuIcon::Search => {
            pb.push_circle(10.5, 10.5, 6.0);
            line(&mut pb, &[(15.0, 15.0), (20.0, 20.0)]);
        }
        MenuIcon::Import => {
            line(&mut pb, &[(12.0, 3.5), (12.0, 14.5)]);
            line(&mut pb, &[(7.5, 10.0), (12.0, 14.5), (16.5, 10.0)]);
            line(
                &mut pb,
                &[(4.0, 15.0), (4.0, 20.0), (20.0, 20.0), (20.0, 15.0)],
            );
        }
        MenuIcon::Grid => {
            for (x, y) in [(4.0, 4.0), (13.5, 4.0), (4.0, 13.5), (13.5, 13.5)] {
                if let Some(r) = tiny_skia::Rect::from_xywh(x, y, 6.5, 6.5) {
                    pb.push_rect(r);
                }
            }
        }
        MenuIcon::Sync => {
            let (cx, cy, r) = (12.0, 12.0, 7.5);
            let steps = 24;
            let (a0, a1) = (-0.35f32, std::f32::consts::TAU * 0.8);
            let pts: Vec<(f32, f32)> = (0..=steps)
                .map(|k| {
                    let a = a0 + (a1 - a0) * k as f32 / steps as f32;
                    (cx + r * a.cos(), cy + r * a.sin())
                })
                .collect();
            line(&mut pb, &pts);
            let end = pts[pts.len() - 1];
            line(
                &mut pb,
                &[(end.0 - 4.0, end.1 - 0.5), end, (end.0 + 0.5, end.1 + 4.0)],
            );
        }
        MenuIcon::Pause => {
            line(&mut pb, &[(8.5, 5.0), (8.5, 19.0)]);
            line(&mut pb, &[(15.5, 5.0), (15.5, 19.0)]);
        }
        MenuIcon::Play => {
            line(
                &mut pb,
                &[(8.0, 5.0), (19.0, 12.0), (8.0, 19.0), (8.0, 5.0)],
            );
        }
        MenuIcon::Update => {
            pb.push_circle(12.0, 12.0, 8.5);
            line(&mut pb, &[(12.0, 16.5), (12.0, 7.5)]);
            line(&mut pb, &[(8.5, 11.0), (12.0, 7.5), (15.5, 11.0)]);
        }
        MenuIcon::Quit => {
            line(&mut pb, &[(6.0, 6.0), (18.0, 18.0)]);
            line(&mut pb, &[(18.0, 6.0), (6.0, 18.0)]);
        }
    }
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(rgb[0], rgb[1], rgb[2], 255);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: 1.9,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pm.stroke_path(&path, &paint, &stroke, Transform::from_scale(s, s), None);
    }
    let (px, _) = pm.data().as_chunks::<4>();
    px.iter().flat_map(|&[r, g, b, a]| [b, g, r, a]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(px: &[u8], size: u32, x: u32, y: u32) -> u8 {
        px[((y * size + x) * 4 + 3) as usize]
    }

    #[test]
    fn icons_are_premultiplied_bgra_with_strokes_where_drawn() {
        let size = 24;
        let pause = pixels(MenuIcon::Pause, size, [0x20, 0x40, 0x60]);
        assert_eq!(pause.len(), (size * size * 4) as usize);
        assert!(alpha(&pause, size, 8, 12) > 200, "左邊那條有畫");
        assert!(alpha(&pause, size, 15, 12) > 200, "右邊那條有畫");
        assert_eq!(alpha(&pause, size, 12, 12), 0, "中間是透明的");
        assert_eq!(alpha(&pause, size, 0, 0), 0, "角落是透明的");
        let i = ((12 * size + 8) * 4) as usize;
        assert_eq!(
            &pause[i..i + 3],
            &[0x60, 0x40, 0x20],
            "BGRA 順序（不透明處預乘後等於原色）"
        );
        for icon in [
            MenuIcon::Search,
            MenuIcon::Import,
            MenuIcon::Grid,
            MenuIcon::Sync,
            MenuIcon::Play,
            MenuIcon::Update,
            MenuIcon::Quit,
        ] {
            let px = pixels(icon, 20, [0, 0, 0]);
            let (px, _) = px.as_chunks::<4>();
            assert!(px.iter().any(|p| p[3] > 0), "{icon:?} 有畫出東西");
            assert!(
                px.iter()
                    .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3])
            );
        }
    }
}
