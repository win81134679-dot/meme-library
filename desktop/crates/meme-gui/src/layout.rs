//! 圖牆的等高列排版：每一列裡的圖同高、依比例排到剛好填滿寬度；最後一列不拉伸。純函式，不碰 egui 的狀態。

use std::ops::Range;

use eframe::egui::{Rect, pos2, vec2};

/// 太窄或太寬的圖排版時當成這個比例，畫的時候在格子裡等比縮放（兩側或上下留底色），
/// 免得一張長條圖把整列壓成十幾 px 高、或一張直條圖細到看不見。
pub const MIN_ASPECT: f32 = 0.5;
pub const MAX_ASPECT: f32 = 4.0;
/// 一列拉高超過目標高度這個倍數時，寧可把下一張也擠進來、讓列變矮。
const MAX_STRETCH: f32 = 1.4;

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub y: f32,
    pub height: f32,
    pub items: Range<usize>,
    /// 排滿寬度的列；只有最後一列可能沒排滿。
    pub full: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    pub rows: Vec<Row>,
    /// 跟輸入同順序，座標相對於圖牆左上角。
    pub cells: Vec<Rect>,
    pub height: f32,
}

pub fn clamp_aspect(width: u32, height: u32) -> f32 {
    if width == 0 || height == 0 {
        return 1.0;
    }
    (width as f32 / height as f32).clamp(MIN_ASPECT, MAX_ASPECT)
}

/// `aspects` 是寬除以高（已經 `clamp_aspect` 過）。`width` 是可用寬度，`row_height` 是目標列高。
pub fn justify(aspects: &[f32], width: f32, row_height: f32, gap: f32) -> Layout {
    let width = width.max(1.0);
    let mut rows: Vec<Row> = Vec::new();
    let mut start = 0;
    let mut sum = 0.0f32;
    let fit = |sum: f32, n: usize| (width - gap * (n.saturating_sub(1)) as f32) / sum;
    let mut i = 0;
    while i < aspects.len() {
        let a = aspects[i];
        let n_with = i - start + 1;
        let natural = (sum + a) * row_height + gap * (n_with - 1) as f32;
        if natural < width {
            sum += a;
            i += 1;
            continue;
        }
        let h_with = fit(sum + a, n_with);
        let take_it = if i == start {
            true
        } else {
            let h_without = fit(sum, n_with - 1);
            h_without > row_height * MAX_STRETCH
                || (h_with / row_height).ln().abs() <= (h_without / row_height).ln().abs()
        };
        let (end, h) = if take_it {
            (i + 1, h_with)
        } else {
            (i, fit(sum, n_with - 1))
        };
        rows.push(Row {
            y: 0.0,
            height: h,
            items: start..end,
            full: true,
        });
        start = end;
        sum = 0.0;
        i = end;
    }
    if start < aspects.len() {
        rows.push(Row {
            y: 0.0,
            height: row_height,
            items: start..aspects.len(),
            full: false,
        });
    }

    let mut cells = Vec::with_capacity(aspects.len());
    let mut y = 0.0;
    for row in &mut rows {
        row.y = y;
        let mut x = 0.0;
        let last = row.items.end - 1;
        for k in row.items.clone() {
            let mut w = aspects[k] * row.height;
            if row.full && k == last {
                // 浮點誤差累積到最後一張，讓整列右緣剛好貼齊。
                w = width - x;
            }
            cells.push(Rect::from_min_size(
                pos2(x, y),
                vec2(w.max(0.0), row.height),
            ));
            x += w + gap;
        }
        y += row.height + gap;
    }
    let height = if rows.is_empty() { 0.0 } else { y - gap };
    Layout {
        rows,
        cells,
        height,
    }
}

/// 跟 `[top, bottom)` 重疊的列，再往前後各多 `extra` 列（預先載縮圖用）。
pub fn rows_between(rows: &[Row], top: f32, bottom: f32, extra: usize) -> Range<usize> {
    let first = rows.partition_point(|r| r.y + r.height < top);
    let last = rows.partition_point(|r| r.y < bottom);
    first.saturating_sub(extra)..(last + extra).min(rows.len())
}

