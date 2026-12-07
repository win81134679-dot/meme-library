//! 文字圖層：字型載入、排版（換行、對齊）、把字形外框轉成 tiny-skia 路徑，畫描邊、底框、陰影。

use std::path::{Path as FsPath, PathBuf};
use std::sync::OnceLock;

use ab_glyph::{Font, FontVec, GlyphId, OutlineCurve};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, PremultipliedColorU8, Rect,
    Stroke, Transform,
};

use crate::edit::{Align, FontId, Rgba, TextLayer, TextStyle};

/// 實際的字型檔。`Jhenghei` 讀系統的微軟正黑體，其餘在 `assets\fonts\`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Face {
    Black,
    Jhenghei,
    Serif,
    Kai,
    Round,
    Hand,
    Courier,
}

const FACES: usize = 7;

impl Face {
    fn index(self) -> usize {
        self as usize
    }

    fn file(self) -> &'static str {
        match self {
            Face::Black => "NotoSansTC-Black.otf",
            Face::Jhenghei => "msjhbd.ttc",
            Face::Serif => "NotoSerifTC-Bold.otf",
            Face::Kai => "LXGWWenKaiTC-Medium.ttf",
            Face::Round => "jf-openhuninn-2.1.ttf",
            Face::Hand => "ChenYuluoyan-2.0-Thin.ttf",
            Face::Courier => "CourierPrime-Bold.ttf",
        }
    }

    /// 找字形的順序：先用選的字型，沒有那個字再往後找。打字機的英數字用 Courier，中文退到明體。
    fn chain(font: FontId) -> &'static [Face] {
        match font {
            FontId::Black => &[Face::Black],
            FontId::Jhenghei => &[Face::Jhenghei, Face::Black],
            FontId::Serif => &[Face::Serif, Face::Black],
            FontId::Kai => &[Face::Kai, Face::Black],
            FontId::Round => &[Face::Round, Face::Black],
            FontId::Hand => &[Face::Hand, Face::Kai, Face::Black],
            FontId::Typewriter => &[Face::Courier, Face::Serif, Face::Black],
        }
    }
}

/// 字型用到才讀（一個檔 5–15 MB）。讀不到的字型視為沒有，改用找字順序的下一個。
#[derive(Debug)]
pub struct FontBook {
    assets: PathBuf,
    system: PathBuf,
    faces: [OnceLock<Option<FontVec>>; FACES],
}

impl FontBook {
    /// `assets` 是放 OFL 字型的資料夾（repo 的 `assets\fonts\`，安裝後在 exe 旁邊）。
    pub fn new(assets: impl Into<PathBuf>) -> FontBook {
        let windir =
            std::env::var_os("WINDIR").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        FontBook::with_system_dir(assets, windir.join("Fonts"))
    }

    pub fn with_system_dir(assets: impl Into<PathBuf>, system: impl Into<PathBuf>) -> FontBook {
        FontBook {
            assets: assets.into(),
            system: system.into(),
            faces: Default::default(),
        }
    }

    fn face(&self, face: Face) -> Option<&FontVec> {
        self.faces[face.index()]
            .get_or_init(|| {
                let dir: &FsPath = if face == Face::Jhenghei {
                    &self.system
                } else {
                    &self.assets
                };
                let bytes = std::fs::read(dir.join(face.file())).ok()?;
                FontVec::try_from_vec_and_index(bytes, 0).ok()
            })
            .as_ref()
    }

    /// 這個字型（含退路）有沒有任何一個讀得到。
    pub fn available(&self, font: FontId) -> bool {
        Face::chain(font).iter().any(|f| self.face(*f).is_some())
    }

    fn chain(&self, font: FontId) -> Vec<&FontVec> {
        Face::chain(font)
            .iter()
            .filter_map(|f| self.face(*f))
            .collect()
    }
}

struct Glyph<'f> {
    font: &'f FontVec,
    id: GlyphId,
    ch: char,
    advance: f32,
}

struct Line<'f> {
    glyphs: Vec<Glyph<'f>>,
    width: f32,
}

/// 排好的一段字：字塊左上角為原點、未縮放未旋轉的像素座標。
pub struct Laid {
    /// 全部字形的外框，`None` 是只有空白。
    pub glyphs: Option<Path>,
    /// 每一行字的範圍（底框用），空行沒有。
    pub lines: Vec<Rect>,
    pub width: f32,
    pub height: f32,
    /// em 高，像素。
    pub px: f32,
}

