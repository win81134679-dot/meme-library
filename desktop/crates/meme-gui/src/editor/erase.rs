//! 編輯器-08：去掉原本的字。「自動找字」用 OCR 認到的字框，點框選或不選；OCR 沒框到的切到「筆刷」直接塗。
//! 按「去掉選中的…」記成一筆 `Erase`，回主畫面並提示補得乾不乾淨（編輯器-09）。

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Key, Rect, Sense, Shape, Stroke, StrokeKind, Ui,
    pos2, vec2,
};
use meme_core::edit::{EditOp, RasterOp};
use meme_core::model::OcrText;

use super::chrome::{self, Glyph, Pill};
use super::logic::{EraseDraft, View};
use super::{Editor, EraseNote, Outcome, Tool};
use crate::app::App;
use crate::icons::{self, Icon};
use crate::theme;

const BRUSHES: [(f32, &str); 3] = [(0.015, "細"), (0.03, "中"), (0.06, "粗")];

impl Editor {
    /// 自動找字只在字框對得上時給：底圖是單張、之前沒裁切過（裁切後 OCR 的座標就不準了）。
    fn erase_boxes(&self) -> (Vec<[f32; 4]>, Option<&'static str>) {
        let cropped = self
            .session
            .scene()
            .raster
            .iter()
            .any(|r| matches!(r, RasterOp::Crop(_)));
        if cropped {
            return (Vec::new(), Some("裁切過的圖對不上原本的字框，請用筆刷塗"));
        }
        match self.ocr_state {
            OcrText::NotRun => (Vec::new(), Some("這張還沒認過字，請用筆刷塗")),
            OcrText::Empty => (Vec::new(), Some("這張圖上沒認到字，請用筆刷塗")),
            OcrText::Text(_) => (self.ocr.clone(), None),
        }
    }

    pub(super) fn open_erase(&mut self) {
        self.selected = None;
        self.note = None;
        let (boxes, _) = self.erase_boxes();
        self.tool = Tool::Erase(EraseDraft::new(boxes));
    }

    pub(super) fn erase_screen(&mut self, app: &mut App, ui: &mut Ui, full: Rect) -> Outcome {
        let ctx = ui.ctx().clone();
        let Tool::Erase(mut d) = std::mem::replace(&mut self.tool, Tool::Idle) else {
            return Outcome::Stay;
        };
        let stage = Rect::from_min_max(full.min + vec2(200.0, 96.0), full.max - vec2(200.0, 110.0));
        let view = View::fit(stage, self.preview.size);
        let painter = ui.painter().clone();
        self.paint_scene(&ctx, &painter, &view, 0, None);
        let canvas = ui.interact(
            view.rect,
            egui::Id::unique("erase-canvas"),
            Sense::click_and_drag(),
        );

        if d.brush {
            if canvas.drag_started()
                && let Some(p) = chrome::press_origin(&canvas)
            {
                d.begin_stroke(view.to_norm(p));
            }
            if canvas.dragged()
                && let Some(p) = canvas.interact_pointer_pos()
            {
                d.extend_stroke(view.to_norm(p));
            }
            if canvas.clicked()
                && let Some(p) = canvas.interact_pointer_pos()
            {
                d.begin_stroke(view.to_norm(p));
            }
            canvas.on_hover_cursor(egui::CursorIcon::Crosshair);
        } else if canvas.clicked()
            && let Some(p) = canvas.interact_pointer_pos()
        {
            d.toggle_at(view.to_norm(p));
        }

        let short = view.rect.width().min(view.rect.height());
        for s in &d.strokes {
            let r = s.radius.get() * short;
            let pts: Vec<_> = s
                .points
                .iter()
                .map(|p| view.to_screen(p.x.get(), p.y.get()))
                .collect();
            let paint = Color32::from_rgba_unmultiplied(255, 90, 90, 120);
            if pts.len() == 1 {
                painter.circle_filled(pts[0], r, paint);
            } else {
                painter.add(Shape::line(pts.clone(), Stroke::new(r * 2.0, paint)));
                for p in [pts[0], pts[pts.len() - 1]] {
                    painter.circle_filled(p, r, paint);
                }
            }
        }
        if !d.brush {
            for (b, on) in &d.boxes {
                let r = view.rect_of(*b);
                let check = pos2(r.left() - 22.0, r.center().y);
                if *on {
                    painter.rect_filled(
                        r,
                        CornerRadius::same(4),
                        Color32::from_rgba_unmultiplied(59, 111, 216, 90),
                    );
                    painter.rect_stroke(
                        r,
                        CornerRadius::same(4),
                        Stroke::new(2.5, chrome::PRIMARY),
                        StrokeKind::Outside,
                    );
                    icons::check_badge(&painter, check, 12.0, chrome::PRIMARY, 1.0);
                } else {
                    crate::widgets::dashed_rect(&painter, r, 4.0, Stroke::new(2.0, Color32::WHITE));
                    painter.circle(
                        check,
                        11.0,
                        Color32::from_black_alpha(80),
                        Stroke::new(2.0, Color32::WHITE),
                    );
                }
            }
        }

        let mut cancel = false;
        let mut done = false;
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
        mode_switch(ui, &mut d, full);

        let (boxes, why_not) = self.erase_boxes();
        let n = d.selected();
        let hint = if d.brush {
            why_not
                .unwrap_or("在要去掉的字上塗；塗錯了按 Ctrl+Z 復原上一筆")
                .to_string()
        } else {
            format!(
                "找到 {} 段字，點框選要去掉的；沒框到的改用筆刷塗",
                boxes.len()
            )
        };
        let action = if d.brush && !d.strokes.is_empty() {
            "去掉塗到的地方".to_string()
        } else if !d.brush {
            format!("去掉選中的 {n} 段")
        } else {
            String::new()
        };
        let bottom = full.bottom() - 22.0;
        let font = FontId::proportional(theme::LABEL_LARGE);
        let tw = chrome::text_width(ui, &hint, &font) + 40.0;
        let aw = if action.is_empty() {
            0.0
        } else {
            chrome::text_width(ui, &action, &FontId::new(theme::BODY, theme::bold())) + 40.0 + 14.0
        };
        let left = full.center().x - (tw + aw) / 2.0;
        let hint_rect = Rect::from_min_size(pos2(left, bottom - 44.0), vec2(tw, 44.0));
        painter.rect_filled(hint_rect, CornerRadius::same(22), chrome::TOOL);
        painter.text(
            hint_rect.center(),
            Align2::CENTER_CENTER,
            &hint,
            font,
            Color32::from_white_alpha(225),
        );
        if d.brush {
            brush_sizes(ui, &mut d, pos2(full.left() + 24.0, bottom));
        }
        let mut apply = false;
        if !action.is_empty() {
            let enabled = d.mask().is_some();
            if chrome::pill(
                ui,
                (pos2(hint_rect.right() + 14.0, bottom), Align2::LEFT_BOTTOM),
                Pill::Primary,
                None,
                &action,
                None,
                enabled,
            )
            .clicked()
            {
                apply = true;
            }
        }

        let (esc, undo) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::Escape),
                i.consume_key(egui::Modifiers::COMMAND, Key::Z),
            )
        });
        if undo && d.brush {
            d.strokes.pop();
        }
        if esc || cancel {
            return Outcome::Stay;
        }
        if apply || done {
            if let Some(mask) = d.mask() {
                let mut probe = self.preview.still.clone();
                let report = meme_core::render::erase(&mut probe, &mask);
                self.push(app, EditOp::Erase(mask));
                let done = match (d.selected(), d.strokes.is_empty()) {
                    (0, _) => "已去掉塗到的地方".to_string(),
                    (n, true) => format!("已去掉 {n} 段字"),
                    (n, false) => format!("已去掉 {n} 段字和塗到的地方"),
                };
                self.note = Some(EraseNote {
                    clean: report.clean(),
                    bounds: d.bounds(),
                    done,
                });
            }
            return Outcome::Stay;
        }
        self.tool = Tool::Erase(d);
        Outcome::Stay
    }
}

