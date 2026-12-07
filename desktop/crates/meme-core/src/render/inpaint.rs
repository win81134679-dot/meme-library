//! 「去掉原本的字」v1：不用模型，用遮罩外一圈的顏色把遮罩內補平。
//!
//! 演算法：調和填補（解 Laplace 方程，遮罩邊界的顏色是 Dirichlet 邊界條件），用影像金字塔加速。
//! 1. 遮罩先往外長 `grow` 像素，把字的反鋸齒邊與描邊也包進來（使用者框得很貼時，邊界才不會取到字的顏色）。
//! 2. 每層縮一半：粗一層的已知像素＝底下 2×2 裡已知像素的平均，四個都未知才算未知；縮到長邊 ≤ 8 為止。
//! 3. 最粗那層的未知像素先填已知像素的平均，再用 Gauss-Seidel（SOR）反覆把每個未知像素換成上下左右的平均。
//! 4. 往細的一層走：未知像素先取粗一層對應的值，再迭代幾十次。粗層先把大範圍的走勢定好，細層只修細節，
//!    所以迭代次數跟遮罩大小無關。
//!
//! 線性漸層本身就是調和函數，所以漸層底會補回幾乎一樣的漸層；有紋理的照片底會補成一片糊，
//! 那種情況由 [`InpaintReport::clean`] 告訴編輯器「背景太複雜」，讓使用者改用底框字蓋住。

use image::RgbaImage;
use tiny_skia::{FillRule, LineCap, LineJoin, Mask, PathBuilder, Rect, Stroke, Transform};

use crate::edit::EraseMask;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InpaintReport {
    /// 補了幾個像素（含往外長的那圈）。
    pub pixels: usize,
    /// 遮罩外一圈的粗糙度：每個像素的亮度跟上下左右平均的差，取平均（0–255）。漸層≈0，照片的紋理會大。
    pub ring_roughness: f32,
}

impl InpaintReport {
    /// 超過這個粗糙度，補出來的會是看得出來的一片糊。門檻由測試的漸層底（≈0）與雜訊底（> 20）之間取。
    pub const ROUGH: f32 = 4.0;

    pub fn clean(&self) -> bool {
        self.ring_roughness < InpaintReport::ROUGH
    }
}

/// 遮罩畫成每個像素一格：`true` 是要補的。
pub fn rasterize(mask: &EraseMask, w: u32, h: u32) -> Vec<bool> {
    let short = w.min(h) as f32;
    let mut m = Mask::new(w, h).expect("畫布尺寸 > 0");
    let mut pb = PathBuilder::new();
    for r in &mask.rects {
        if let Some(r) = Rect::from_xywh(
            r.x.get() * w as f32,
            r.y.get() * h as f32,
            r.w.get() * w as f32,
            r.h.get() * h as f32,
        ) {
            pb.push_rect(r);
        }
    }
    for s in &mask.strokes {
        let radius = (s.radius.get() * short).max(0.5);
        let pts: Vec<(f32, f32)> = s
            .points
            .iter()
            .map(|p| (p.x.get() * w as f32, p.y.get() * h as f32))
            .collect();
        match pts.as_slice() {
            [] => {}
            [(x, y)] => pb.push_circle(*x, *y, radius),
            [(x, y), rest @ ..] => {
                let mut line = PathBuilder::new();
                line.move_to(*x, *y);
                for (x, y) in rest {
                    line.line_to(*x, *y);
                }
                let stroked = line.finish().and_then(|p| {
                    p.stroke(
                        &Stroke {
                            width: radius * 2.0,
                            line_cap: LineCap::Round,
                            line_join: LineJoin::Round,
                            ..Stroke::default()
                        },
                        1.0,
                    )
                });
                if let Some(p) = stroked {
                    pb.push_path(&p);
                }
            }
        }
    }
    if let Some(path) = pb.finish() {
        m.fill_path(&path, FillRule::Winding, false, Transform::identity());
    }
    m.data().iter().map(|a| *a > 0).collect()
}

/// 往外長 `g` 像素（方形，Chebyshev 距離）。
fn grow(mask: &[bool], w: usize, h: usize, g: usize) -> Vec<bool> {
    let pass = |src: &[bool], horizontal: bool| -> Vec<bool> {
        let (outer, inner) = if horizontal { (h, w) } else { (w, h) };
        let at = |o: usize, i: usize| if horizontal { o * w + i } else { i * w + o };
        let mut out = vec![false; src.len()];
        let mut prefix = vec![0u32; inner + 1];
        for o in 0..outer {
            for i in 0..inner {
                prefix[i + 1] = prefix[i] + u32::from(src[at(o, i)]);
            }
            for i in 0..inner {
                let lo = i.saturating_sub(g);
                let hi = (i + g + 1).min(inner);
                out[at(o, i)] = prefix[hi] > prefix[lo];
            }
        }
        out
    };
    pass(&pass(mask, true), false)
}

struct Level {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
    known: Vec<bool>,
}

