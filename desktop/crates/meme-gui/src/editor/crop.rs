//! 編輯器-04：裁切與旋轉。拖四角或四邊調範圍、拖框內移動、九宮格；刻度盤微調 ±45°；比例一排；
//! 上方轉 90°、左右翻、上下翻、重設。按「完成」才記成一筆 `Crop`。文字圖層疊在最後，這裡不畫。

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Key, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use meme_core::edit::{Aspect, Crop, NRect};

use super::chrome::{self, Glyph, Pill};
use super::logic::{CropDraft, CropGrip, Frac, View};
use super::preview::{self, color_image};
use super::{Editor, Outcome, Tool};
use crate::app::App;
use crate::icons::Icon;
use crate::theme;

pub struct CropState {
    pub draft: CropDraft,
    drag: Option<(CropGrip, Frac, Pos2)>,
    angle_drag: Option<(f32, f32)>,
    /// 轉過、翻過、微調過角度的整張圖（還沒切），跟算它用的那份設定。
    shown: Option<(Crop, TextureHandle)>,
}

const ASPECTS: [(Aspect, &str); 7] = [
    (Aspect::Original, "原圖"),
    (Aspect::Free, "自由"),
    (Aspect::Square, "1:1"),
    (Aspect::Portrait4x5, "4:5"),
    (Aspect::Story9x16, "9:16"),
    (Aspect::Wide16x9, "16:9"),
    (Aspect::Photo4x3, "4:3"),
];

fn aspect_glyph(a: Aspect) -> Glyph {
    match a {
        Aspect::Original => Glyph::Base(Icon::Image),
        Aspect::Free => Glyph::Free,
        other => {
            let (w, h) = other.ratio().unwrap_or((1, 1));
            Glyph::Ratio(w.min(16) as u8, h.min(16) as u8)
        }
    }
}

/// 滑鼠在裁切框的哪裡：角優先，再來是邊，框內是移動。
fn grip_at(r: Rect, p: Pos2) -> Option<CropGrip> {
    let near = 16.0;
    let corners = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ];
    if let Some(i) = corners.iter().position(|c| c.distance(p) <= near) {
        return Some(CropGrip::Corner(i as u8));
    }
    let inside_y = p.y > r.top() && p.y < r.bottom();
    let inside_x = p.x > r.left() && p.x < r.right();
    if inside_y && (p.x - r.left()).abs() <= near {
        return Some(CropGrip::Left);
    }
    if inside_y && (p.x - r.right()).abs() <= near {
        return Some(CropGrip::Right);
    }
    if inside_x && (p.y - r.top()).abs() <= near {
        return Some(CropGrip::Top);
    }
    if inside_x && (p.y - r.bottom()).abs() <= near {
        return Some(CropGrip::Bottom);
    }
    r.contains(p).then_some(CropGrip::Inside)
}

impl Editor {
    pub(super) fn open_crop(&mut self) {
        self.selected = None;
        self.note = None;
        self.tool = Tool::Crop(CropState {
            draft: CropDraft::new(self.preview.size),
            drag: None,
            angle_drag: None,
            shown: None,
        });
    }