/// 行高與基線用固定比例而不是各字型自己的 ascent／descent：七種字型的度量差很多，
/// 換字型時字塊不該跳動。中文字身框約在基線上 0.88 em、下 0.12 em。
const LINE_HEIGHT: f32 = 1.25;
const BASELINE: f32 = (LINE_HEIGHT - 1.0) / 2.0 + 0.88;

fn breakable_after(c: char) -> bool {
    c.is_whitespace() || u32::from(c) >= 0x2E80
}

fn scale_of(font: &FontVec, px: f32) -> f32 {
    px / font.units_per_em().unwrap_or(1000.0)
}

/// 排版：照 `\n` 分行，太長的行在畫布寬的 90%（扣掉 `scale`）自動換行；中文每個字後面都能換，英文只在空白換。
pub fn lay_out(book: &FontBook, layer: &TextLayer, canvas_w: u32, canvas_h: u32) -> Laid {
    let px = layer.size.get() * canvas_w.min(canvas_h) as f32;
    let max_width = 0.9 * canvas_w as f32 / layer.scale.get();
    let chain = book.chain(layer.font);
    let mut lines: Vec<Line<'_>> = Vec::new();

    for raw in layer.text.split('\n') {
        let mut glyphs: Vec<Glyph<'_>> = Vec::new();
        for ch in raw.chars().filter(|c| *c != '\r') {
            let ch = if ch == '\t' { ' ' } else { ch };
            let Some((font, id)) = chain
                .iter()
                .map(|f| (*f, f.glyph_id(ch)))
                .find(|(_, id)| id.0 != 0)
                .or_else(|| chain.first().map(|f| (*f, GlyphId(0))))
            else {
                continue;
            };
            let advance = font.h_advance_unscaled(id) * scale_of(font, px);
            glyphs.push(Glyph {
                font,
                id,
                ch,
                advance,
            });
        }
        wrap(glyphs, max_width, px, &mut lines);
    }

    let width = lines.iter().map(|l| l.width).fold(0.0, f32::max);
    let lh = LINE_HEIGHT * px;
    let height = lh * lines.len() as f32;
    let mut pb = PathBuilder::new();
    let mut boxes = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let x0 = match layer.align {
            Align::Left => 0.0,
            Align::Center => (width - line.width) / 2.0,
            Align::Right => width - line.width,
        };
        let top = lh * i as f32;
        let baseline = top + BASELINE * px;
        let mut pen = x0;
        let mut prev: Option<&Glyph<'_>> = None;
        for g in &line.glyphs {
            let s = scale_of(g.font, px);
            if let Some(p) = prev
                && std::ptr::eq(p.font, g.font)
            {
                pen += g.font.kern_unscaled(p.id, g.id) * s;
            }
            if !g.ch.is_whitespace() {
                push_outline(&mut pb, g.font, g.id, pen, baseline, s);
            }
            pen += g.advance;
            prev = Some(g);
        }
        if line.width > 0.0
            && let Some(r) = Rect::from_xywh(x0, top, line.width, lh)
        {
            boxes.push(r);
        }
    }
    Laid {
        glyphs: pb.finish(),
        lines: boxes,
        width,
        height,
        px,
    }
}

fn wrap<'f>(glyphs: Vec<Glyph<'f>>, max_width: f32, px: f32, out: &mut Vec<Line<'f>>) {
    let trimmed_width = |gs: &[Glyph<'_>]| -> f32 {
        let end = gs
            .iter()
            .rposition(|g| !g.ch.is_whitespace())
            .map_or(0, |i| i + 1);
        gs[..end].iter().map(|g| g.advance).sum()
    };
    let mut line: Vec<Glyph<'f>> = Vec::new();
    let mut width = 0.0;
    let mut last_break: Option<usize> = None;
    for g in glyphs {
        if width + g.advance > max_width.max(px) && !line.is_empty() && !g.ch.is_whitespace() {
            let cut = last_break.unwrap_or(line.len());
            let rest = line.split_off(cut);
            out.push(Line {
                width: trimmed_width(&line),
                glyphs: std::mem::replace(&mut line, rest),
            });
            while line.first().is_some_and(|g| g.ch.is_whitespace()) {
                line.remove(0);
            }
            width = line.iter().map(|g| g.advance).sum();
            last_break = None;
        }
        width += g.advance;
        let can_break = breakable_after(g.ch);
        line.push(g);
        if can_break {
            last_break = Some(line.len());
        }
    }
    out.push(Line {
        width: trimmed_width(&line),
        glyphs: line,
    });
}