impl Level {
    fn down(&self) -> Level {
        let (w, h) = (self.w.div_ceil(2), self.h.div_ceil(2));
        let mut px = vec![[0.0; 4]; w * h];
        let mut known = vec![false; w * h];
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0.0f32; 4];
                let mut n = 0.0;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = (2 * x + dx, 2 * y + dy);
                    if sx < self.w && sy < self.h && self.known[sy * self.w + sx] {
                        let p = self.px[sy * self.w + sx];
                        for c in 0..4 {
                            sum[c] += p[c];
                        }
                        n += 1.0;
                    }
                }
                if n > 0.0 {
                    px[y * w + x] = sum.map(|s| s / n);
                    known[y * w + x] = true;
                }
            }
        }
        Level { w, h, px, known }
    }

    /// SOR：每個未知像素換成上下左右（在圖內的）平均，超鬆弛 1.6 加快收斂。掃描順序固定，結果可重現。
    fn relax(&mut self, iterations: usize) {
        const OMEGA: f32 = 1.6;
        let unknown: Vec<usize> = (0..self.px.len()).filter(|i| !self.known[*i]).collect();
        let (w, h) = (self.w, self.h);
        for _ in 0..iterations {
            for &i in &unknown {
                let (x, y) = (i % w, i / w);
                let mut sum = [0.0f32; 4];
                let mut n = 0.0;
                let mut add = |j: usize| {
                    let p = self.px[j];
                    for c in 0..4 {
                        sum[c] += p[c];
                    }
                    n += 1.0;
                };
                if x > 0 {
                    add(i - 1);
                }
                if x + 1 < w {
                    add(i + 1);
                }
                if y > 0 {
                    add(i - w);
                }
                if y + 1 < h {
                    add(i + w);
                }
                let cur = &mut self.px[i];
                for c in 0..4 {
                    cur[c] += OMEGA * (sum[c] / n - cur[c]);
                }
            }
        }
    }
}

/// 遮罩往外長的像素數：短邊的 0.4%，至少 2。
fn grow_by(w: u32, h: u32) -> usize {
    ((w.min(h) as f32 * 0.004).round() as usize).max(2)
}

/// 把 `unknown` 標的像素補平。全部都未知時什麼都不做（沒有邊界可以取色）。
pub fn inpaint(img: &mut RgbaImage, unknown: &[bool]) -> InpaintReport {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let unknown = grow(unknown, w, h, grow_by(img.width(), img.height()));
    let pixels = unknown.iter().filter(|u| **u).count();
    let ring_roughness = roughness(img, &unknown, w, h);
    if pixels == 0 || pixels == unknown.len() {
        return InpaintReport {
            pixels: 0,
            ring_roughness,
        };
    }

    let base = Level {
        w,
        h,
        px: img.pixels().map(|p| p.0.map(f32::from)).collect(),
        known: unknown.iter().map(|u| !u).collect(),
    };
    let mut levels = vec![base];
    while levels.last().is_some_and(|l| l.w.max(l.h) > 8) {
        let next = levels.last().expect("至少一層").down();
        levels.push(next);
    }

    let coarsest = levels.last_mut().expect("至少一層");
    let (mut sum, mut n) = ([0.0f32; 4], 0.0);
    for (p, k) in coarsest.px.iter().zip(&coarsest.known) {
        if *k {
            for c in 0..4 {
                sum[c] += p[c];
            }
            n += 1.0;
        }
    }
    let mean = sum.map(|s| s / n);
    for (p, k) in coarsest.px.iter_mut().zip(&coarsest.known) {
        if !*k {
            *p = mean;
        }
    }
    coarsest.relax(200);

    for i in (0..levels.len() - 1).rev() {
        let (fine, coarse) = {
            let (a, b) = levels.split_at_mut(i + 1);
            (&mut a[i], &b[0])
        };
        for y in 0..fine.h {
            for x in 0..fine.w {
                let j = y * fine.w + x;
                if !fine.known[j] {
                    fine.px[j] = coarse.px[(y / 2) * coarse.w + x / 2];
                }
            }
        }
        fine.relax(40);
    }

    let solved = &levels[0];
    for (i, p) in img.pixels_mut().enumerate() {
        if unknown[i] {
            p.0 = solved.px[i].map(|v| v.round().clamp(0.0, 255.0) as u8);
        }
    }
    InpaintReport {
        pixels,
        ring_roughness,
    }
}

/// 遮罩外 3 像素內的已知像素，亮度跟上下左右（已知的）平均差多少，取平均。
fn roughness(img: &RgbaImage, unknown: &[bool], w: usize, h: usize) -> f32 {
    let ring = grow(unknown, w, h, 3);
    let luma: Vec<f32> = img
        .pixels()
        .map(|p| 0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]))
        .collect();
    let (mut total, mut count) = (0.0f64, 0usize);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if !ring[i] || unknown[i] {
                continue;
            }
            let mut sum = 0.0;
            let mut n = 0.0;
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx < w && ny < h && !unknown[ny * w + nx] {
                    sum += luma[ny * w + nx];
                    n += 1.0;
                }
            }
            if n > 0.0 {
                total += f64::from((luma[i] - sum / n).abs());
                count += 1;
            }
        }
    }
    if count == 0 {
        0.0
    } else {
        (total / count as f64) as f32
    }
}
