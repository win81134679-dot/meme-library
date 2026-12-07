//! 編輯器自己的一組固定深色元件（`DESIGN.md` 的 `editor-*` token）：白色半透明圓鈕、膠囊、選項膠囊、浮動選單，
//! 與只有編輯器用的線條圖示。不跟系統深淺色走。

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Response, Sense, Shape,
    Stroke, StrokeKind, Ui, pos2, vec2,
};

use crate::icons::{self, Icon};
use crate::theme;

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const BG: Color32 = rgb(0x0E0F13);
pub const SHEET: Color32 = rgb(0x1E2026);
pub const FLOAT: Color32 = rgb(0x2A2C32);
pub const MUTED: Color32 = rgb(0x9A9DA6);
pub const TOOL: Color32 = Color32::from_rgba_premultiplied(31, 31, 31, 31);
pub const DIM: Color32 = Color32::from_rgba_premultiplied(5, 6, 7, 158);
pub const PRIMARY: Color32 = rgb(0x3B6FD8);
pub const ON_SURFACE: Color32 = rgb(0xE2E2E9);
pub const SURFACE_DARK: Color32 = rgb(0x111318);
pub const ERROR: Color32 = rgb(0xFFB4AB);
pub const DANGER: Color32 = rgb(0xE5484D);
/// 提示條上的動作字（`inverse-primary-dark`）。
pub const LINK: Color32 = rgb(0x2F5FC9);
pub const LABEL_BG: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 150);

fn hovered(base: Color32, resp: &Response) -> Color32 {
    if resp.hovered() {
        crate::widgets::blend(base, Color32::WHITE, 0.10)
    } else {
        base
    }
}

/// 編輯器的線條圖示（主視窗沒有的那些）。座標同 `icons.rs`：24 格、同一種筆寬。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Base(Icon),
    Undo,
    Redo,
    Crop,
    Collage,
    Wand,
    RotateLeft,
    FlipH,
    FlipV,
    AlignLeft,
    AlignCenter,
    AlignRight,
    Shadow,
    Speed,
    Play,
    Pause,
    Brush,
    Layers,
    Move,
    Swap,
    Gap,
    Drop,
    Free,
    Ratio(u8, u8),
}