/// 字形外框（字型單位、y 朝上）轉成路徑。外框不標輪廓的起點，接不上前一段的終點就是新的輪廓。
fn push_outline(pb: &mut PathBuilder, font: &FontVec, id: GlyphId, x: f32, baseline: f32, s: f32) {
    let Some(outline) = font.outline(id) else {
        return;
    };
    let map = |p: ab_glyph::Point| (x + p.x * s, baseline - p.y * s);
    let mut last: Option<ab_glyph::Point> = None;
    for curve in &outline.curves {
        let (start, end) = match *curve {
            OutlineCurve::Line(a, b)
            | OutlineCurve::Quad(a, _, b)
            | OutlineCurve::Cubic(a, _, _, b) => (a, b),
        };
        if last != Some(start) {
            if last.is_some() {
                pb.close();
            }
            let (sx, sy) = map(start);
            pb.move_to(sx, sy);
        }
        match *curve {
            OutlineCurve::Line(_, b) => {
                let (bx, by) = map(b);
                pb.line_to(bx, by);
            }
            OutlineCurve::Quad(_, c, b) => {
                let ((cx, cy), (bx, by)) = (map(c), map(b));
                pb.quad_to(cx, cy, bx, by);
            }
            OutlineCurve::Cubic(_, c1, c2, b) => {
                let ((ax, ay), (cx, cy), (bx, by)) = (map(c1), map(c2), map(b));
                pb.cubic_to(ax, ay, cx, cy, bx, by);
            }
        }
        last = Some(end);
    }
    if last.is_some() {
        pb.close();
    }
}

fn rounded_rect(pb: &mut PathBuilder, r: Rect, radius: f32) {
    let k = 0.552_284_8 * radius;
    let (l, t, rt, b) = (r.left(), r.top(), r.right(), r.bottom());
    pb.move_to(l + radius, t);
    pb.line_to(rt - radius, t);
    pb.cubic_to(rt - radius + k, t, rt, t + radius - k, rt, t + radius);
    pb.line_to(rt, b - radius);
    pb.cubic_to(rt, b - radius + k, rt - radius + k, b, rt - radius, b);
    pb.line_to(l + radius, b);
    pb.cubic_to(l + radius - k, b, l, b - radius + k, l, b - radius);
    pb.line_to(l, t + radius);
    pb.cubic_to(l, t + radius - k, l + radius - k, t, l + radius, t);
    pb.close();
}

fn paint(c: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    let [r, g, b, a] = c.0;
    p.set_color_rgba8(r, g, b, a);
    p.anti_alias = true;
    p
}

/// 畫好的一個文字圖層：跟畫布同座標的一塊小點陣圖，GIF 的每一格直接貼上去，不必每格重畫。
pub struct LayerPixmap {
    pub pixmap: Pixmap,
    pub x: i32,
    pub y: i32,
}

/// 描邊的總寬（一半被字蓋住），以 em 為 1。
const OUTLINE_WIDTH: f32 = 0.18;