/// 圖在格子裡等比縮放、置中後的位置（比例被 `clamp_aspect` 夾過的圖兩側或上下會留空）。
pub fn contain(cell: Rect, width: u32, height: u32) -> Rect {
    if width == 0 || height == 0 {
        return cell;
    }
    let scale = (cell.width() / width as f32).min(cell.height() / height as f32);
    Rect::from_center_size(
        cell.center(),
        vec2(width as f32 * scale, height as f32 * scale),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f32 = 1000.0;
    const H: f32 = 160.0;
    const G: f32 = 8.0;

    fn check(layout: &Layout, aspects: &[f32], width: f32) {
        assert_eq!(layout.cells.len(), aspects.len(), "每張圖都有一格");
        let mut covered = 0;
        for (r, row) in layout.rows.iter().enumerate() {
            assert_eq!(row.items.start, covered, "列跟列之間沒有漏掉或重複的圖");
            covered = row.items.end;
            for k in row.items.clone() {
                let c = layout.cells[k];
                assert!((c.height() - row.height).abs() < 0.01, "同一列的圖一樣高");
                assert!((c.top() - row.y).abs() < 0.01);
                assert!(c.left() >= -0.01, "沒有超出左緣");
                assert!(c.right() <= width + 0.01, "第 {k} 張超出可用寬度");
                if k > row.items.start {
                    let prev = layout.cells[k - 1];
                    assert!(c.left() >= prev.right() + G - 0.01, "同列的圖不重疊");
                }
            }
            let last = layout.cells[row.items.end - 1];
            if r + 1 < layout.rows.len() {
                assert!((last.right() - width).abs() < 0.01, "非最後一列填滿寬度");
                assert!(
                    layout.rows[r + 1].y >= row.y + row.height + G - 0.01,
                    "列不重疊"
                );
            }
        }
        assert_eq!(covered, aspects.len());
    }

    #[test]
    fn no_pictures_means_no_rows() {
        let l = justify(&[], W, H, G);
        assert!(l.rows.is_empty() && l.cells.is_empty());
        assert_eq!(l.height, 0.0);
    }

    #[test]
    fn one_picture_keeps_the_target_height_and_its_own_width() {
        let l = justify(&[1.5], W, H, G);
        check(&l, &[1.5], W);
        assert_eq!(l.rows.len(), 1);
        assert_eq!(
            l.cells[0],
            Rect::from_min_size(pos2(0.0, 0.0), vec2(240.0, 160.0))
        );
        assert_eq!(l.height, 160.0);
    }

    #[test]
    fn a_hundred_mixed_pictures_fill_rows_without_overflow() {
        let mut seed = 7u64;
        let aspects: Vec<f32> = (0..100)
            .map(|_| {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let (w, h) = (300 + (seed >> 33) % 1200, 300 + (seed >> 13) % 1200);
                clamp_aspect(w as u32, h as u32)
            })
            .collect();
        for width in [680.0 - 48.0, W, 1920.0] {
            let l = justify(&aspects, width, H, G);
            check(&l, &aspects, width);
            for row in &l.rows[..l.rows.len() - 1] {
                assert!(
                    row.height > H * 0.5 && row.height <= H * MAX_STRETCH + 0.01,
                    "列高 {} 離目標 {H} 不遠",
                    row.height
                );
            }
            assert_eq!(l.rows.last().unwrap().height, H, "最後一列不拉伸");
        }
    }

    #[test]
    fn extreme_wide_and_narrow_pictures_stay_inside_the_wall() {
        let aspects = [
            clamp_aspect(10_000, 10),
            clamp_aspect(10, 10_000),
            clamp_aspect(10_000, 10),
            clamp_aspect(0, 0),
        ];
        assert_eq!(aspects, [MAX_ASPECT, MIN_ASPECT, MAX_ASPECT, 1.0]);
        for width in [300.0, W] {
            let l = justify(&aspects, width, H, G);
            check(&l, &aspects, width);
        }
        let narrow_wall = justify(&[MAX_ASPECT], 200.0, H, G);
        check(&narrow_wall, &[MAX_ASPECT], 200.0);
        assert!(
            narrow_wall.cells[0].height() < H,
            "比牆還寬的圖把那一列縮矮"
        );
    }

    #[test]
    fn rows_between_returns_the_visible_rows_plus_the_margin() {
        let aspects = vec![1.0; 60];
        let l = justify(&aspects, W, H, G);
        let visible = rows_between(&l.rows, 400.0, 800.0, 0);
        for (r, row) in l.rows.iter().enumerate() {
            let overlaps = row.y < 800.0 && row.y + row.height >= 400.0;
            assert_eq!(visible.contains(&r), overlaps, "第 {r} 列");
        }
        let with_margin = rows_between(&l.rows, 400.0, 800.0, 2);
        assert_eq!(with_margin.start, visible.start.saturating_sub(2));
        assert_eq!(with_margin.end, (visible.end + 2).min(l.rows.len()));
        assert_eq!(rows_between(&l.rows, 0.0, 10.0, 2).start, 0);
    }

    #[test]
    fn contain_fits_the_picture_inside_its_cell() {
        let cell = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 160.0));
        let r = contain(cell, 10_000, 1000);
        assert!((r.width() - 640.0).abs() < 0.01 && (r.height() - 64.0).abs() < 0.01);
        assert!(cell.contains_rect(r));
    }
}