pub fn glyph(painter: &Painter, rect: Rect, g: Glyph, color: Color32) {
    if let Glyph::Base(icon) = g {
        icons::paint(painter, rect, icon, color);
        return;
    }
    let s = rect.width().min(rect.height()) / 24.0;
    let o = rect.center() - vec2(12.0, 12.0) * s;
    let p = |x: f32, y: f32| o + vec2(x, y) * s;
    let st = Stroke::new(1.8 * s.max(0.75), color);
    let line = |pts: &[(f32, f32)]| {
        painter.add(Shape::line(pts.iter().map(|&(x, y)| p(x, y)).collect(), st));
    };
    let arc = |cx: f32, cy: f32, r: f32, a0: f32, a1: f32| {
        let n = 24;
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| {
                let a = a0 + (a1 - a0) * i as f32 / n as f32;
                p(cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        painter.add(Shape::line(pts, st));
    };
    let rrect = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        painter.rect_stroke(
            Rect::from_min_max(p(x0, y0), p(x1, y1)),
            CornerRadius::same((r * s) as u8),
            st,
            StrokeKind::Middle,
        );
    };
    match g {
        Glyph::Base(_) => {}
        Glyph::Undo => {
            line(&[(9.0, 6.0), (5.0, 10.0), (9.0, 14.0)]);
            arc(13.0, 14.0, 6.0, -FRAC_PI_2, FRAC_PI_2);
            line(&[(5.0, 10.0), (13.0, 8.0)]);
            line(&[(13.0, 20.0), (8.0, 20.0)]);
        }
        Glyph::Redo => {
            line(&[(15.0, 6.0), (19.0, 10.0), (15.0, 14.0)]);
            arc(11.0, 14.0, 6.0, FRAC_PI_2, PI + FRAC_PI_2);
            line(&[(19.0, 10.0), (11.0, 8.0)]);
            line(&[(11.0, 20.0), (16.0, 20.0)]);
        }
        Glyph::Crop => {
            line(&[(7.0, 3.0), (7.0, 17.0), (21.0, 17.0)]);
            line(&[(3.0, 7.0), (17.0, 7.0), (17.0, 21.0)]);
        }
        Glyph::Collage => {
            rrect(4.0, 4.0, 20.0, 20.0, 3.0);
            line(&[(11.0, 4.0), (11.0, 20.0)]);
            line(&[(11.0, 12.0), (20.0, 12.0)]);
        }
        Glyph::Wand => {
            line(&[(4.0, 20.0), (15.0, 9.0)]);
            line(&[(16.0, 3.0), (16.0, 6.0)]);
            line(&[(19.5, 5.0), (17.5, 7.0)]);
            line(&[(21.0, 9.0), (18.0, 9.0)]);
            line(&[(12.0, 5.0), (13.5, 6.5)]);
        }
        Glyph::RotateLeft => {
            arc(12.0, 13.0, 7.0, -PI * 0.75, PI * 1.0);
            line(&[(4.0, 4.0), (6.2, 8.0), (10.0, 6.0)]);
        }
        Glyph::FlipH => {
            line(&[(12.0, 3.0), (12.0, 21.0)]);
            line(&[(9.0, 6.0), (3.0, 18.0), (9.0, 18.0), (9.0, 6.0)]);
            line(&[(15.0, 6.0), (21.0, 18.0), (15.0, 18.0), (15.0, 6.0)]);
        }
        Glyph::FlipV => {
            line(&[(3.0, 12.0), (21.0, 12.0)]);
            line(&[(6.0, 9.0), (18.0, 3.0), (18.0, 9.0), (6.0, 9.0)]);
            line(&[(6.0, 15.0), (18.0, 21.0), (18.0, 15.0), (6.0, 15.0)]);
        }
        Glyph::AlignLeft | Glyph::AlignCenter | Glyph::AlignRight => {
            let widths = [16.0, 10.0, 16.0, 10.0];
            for (i, w) in widths.iter().enumerate() {
                let y = 6.0 + i as f32 * 4.0;
                let x0 = match g {
                    Glyph::AlignLeft => 4.0,
                    Glyph::AlignRight => 20.0 - w,
                    _ => 12.0 - w / 2.0,
                };
                line(&[(x0, y), (x0 + w, y)]);
            }
        }
        Glyph::Shadow => {
            rrect(4.0, 4.0, 16.0, 16.0, 2.5);
            line(&[
                (18.0, 8.0),
                (20.0, 8.0),
                (20.0, 20.0),
                (8.0, 20.0),
                (8.0, 18.0),
            ]);
        }
        Glyph::Speed => {
            arc(12.0, 14.0, 8.0, PI, TAU);
            line(&[(12.0, 14.0), (16.0, 9.5)]);
            line(&[(4.0, 14.0), (4.0, 17.0)]);
            line(&[(20.0, 14.0), (20.0, 17.0)]);
        }
        Glyph::Play => {
            painter.add(Shape::convex_polygon(
                vec![p(8.0, 5.0), p(19.0, 12.0), p(8.0, 19.0)],
                color,
                Stroke::NONE,
            ));
        }
        Glyph::Pause => {
            for x in [7.0, 14.0] {
                painter.rect_filled(
                    Rect::from_min_max(p(x, 5.0), p(x + 3.5, 19.0)),
                    CornerRadius::same(1),
                    color,
                );
            }
        }
        Glyph::Brush => {
            line(&[
                (4.0, 20.0),
                (5.0, 15.0),
                (16.0, 4.0),
                (20.0, 8.0),
                (9.0, 19.0),
                (4.0, 20.0),
            ]);
            line(&[(13.0, 7.0), (17.0, 11.0)]);
        }
        Glyph::Layers => {
            line(&[
                (12.0, 4.0),
                (21.0, 9.0),
                (12.0, 14.0),
                (3.0, 9.0),
                (12.0, 4.0),
            ]);
            line(&[(3.0, 13.0), (12.0, 18.0), (21.0, 13.0)]);
        }
        Glyph::Move => {
            line(&[(12.0, 3.0), (12.0, 21.0)]);
            line(&[(3.0, 12.0), (21.0, 12.0)]);
            line(&[(9.0, 6.0), (12.0, 3.0), (15.0, 6.0)]);
            line(&[(9.0, 18.0), (12.0, 21.0), (15.0, 18.0)]);
            line(&[(6.0, 9.0), (3.0, 12.0), (6.0, 15.0)]);
            line(&[(18.0, 9.0), (21.0, 12.0), (18.0, 15.0)]);
        }
        Glyph::Swap => {
            line(&[(8.0, 20.0), (8.0, 4.0)]);
            line(&[(4.0, 8.0), (8.0, 4.0), (12.0, 8.0)]);
            line(&[(16.0, 4.0), (16.0, 20.0)]);
            line(&[(12.0, 16.0), (16.0, 20.0), (20.0, 16.0)]);
        }
        Glyph::Gap => {
            rrect(4.0, 4.0, 10.0, 10.0, 1.5);
            rrect(14.0, 14.0, 20.0, 20.0, 1.5);
            rrect(4.0, 14.0, 10.0, 20.0, 1.5);
        }
        Glyph::Drop => {
            let pts: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let a = PI * 0.15 + (PI * 0.7) * i as f32 / 24.0;
                    let a = a + PI;
                    p(12.0 + 6.0 * a.cos(), 14.0 - 6.0 * a.sin())
                })
                .collect();
            let mut all = vec![p(12.0, 4.0)];
            all.extend(pts.iter().rev());
            all.push(p(12.0, 4.0));
            painter.add(Shape::line(all, st));
        }
        Glyph::Free => {
            line(&[(4.0, 9.0), (4.0, 4.0), (9.0, 4.0)]);
            line(&[(15.0, 4.0), (20.0, 4.0), (20.0, 9.0)]);
            line(&[(20.0, 15.0), (20.0, 20.0), (15.0, 20.0)]);
            line(&[(9.0, 20.0), (4.0, 20.0), (4.0, 15.0)]);
        }
        Glyph::Ratio(w, h) => {
            let (w, h) = (f32::from(w), f32::from(h));
            let k = 14.0 / w.max(h);
            let (hw, hh) = (w * k / 2.0, h * k / 2.0);
            rrect(12.0 - hw, 12.0 - hh, 12.0 + hw, 12.0 + hh, 2.5);
        }
    }
}