/// 上方「自動找字｜筆刷」切換。
fn mode_switch(ui: &mut Ui, d: &mut EraseDraft, full: Rect) {
    let font = FontId::new(theme::BODY, theme::bold());
    let items = [
        (Glyph::Base(Icon::Scan), "自動找字"),
        (Glyph::Brush, "筆刷"),
    ];
    let widths: Vec<f32> = items
        .iter()
        .map(|(_, l)| 18.0 + 22.0 + 6.0 + chrome::text_width(ui, l, &font) + 22.0)
        .collect();
    let total = widths.iter().sum::<f32>() + 8.0;
    let track = Rect::from_center_size(pos2(full.center().x, full.top() + 44.0), vec2(total, 52.0));
    ui.painter()
        .rect_filled(track, CornerRadius::same(26), chrome::TOOL);
    let mut x = track.left() + 4.0;
    for (i, ((g, label), w)) in items.iter().zip(&widths).enumerate() {
        let r = Rect::from_min_size(pos2(x, track.top() + 4.0), vec2(*w, 44.0));
        let on = d.brush == (i == 1);
        let f = font.clone();
        if chrome::option_pill(ui, r, ("erase-mode", *label), on, true, |p, r, fg| {
            chrome::glyph(
                p,
                icons::square(pos2(r.left() + 18.0 + 11.0, r.center().y), 20.0),
                *g,
                fg,
            );
            p.text(
                pos2(r.left() + 18.0 + 28.0, r.center().y),
                Align2::LEFT_CENTER,
                *label,
                f,
                fg,
            );
        })
        .clicked()
        {
            d.brush = i == 1;
        }
        x += w;
    }
}

fn brush_sizes(ui: &mut Ui, d: &mut EraseDraft, left_bottom: egui::Pos2) {
    for (i, (r, label)) in BRUSHES.iter().enumerate() {
        let rect = Rect::from_min_size(
            pos2(left_bottom.x + 52.0 * i as f32, left_bottom.y - 44.0),
            vec2(44.0, 44.0),
        );
        let on = (d.radius - r).abs() < 1e-4;
        let resp = chrome::option_pill(ui, rect, ("brush", *label), on, true, |p, r, fg| {
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                *label,
                FontId::proportional(theme::BODY),
                fg,
            );
        });
        if resp.on_hover_text("筆刷粗細").clicked() {
            d.radius = *r;
        }
    }
}