/// 把一個圖層畫成一塊點陣圖。只有空白、或整個落在畫布外時回 `None`。
pub fn draw_layer(
    book: &FontBook,
    layer: &TextLayer,
    canvas_w: u32,
    canvas_h: u32,
) -> Option<LayerPixmap> {
    let laid = lay_out(book, layer, canvas_w, canvas_h);
    let glyphs = laid.glyphs.as_ref()?;
    let px = laid.px;
    let to_canvas = Transform::from_translate(
        layer.pos.x.get() * canvas_w as f32,
        layer.pos.y.get() * canvas_h as f32,
    )
    .pre_rotate(layer.rotation.get())
    .pre_scale(layer.scale.get(), layer.scale.get())
    .pre_translate(-laid.width / 2.0, -laid.height / 2.0);

    let pad_x = 0.3 * px;
    let boxes = (layer.style == TextStyle::Box).then(|| {
        let mut pb = PathBuilder::new();
        for r in &laid.lines {
            if let Some(r) =
                Rect::from_ltrb(r.left() - pad_x, r.top(), r.right() + pad_x, r.bottom())
            {
                rounded_rect(&mut pb, r, 0.28 * px);
            }
        }
        pb.finish()
    });
    let boxes = boxes.flatten();

    let stroke = Stroke {
        width: OUTLINE_WIDTH * px,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    let (fill_color, back) = match layer.style {
        TextStyle::Outline => (layer.color, Some(layer.color.contrast())),
        TextStyle::Box => (layer.color.contrast(), None),
        TextStyle::Plain => (layer.color, None),
    };

    let mut local = glyphs.bounds();
    if let Some(b) = &boxes {
        local = union(local, b.bounds());
    }
    let grow = OUTLINE_WIDTH * px + if layer.shadow { 0.25 * px } else { 0.0 };
    let local = Rect::from_ltrb(
        local.left() - grow,
        local.top() - grow,
        local.right() + grow,
        local.bottom() + grow,
    )?;
    let on_canvas = local.transform(to_canvas)?;
    let canvas = Rect::from_xywh(0.0, 0.0, canvas_w as f32, canvas_h as f32)?;
    let clipped = intersect(on_canvas, canvas)?;
    let x = clipped.left().floor() as i32;
    let y = clipped.top().floor() as i32;
    let w = (clipped.right().ceil() as i32 - x).max(1) as u32;
    let h = (clipped.bottom().ceil() as i32 - y).max(1) as u32;
    let mut pixmap = Pixmap::new(w, h)?;
    let ts = Transform::from_translate(-x as f32, -y as f32).pre_concat(to_canvas);

    let draw = |pm: &mut Pixmap, ts: Transform, solid: Option<Rgba>| {
        let pick = |c: Rgba| paint(solid.unwrap_or(c));
        if let Some(b) = &boxes {
            pm.fill_path(b, &pick(layer.color), FillRule::Winding, ts, None);
        }
        if let Some(c) = back {
            pm.stroke_path(glyphs, &pick(c), &stroke, ts, None);
        }
        pm.fill_path(glyphs, &pick(fill_color), FillRule::Winding, ts, None);
    };

    if layer.shadow {
        let mut shadow = Pixmap::new(w, h)?;
        let offset = Transform::from_translate(0.03 * px, 0.05 * px).pre_concat(ts);
        draw(&mut shadow, offset, Some(Rgba([0, 0, 0, 255])));
        blur_alpha(&mut shadow, (0.06 * px).round().max(1.0) as usize, 0.55);
        pixmap = shadow;
    }
    draw(&mut pixmap, ts, None);
    Some(LayerPixmap { pixmap, x, y })
}

fn union(a: Rect, b: Rect) -> Rect {
    Rect::from_ltrb(
        a.left().min(b.left()),
        a.top().min(b.top()),
        a.right().max(b.right()),
        a.bottom().max(b.bottom()),
    )
    .unwrap_or(a)
}

fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    Rect::from_ltrb(
        a.left().max(b.left()),
        a.top().max(b.top()),
        a.right().min(b.right()),
        a.bottom().min(b.bottom()),
    )
}

/// 陰影：只用到 alpha（陰影是黑的），橫直各跑三次方框模糊，近似高斯。
fn blur_alpha(pm: &mut Pixmap, radius: usize, opacity: f32) {
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let mut a: Vec<f32> = pm.pixels().iter().map(|p| f32::from(p.alpha())).collect();
    let mut tmp = vec![0.0f32; a.len()];
    for _ in 0..3 {
        box_pass(&a, &mut tmp, w, h, radius, true);
        box_pass(&tmp, &mut a, w, h, radius, false);
    }
    for (p, v) in pm.pixels_mut().iter_mut().zip(a) {
        let alpha = (v * opacity).round().clamp(0.0, 255.0) as u8;
        *p = PremultipliedColorU8::from_rgba(0, 0, 0, alpha).expect("黑色的預乘值一定合法");
    }
}

fn box_pass(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize, horizontal: bool) {
    let (outer, inner) = if horizontal { (h, w) } else { (w, h) };
    let at = |o: usize, i: usize| if horizontal { o * w + i } else { i * w + o };
    let norm = 1.0 / (2 * r + 1) as f32;
    for o in 0..outer {
        let mut sum = 0.0;
        for i in 0..=r.min(inner - 1) {
            sum += src[at(o, i)];
        }
        for i in 0..inner {
            dst[at(o, i)] = sum * norm;
            if i + r + 1 < inner {
                sum += src[at(o, i + r + 1)];
            }
            if i >= r {
                sum -= src[at(o, i - r)];
            }
        }
    }
}