/// 44px 白色半透明圓鈕；`on` 時反白。
pub fn round(ui: &mut Ui, rect: Rect, g: Glyph, tip: &str, on: bool, enabled: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(rect, egui::Id::unique(("round", tip)), sense);
    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tip)
    } else {
        resp
    };
    let (bg, fg) = match (on, enabled) {
        (true, _) => (Color32::WHITE, SURFACE_DARK),
        (false, true) => (hovered(TOOL, &resp), Color32::WHITE),
        (false, false) => (
            Color32::from_rgba_premultiplied(15, 15, 15, 15),
            Color32::from_white_alpha(70),
        ),
    };
    let r = rect.width().min(rect.height()) / 2.0;
    ui.painter().circle_filled(rect.center(), r, bg);
    glyph(ui.painter(), icons::square(rect.center(), r * 0.95), g, fg);
    resp
}

/// 「Aa」圓鈕（加字）。
pub fn round_text(ui: &mut Ui, rect: Rect, label: &str, tip: &str, on: bool) -> Response {
    let resp = ui
        .interact(rect, egui::Id::unique(("round-text", tip)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip);
    let (bg, fg) = if on {
        (Color32::WHITE, SURFACE_DARK)
    } else {
        (hovered(TOOL, &resp), Color32::WHITE)
    };
    ui.painter()
        .circle_filled(rect.center(), rect.width() / 2.0, bg);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::new(17.0, theme::bold()),
        fg,
    );
    resp
}