    pub(super) fn crop_screen(&mut self, app: &mut App, ui: &mut Ui, full: Rect) -> Outcome {
        let ctx = ui.ctx().clone();
        let Tool::Crop(mut st) = std::mem::replace(&mut self.tool, Tool::Idle) else {
            return Outcome::Stay;
        };
        let geometry = Crop {
            rect: NRect::FULL,
            aspect: Aspect::Original,
            ..st.draft.crop.clone()
        };
        if st.shown.as_ref().is_none_or(|(c, _)| *c != geometry) {
            let img = meme_core::render::crop(&self.preview.still, &geometry)
                .unwrap_or_else(|_| self.preview.still.clone());
            let tex = match st.shown.take() {
                Some((_, mut t)) => {
                    t.set(color_image(&img), TextureOptions::LINEAR);
                    t
                }
                None => ctx.load_texture("editor-crop", color_image(&img), TextureOptions::LINEAR),
            };
            st.shown = Some((geometry, tex));
        }
        let stage = Rect::from_min_max(full.min + vec2(200.0, 96.0), full.max - vec2(200.0, 210.0));
        let view = View::fit(stage, st.draft.img);
        let painter = ui.painter().clone();
        chrome::checker(&painter, view.rect);
        if let Some((_, tex)) = &st.shown {
            preview::paint_texture(&painter, tex, view.rect, Color32::WHITE);
        }
        let r = view.rect_of(st.draft.rect());
        let dim = chrome::DIM;
        for band in [
            Rect::from_min_max(view.rect.min, pos2(view.rect.right(), r.top())),
            Rect::from_min_max(pos2(view.rect.left(), r.bottom()), view.rect.max),
            Rect::from_min_max(pos2(view.rect.left(), r.top()), pos2(r.left(), r.bottom())),
            Rect::from_min_max(
                pos2(r.right(), r.top()),
                pos2(view.rect.right(), r.bottom()),
            ),
        ] {
            painter.rect_filled(band, CornerRadius::ZERO, dim);
        }
        let thin = Stroke::new(1.0, Color32::from_white_alpha(150));
        for k in 1..3 {
            let fx = r.left() + r.width() * k as f32 / 3.0;
            let fy = r.top() + r.height() * k as f32 / 3.0;
            painter.line_segment([pos2(fx, r.top()), pos2(fx, r.bottom())], thin);
            painter.line_segment([pos2(r.left(), fy), pos2(r.right(), fy)], thin);
        }
        painter.rect_stroke(
            r,
            CornerRadius::ZERO,
            Stroke::new(2.0, Color32::WHITE),
            StrokeKind::Middle,
        );
        let arm = 22.0;
        let thick = Stroke::new(5.0, Color32::WHITE);
        for (c, sx, sy) in [
            (r.left_top(), 1.0, 1.0),
            (r.right_top(), -1.0, 1.0),
            (r.right_bottom(), -1.0, -1.0),
            (r.left_bottom(), 1.0, -1.0),
        ] {
            painter.line_segment([c, c + vec2(arm * sx, 0.0)], thick);
            painter.line_segment([c, c + vec2(0.0, arm * sy)], thick);
        }

        let area = ui.interact(
            view.rect.expand(18.0),
            egui::Id::unique("crop-area"),
            Sense::drag(),
        );
        let hover = ui.input(|i| i.pointer.hover_pos());
        if let Some(g) = hover.and_then(|p| grip_at(r, p)) {
            area.ctx.set_cursor_icon(match g {
                CropGrip::Corner(0 | 2) => egui::CursorIcon::ResizeNwSe,
                CropGrip::Corner(_) => egui::CursorIcon::ResizeNeSw,
                CropGrip::Left | CropGrip::Right => egui::CursorIcon::ResizeHorizontal,
                CropGrip::Top | CropGrip::Bottom => egui::CursorIcon::ResizeVertical,
                CropGrip::Inside => egui::CursorIcon::Grab,
            });
        }
        if area.drag_started()
            && let Some(p) = chrome::press_origin(&area)
            && let Some(g) = grip_at(r, p)
        {
            st.drag = Some((g, st.draft.rect(), p));
        }
        if area.dragged()
            && let (Some(p), Some((g, start, from))) = (area.interact_pointer_pos(), st.drag)
        {
            let d = p - from;
            st.draft.drag(
                start,
                g,
                [d.x / view.rect.width(), d.y / view.rect.height()],
            );
        }
        if area.drag_stopped() {
            st.drag = None;
        }

        let mut out = Outcome::Stay;
        let mut done = false;
        let mut cancel = false;
        let y = full.top() + 24.0;
        if chrome::pill(
            ui,
            (pos2(full.left() + 24.0, y - 2.0), Align2::LEFT_TOP),
            Pill::Tool,
            None,
            "取消",
            None,
            true,
        )
        .clicked()
        {
            cancel = true;
        }
        if chrome::pill(
            ui,
            (pos2(full.right() - 24.0, y - 2.0), Align2::RIGHT_TOP),
            Pill::White,
            None,
            "完成",
            None,
            true,
        )
        .clicked()
        {
            done = true;
        }
        let c = full.center().x;
        let buttons = [
            (Glyph::RotateLeft, "往左轉 90°"),
            (Glyph::FlipH, "左右翻"),
            (Glyph::FlipV, "上下翻"),
        ];
        let x0 = c - 120.0;
        for (i, (g, tip)) in buttons.iter().enumerate() {
            let rect = Rect::from_min_size(pos2(x0 + 46.0 * i as f32, y), vec2(40.0, 40.0));
            if chrome::round(ui, rect, *g, tip, false, true).clicked() {
                match i {
                    0 => st.draft.rotate_left(),
                    1 => st.draft.flip_h(),
                    _ => st.draft.flip_v(),
                }
            }
        }
        if chrome::pill(
            ui,
            (pos2(x0 + 46.0 * 3.0, y - 2.0), Align2::LEFT_TOP),
            Pill::Tool,
            None,
            "重設",
            None,
            true,
        )
        .clicked()
        {
            st.draft.reset();
        }

        self.angle_dial(ui, &mut st, full);
        aspect_row(ui, &mut st, full);

        let (esc, enter) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::Escape),
                i.consume_key(egui::Modifiers::NONE, Key::Enter),
            )
        });
        cancel |= esc;
        done |= enter;
        if done {
            if let Some(op) = st.draft.finish() {
                self.push(app, op);
            }
            return out;
        }
        if cancel {
            out = Outcome::Stay;
            return out;
        }
        self.tool = Tool::Crop(st);
        out
    }

    /// 刻度盤：左右拖微調角度，正中間的藍線是目前的角度；點兩下歸零。
    fn angle_dial(&self, ui: &mut Ui, st: &mut CropState, full: Rect) {
        let center = pos2(full.center().x, full.bottom() - 150.0);
        let width = 400.0;
        let per_degree = width / 90.0;
        let rect = Rect::from_center_size(center, vec2(width + 20.0, 56.0));
        let resp = ui
            .interact(
                rect,
                egui::Id::unique("angle-dial"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
            .on_hover_text("左右拖微調角度，點兩下歸零");
        let angle = st.draft.crop.angle.get();
        if resp.drag_started()
            && let Some(p) = chrome::press_origin(&resp)
        {
            st.angle_drag = Some((angle, p.x));
        }
        if resp.dragged()
            && let (Some(p), Some((a0, x0))) = (resp.interact_pointer_pos(), st.angle_drag)
        {
            st.draft.set_angle(a0 - (p.x - x0) / per_degree);
        }
        if resp.drag_stopped() {
            st.angle_drag = None;
        }
        if resp.double_clicked() {
            st.draft.set_angle(0.0);
        }
        let painter = ui.painter();
        let angle = st.draft.crop.angle.get();
        let clip = Rect::from_center_size(center, vec2(width, 40.0));
        let painter = painter.with_clip_rect(clip);
        for d in (-90..=90).step_by(3) {
            let x = center.x + (d as f32 - angle) * per_degree;
            let major = d % 15 == 0;
            let h = if major { 22.0 } else { 14.0 };
            let top = center.y - 18.0 + (22.0 - h) / 2.0;
            let fade = 1.0 - ((x - center.x).abs() / (width / 2.0)).min(1.0) * 0.7;
            painter.line_segment(
                [pos2(x, top), pos2(x, top + h)],
                Stroke::new(
                    if major { 2.0 } else { 1.2 },
                    Color32::from_white_alpha((200.0 * fade) as u8),
                ),
            );
        }
        let painter = ui.painter();
        painter.line_segment(
            [
                pos2(center.x, center.y - 22.0),
                pos2(center.x, center.y + 6.0),
            ],
            Stroke::new(3.0, chrome::PRIMARY),
        );
        painter.text(
            pos2(center.x, center.y + 22.0),
            Align2::CENTER_CENTER,
            format!("{}°", angle.round() as i32),
            FontId::proportional(theme::BODY),
            Color32::WHITE,
        );
    }
}

/// 比例一排：原圖、自由、1:1、4:5、9:16、16:9、4:3。
fn aspect_row(ui: &mut Ui, st: &mut CropState, full: Rect) {
    let font = FontId::proportional(theme::BODY);
    let widths: Vec<f32> = ASPECTS
        .iter()
        .map(|(_, l)| 16.0 + 22.0 + 6.0 + chrome::text_width(ui, l, &font) + 18.0)
        .collect();
    let gap = 10.0;
    let total = widths.iter().sum::<f32>() + gap * (ASPECTS.len() - 1) as f32;
    let mut x = full.center().x - total / 2.0;
    let y = full.bottom() - 44.0;
    for ((a, label), w) in ASPECTS.iter().zip(&widths) {
        let rect = Rect::from_min_size(pos2(x, y - 22.0), vec2(*w, 44.0));
        let on = st.draft.crop.aspect == *a;
        let f = font.clone();
        let resp = chrome::option_pill(ui, rect, ("aspect", *label), on, true, |p, r, fg| {
            chrome::glyph(
                p,
                crate::icons::square(pos2(r.left() + 16.0 + 11.0, r.center().y), 20.0),
                aspect_glyph(*a),
                fg,
            );
            p.text(
                pos2(r.left() + 16.0 + 28.0, r.center().y),
                Align2::LEFT_CENTER,
                *label,
                f,
                fg,
            );
        });
        if resp.clicked() {
            st.draft.set_aspect(*a);
        }
        x += w + gap;
    }
}