/// 圓鈕左邊的黑底小字標籤（「加字」「裁切」…）。
pub fn side_label(painter: &Painter, right_center: Pos2, text: &str, enabled: bool) {
    let font = FontId::proportional(theme::LABEL_LARGE);
    let galley = painter.layout_no_wrap(
        text.to_string(),
        font,
        if enabled {
            Color32::WHITE
        } else {
            Color32::from_white_alpha(90)
        },
    );
    let size = galley.size() + vec2(18.0, 10.0);
    let rect = Rect::from_min_size(
        pos2(right_center.x - size.x, right_center.y - size.y / 2.0),
        size,
    );
    painter.rect_filled(rect, CornerRadius::same(8), LABEL_BG);
    painter.galley(rect.min + vec2(9.0, 5.0), galley, Color32::WHITE);
}

pub fn text_width(ui: &Ui, text: &str, font: &FontId) -> f32 {
    crate::widgets::text_width(ui, text, font.clone())
}

/// 另存中：右下角「另存新圖」的位置換成這顆藍膠囊，左邊一圈進度（不知道比例時轉圈），畫在最上層、不受停用變淡。
pub fn saving_pill(ui: &Ui, (at, anchor): (Pos2, Align2), step: meme_core::render::SaveStep) {
    let (label, frac) = super::save::step_label(step);
    let font = FontId::new(theme::BODY, theme::bold());
    let w = 16.0 + 20.0 + 10.0 + text_width(ui, &label, &font) + 18.0;
    let rect = anchor.anchor_size(at, vec2(w, 44.0));
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("editor-saving"),
    ));
    painter.rect_filled(rect, CornerRadius::same(22), PRIMARY);
    let c = pos2(rect.left() + 16.0 + 10.0, rect.center().y);
    painter.circle_stroke(c, 8.0, Stroke::new(3.0, Color32::from_white_alpha(80)));
    let (start, sweep) = match frac {
        Some(f) => (-std::f32::consts::FRAC_PI_2, f * std::f32::consts::TAU),
        None => (ui.input(|i| i.time) as f32 * 5.0, 1.6),
    };
    let pts: Vec<Pos2> = (0..=32)
        .map(|k| {
            let a = start + sweep * k as f32 / 32.0;
            c + vec2(a.cos(), a.sin()) * 8.0
        })
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(3.0, Color32::WHITE)));
    painter.text(
        pos2(c.x + 20.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        Color32::WHITE,
    );
    ui.ctx().request_repaint();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pill {
    /// 白色半透明（「複製」「取消」）。
    Tool,
    /// 種子藍（「另存新圖」）。
    Primary,
    /// 白底黑字（「完成」）。
    White,
}

/// 44px 膠囊。寬度依字算，`(at, anchor)` 是錨點與從哪一側對齊。回傳按鈕的範圍與回應。
pub fn pill(
    ui: &mut Ui,
    (at, anchor): (Pos2, Align2),
    kind: Pill,
    g: Option<Glyph>,
    label: &str,
    trailing: Option<Glyph>,
    enabled: bool,
) -> Response {
    let font = FontId::new(theme::BODY, theme::bold());
    let tw = text_width(ui, label, &font);
    let w = 20.0 + g.map_or(0.0, |_| 28.0) + tw + trailing.map_or(0.0, |_| 26.0) + 20.0;
    let rect = anchor.anchor_size(at, vec2(w, 44.0));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(rect, egui::Id::unique(("pill", label)), sense);
    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    let (bg, fg) = match kind {
        Pill::Tool => (hovered(TOOL, &resp), Color32::WHITE),
        Pill::Primary => (hovered(PRIMARY, &resp), Color32::WHITE),
        Pill::White => (
            if resp.hovered() {
                rgb(0xE6E8EF)
            } else {
                Color32::WHITE
            },
            SURFACE_DARK,
        ),
    };
    let (bg, fg) = if enabled {
        (bg, fg)
    } else {
        (
            Color32::from_rgba_premultiplied(15, 15, 15, 15),
            Color32::from_white_alpha(80),
        )
    };
    ui.painter().rect_filled(rect, CornerRadius::same(22), bg);
    let mut x = rect.left() + 20.0;
    if let Some(g) = g {
        glyph(
            ui.painter(),
            icons::square(pos2(x + 10.0, rect.center().y), 20.0),
            g,
            fg,
        );
        x += 28.0;
    }
    ui.painter().text(
        pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );
    if let Some(t) = trailing {
        glyph(
            ui.painter(),
            icons::square(pos2(rect.right() - 26.0, rect.center().y), 16.0),
            t,
            fg,
        );
    }
    resp
}

/// 36px 選項膠囊（字型、比例）；選中時白底黑字。`draw_label` 自己畫字（字型膠囊用自己的字型）。
pub fn option_pill(
    ui: &mut Ui,
    rect: Rect,
    id: impl std::hash::Hash + std::fmt::Debug,
    on: bool,
    enabled: bool,
    draw_label: impl FnOnce(&Painter, Rect, Color32),
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(rect, egui::Id::unique(("option", id)), sense);
    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    let (bg, fg) = if on {
        (Color32::WHITE, SURFACE_DARK)
    } else if enabled {
        (hovered(TOOL, &resp), Color32::WHITE)
    } else {
        (
            Color32::from_rgba_premultiplied(10, 10, 10, 10),
            Color32::from_white_alpha(70),
        )
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same((rect.height() / 2.0) as u8), bg);
    draw_label(ui.painter(), rect, fg);
    resp
}

/// 浮動小選單（`editor-float-menu`）：一排「圖示＋字」。回傳按到第幾個。
pub fn float_menu(ui: &mut Ui, at: Pos2, items: &[(Glyph, &str)]) -> Option<usize> {
    let font = FontId::proportional(theme::LABEL_LARGE);
    let widths: Vec<f32> = items
        .iter()
        .map(|(_, l)| 14.0 + 22.0 + text_width(ui, l, &font) + 14.0)
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + 8.0;
    let rect = Rect::from_min_size(at, vec2(total, 48.0));
    let painter = ui.painter().clone();
    painter.rect_filled(
        rect.translate(vec2(0.0, 4.0)),
        CornerRadius::same(14),
        Color32::from_black_alpha(60),
    );
    painter.rect_filled(rect, CornerRadius::same(14), FLOAT);
    let mut x = rect.left() + 4.0;
    let mut clicked = None;
    for (i, ((g, label), w)) in items.iter().zip(&widths).enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.top() + 4.0), vec2(*w, 40.0));
        let resp = ui
            .interact(r, egui::Id::unique(("float-menu", label)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() {
            painter.rect_filled(r, CornerRadius::same(10), Color32::from_white_alpha(14));
        }
        glyph(
            &painter,
            icons::square(pos2(r.left() + 14.0 + 10.0, r.center().y), 18.0),
            *g,
            Color32::WHITE,
        );
        painter.text(
            pos2(r.left() + 14.0 + 26.0, r.center().y),
            Align2::LEFT_CENTER,
            *label,
            font.clone(),
            Color32::WHITE,
        );
        if resp.clicked() {
            clicked = Some(i);
        }
        x += w;
    }
    clicked
}

/// 底部置中的深色提示條，可帶一到兩個動作字。回傳按到第幾個動作。
pub fn hint_bar(
    ui: &mut Ui,
    center_bottom: Pos2,
    text: &str,
    actions: &[&str],
    tone_error: bool,
) -> Option<usize> {
    let font = FontId::proportional(theme::LABEL_LARGE);
    let bold = FontId::new(theme::LABEL_LARGE, theme::bold());
    let tw = text_width(ui, text, &font);
    let aw: Vec<f32> = actions
        .iter()
        .map(|a| text_width(ui, a, &bold) + 20.0)
        .collect();
    let w = 18.0 + tw + aw.iter().sum::<f32>() + 14.0;
    let rect = Align2::CENTER_BOTTOM.anchor_size(center_bottom, vec2(w, 38.0));
    let (bg, fg, link) = if tone_error {
        (rgb(0xFFDAD6), rgb(0x410002), rgb(0xBA1A1A))
    } else {
        (rgb(0xE2E2E9), rgb(0x2E3036), LINK)
    };
    let painter = ui.painter().clone();
    painter.rect_filled(rect, CornerRadius::same(12), bg);
    painter.text(
        pos2(rect.left() + 18.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        font,
        fg,
    );
    let mut x = rect.left() + 18.0 + tw + 10.0;
    let mut clicked = None;
    for (i, (a, w)) in actions.iter().zip(&aw).enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.top() + 4.0), vec2(*w, 30.0));
        let resp = ui
            .interact(r, egui::Id::unique(("hint", *a)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() {
            painter.rect_filled(r, CornerRadius::same(8), link.gamma_multiply(0.12));
        }
        painter.text(r.center(), Align2::CENTER_CENTER, *a, bold.clone(), link);
        if resp.clicked() {
            clicked = Some(i);
        }
        x += w;
    }
    clicked
}

/// 左下角「按住 [空白鍵] 看原圖」。
pub fn space_hint(painter: &Painter, left_bottom: Pos2, verb: &str) {
    let font = FontId::proportional(theme::LABEL_LARGE);
    let a = painter.layout_no_wrap("按住".into(), font.clone(), MUTED.gamma_multiply(1.3));
    let k = painter.layout_no_wrap("空白鍵".into(), font.clone(), ON_SURFACE);
    let b = painter.layout_no_wrap(verb.to_string(), font, MUTED.gamma_multiply(1.3));
    let w = 18.0 + a.size().x + 8.0 + k.size().x + 16.0 + 8.0 + b.size().x + 18.0;
    let rect = Align2::LEFT_BOTTOM.anchor_size(left_bottom, vec2(w, 40.0));
    painter.rect_filled(rect, CornerRadius::same(20), TOOL);
    let mut x = rect.left() + 18.0;
    let cy = rect.center().y;
    let (aw, kw) = (a.size(), k.size());
    painter.galley(pos2(x, cy - aw.y / 2.0), a, Color32::WHITE);
    x += aw.x + 8.0;
    let key = Rect::from_min_size(pos2(x, cy - 12.0), vec2(kw.x + 16.0, 24.0));
    painter.rect_stroke(
        key,
        CornerRadius::same(6),
        Stroke::new(1.0, Color32::from_white_alpha(110)),
        StrokeKind::Inside,
    );
    painter.galley(pos2(x + 8.0, cy - kw.y / 2.0), k, Color32::WHITE);
    x += kw.x + 16.0 + 8.0;
    let bw = b.size();
    painter.galley(pos2(x, cy - bw.y / 2.0), b, Color32::WHITE);
}

/// 拖曳開始的那一格用按下去的位置，不是現在的位置：拖得快時 egui 判定成拖曳的那一格，滑鼠已經離開按下的地方了。
pub fn press_origin(resp: &Response) -> Option<Pos2> {
    resp.ctx.input(|i| i.pointer.press_origin())
}

/// 透明的地方鋪棋盤格。
pub fn checker(painter: &Painter, rect: Rect) {
    painter.rect_filled(rect, CornerRadius::ZERO, rgb(0xD9DBE1));
    let cell = 12.0;
    let cols = (rect.width() / cell).ceil() as i32;
    let rows = (rect.height() / cell).ceil() as i32;
    let dark = rgb(0xB9BCC4);
    for r in 0..rows {
        for c in 0..cols {
            if (r + c) % 2 == 0 {
                continue;
            }
            let min = rect.min + vec2(c as f32 * cell, r as f32 * cell);
            let cr = Rect::from_min_size(min, vec2(cell, cell)).intersect(rect);
            painter.rect_filled(cr, CornerRadius::ZERO, dark);
        }
    }
}
