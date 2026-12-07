//! 蓋在編輯器上的兩個對話框：另存新圖（編輯器-07）與關閉時捨棄修改（編輯器-10）。

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Margin, Rect, RichText, Sense, Stroke, StrokeKind,
    Ui, pos2, vec2,
};

use super::chrome::{self, Glyph};
use super::logic::{self, View};
use super::save::{Format, SaveForm};
use super::{Editor, Modal, Outcome};
use crate::app::App;
use crate::icons::{self, Icon};
use crate::theme;

fn frame() -> egui::Frame {
    egui::Frame::new()
        .fill(chrome::SHEET)
        .corner_radius(CornerRadius::same(28))
        .inner_margin(Margin::same(24))
        .shadow(egui::Shadow {
            offset: [0, 10],
            blur: 32,
            spread: 0,
            color: Color32::from_black_alpha(110),
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Btn {
    Primary,
    Tool,
    Danger,
}

/// 對話框裡排在版面上的膠囊按鈕（44px）。
fn button(ui: &mut Ui, kind: Btn, icon: Option<Glyph>, label: &str) -> egui::Response {
    let font = FontId::new(theme::BODY, theme::bold());
    let w = 22.0 + icon.map_or(0.0, |_| 28.0) + chrome::text_width(ui, label, &font) + 22.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hover = |c: Color32| {
        if resp.hovered() {
            crate::widgets::blend(c, Color32::WHITE, 0.10)
        } else {
            c
        }
    };
    let (bg, fg) = match kind {
        Btn::Primary => (hover(chrome::PRIMARY), Color32::WHITE),
        Btn::Tool => (hover(Color32::from_rgb(0x33, 0x35, 0x3B)), Color32::WHITE),
        Btn::Danger => (
            if resp.hovered() {
                Color32::from_white_alpha(14)
            } else {
                Color32::TRANSPARENT
            },
            chrome::ERROR,
        ),
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(22), bg);
    let mut x = rect.left() + 22.0;
    if let Some(g) = icon {
        chrome::glyph(
            p,
            icons::square(pos2(x + 10.0, rect.center().y), 20.0),
            g,
            fg,
        );
        x += 28.0;
    }
    p.text(
        pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );
    resp
}

fn row_label(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(96.0, 36.0), Sense::hover());
    ui.painter().text(
        pos2(r.left(), r.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(theme::BODY),
        chrome::MUTED,
    );
}

fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 13.0), Sense::hover());
    ui.painter().line_segment(
        [pos2(r.left(), r.center().y), pos2(r.right(), r.center().y)],
        Stroke::new(1.0, Color32::from_white_alpha(22)),
    );
}

fn toggle(ui: &mut Ui, on: &mut bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(52.0, 32.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        *on = !*on;
    }
    let p = ui.painter();
    let (track, knob, kx) = if *on {
        (
            Color32::from_rgb(0xB1, 0xC5, 0xFF),
            Color32::from_rgb(0x00, 0x2C, 0x71),
            rect.right() - 16.0,
        )
    } else {
        (
            Color32::from_rgb(0x33, 0x35, 0x3A),
            Color32::from_rgb(0x8E, 0x90, 0x99),
            rect.left() + 16.0,
        )
    };
    p.rect_filled(rect, CornerRadius::same(16), track);
    p.circle_filled(
        pos2(kx, rect.center().y),
        if *on { 12.0 } else { 8.0 },
        knob,
    );
    resp
}

impl Editor {
    pub(super) fn modal_ui(&mut self, app: &mut App, ctx: &egui::Context) -> Option<Outcome> {
        match std::mem::replace(&mut self.modal, Modal::None) {
            Modal::None => None,
            Modal::Saving(job) => match job.poll() {
                Some(result) => {
                    let copy_after = job.copy_after;
                    Some(self.saved(app, result, copy_after))
                }
                None => {
                    self.modal = Modal::Saving(job);
                    None
                }
            },
            Modal::Save(mut form) => {
                let mut result = None;
                let resp = egui::Modal::new(egui::Id::unique("editor-save"))
                    .frame(frame())
                    .backdrop_color(chrome::DIM)
                    .show(ctx, |ui| self.save_body(ui, &mut form));
                match resp.inner {
                    Some(true) => result = Some(self.save(app, &form)),
                    Some(false) => {}
                    None if resp.should_close() && !form.adding_tag => {}
                    None => self.modal = Modal::Save(form),
                }
                result
            }
            Modal::Discard(exit) => {
                let prompt = logic::discard_prompt(&self.session, &self.opened).unwrap_or_default();
                let resp = egui::Modal::new(egui::Id::unique("editor-discard"))
                    .frame(frame())
                    .backdrop_color(chrome::DIM)
                    .show(ctx, |ui| discard_body(ui, &prompt));
                match resp.inner {
                    Some(0) => Some(Outcome::Close(exit)),
                    Some(2) => {
                        self.modal = Modal::Save(self.save_form(app));
                        None
                    }
                    Some(_) => None,
                    None if resp.should_close() => None,
                    None => {
                        self.modal = Modal::Discard(exit);
                        None
                    }
                }
            }
        }
    }

    /// 另存畫面：左邊預覽，右邊標籤、備註、格式、存好後順便複製。回傳 `Some(true)` 存、`Some(false)` 繼續改。
    fn save_body(&mut self, ui: &mut Ui, form: &mut SaveForm) -> Option<bool> {
        let ctx = ui.ctx().clone();
        let mut out = None;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let (box_rect, _) = ui.allocate_exact_size(vec2(300.0, 270.0), Sense::hover());
            let view = View::fit(box_rect, self.preview.size);
            let painter = ui.painter().with_clip_rect(view.rect);
            let frame = self.current_frame();
            self.paint_scene(&ctx, &painter, &view, frame, None);
            ui.add_space(24.0);
            ui.vertical(|ui| {
                ui.set_width(460.0);
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                ui.label(
                    RichText::new("另存成新的一張")
                        .family(theme::bold())
                        .size(theme::HEADLINE + 4.0)
                        .color(Color32::WHITE),
                );
                ui.label(
                    RichText::new("原圖不會被改；新圖會連到原圖，在詳細面板的「改過的版本」看得到")
                        .size(theme::LABEL_LARGE)
                        .color(chrome::MUTED),
                );
                divider(ui);
                ui.horizontal_wrapped(|ui| {
                    row_label(ui, "標籤");
                    tag_row(ui, form);
                });
                divider(ui);
                ui.horizontal(|ui| {
                    row_label(ui, "備註");
                    let (field, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
                    ui.painter().rect_stroke(
                        field,
                        CornerRadius::same(22),
                        Stroke::new(1.0, Color32::from_white_alpha(70)),
                        StrokeKind::Inside,
                    );
                    ui.put(
                        field.shrink2(vec2(18.0, 11.0)),
                        egui::TextEdit::singleline(&mut form.note)
                            .frame(egui::Frame::NONE)
                            .margin(Margin::ZERO)
                            .text_color(Color32::WHITE)
                            .font(FontId::proportional(theme::BODY)),
                    );
                });
                divider(ui);
                ui.horizontal(|ui| {
                    row_label(ui, "格式");
                    self.format_switch(ui, form);
                });
                divider(ui);
                ui.horizontal(|ui| {
                    row_label(ui, "存好後");
                    ui.label(
                        RichText::new("順便複製，可以直接貼")
                            .size(theme::BODY)
                            .color(Color32::WHITE),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        toggle(ui, &mut form.copy_after);
                    });
                });
                ui.add_space(14.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let label = if form.copy_after {
                        "另存並複製"
                    } else {
                        "另存"
                    };
                    if button(ui, Btn::Primary, Some(Glyph::Base(Icon::Check)), label).clicked() {
                        out = Some(true);
                    }
                    if button(ui, Btn::Tool, None, "繼續改").clicked() {
                        out = Some(false);
                    }
                });
            });
        });
        if out.is_none()
            && !form.adding_tag
            && ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.command)
        {
            out = Some(true);
        }
        out
    }

    fn format_switch(&self, ui: &mut Ui, form: &mut SaveForm) {
        let animated = self.preview.animated();
        let auto = if animated {
            "自動（GIF）"
        } else {
            "自動（PNG）"
        };
        let items = [
            (Format::Auto, auto, true),
            (Format::Jpeg, "JPEG", true),
            (Format::Gif, "GIF", animated),
        ];
        let font = FontId::proportional(theme::BODY);
        let widths: Vec<f32> = items
            .iter()
            .map(|(_, l, _)| chrome::text_width(ui, l, &font) + 36.0)
            .collect();
        let total = widths.iter().sum::<f32>() + 8.0;
        let (track, _) = ui.allocate_exact_size(vec2(total, 44.0), Sense::hover());
        ui.painter().rect_filled(
            track,
            CornerRadius::same(22),
            Color32::from_rgb(0x2A, 0x2C, 0x32),
        );
        let mut x = track.left() + 4.0;
        for ((f, label, enabled), w) in items.iter().zip(&widths) {
            let r = Rect::from_min_size(pos2(x, track.top() + 4.0), vec2(*w, 36.0));
            let on = form.format == *f;
            let resp = ui.interact(
                r,
                egui::Id::unique(("format", *label)),
                if *enabled {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            let resp = if *enabled {
                resp
            } else {
                resp.on_hover_text("靜態圖不能存成 GIF")
            };
            if on {
                ui.painter().rect_filled(
                    r,
                    CornerRadius::same(18),
                    Color32::from_rgb(0x3F, 0x47, 0x59),
                );
            }
            let fg = match (on, enabled) {
                (true, _) => Color32::from_rgb(0xDC, 0xE2, 0xF9),
                (false, true) => Color32::from_white_alpha(220),
                (false, false) => Color32::from_white_alpha(70),
            };
            let f2 = if on {
                FontId::new(theme::BODY, theme::bold())
            } else {
                font.clone()
            };
            ui.painter()
                .text(r.center(), Align2::CENTER_CENTER, *label, f2, fg);
            if resp.clicked() {
                form.format = *f;
            }
            x += w;
        }
        let (w, h) = (
            (self.preview.size[0] as f32 * self.preview.to_full).round(),
            (self.preview.size[1] as f32 * self.preview.to_full).round(),
        );
        ui.add_space(16.0);
        ui.label(
            RichText::new(format!("{w}×{h}"))
                .size(theme::LABEL_LARGE)
                .color(chrome::MUTED),
        );
    }
}

/// 標籤一排：點一顆拿掉，「加標籤」打字按 Enter 加。
fn tag_row(ui: &mut Ui, form: &mut SaveForm) {
    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
    let font = FontId::proportional(theme::BODY);
    let mut remove = None;
    for (i, t) in form.tags.iter().enumerate() {
        let w = chrome::text_width(ui, t, &font) + 40.0;
        let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
        let resp = resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("拿掉這個標籤");
        let p = ui.painter();
        p.rect_stroke(
            r,
            CornerRadius::same(10),
            Stroke::new(
                1.0,
                Color32::from_white_alpha(if resp.hovered() { 140 } else { 80 }),
            ),
            StrokeKind::Inside,
        );
        p.text(
            pos2(r.left() + 14.0, r.center().y),
            Align2::LEFT_CENTER,
            t,
            font.clone(),
            Color32::WHITE,
        );
        icons::paint(
            p,
            icons::square(pos2(r.right() - 14.0, r.center().y), 12.0),
            Icon::Close,
            chrome::MUTED,
        );
        if resp.clicked() {
            remove = Some(i);
        }
    }
    if let Some(i) = remove {
        form.tags.remove(i);
    }
    if form.adding_tag {
        let resp = ui.add(
            egui::TextEdit::singleline(&mut form.tag_input)
                .desired_width(110.0)
                .hint_text("標籤名稱")
                .text_color(Color32::WHITE)
                .font(font.clone()),
        );
        resp.request_focus();
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let name = std::mem::take(&mut form.tag_input);
            form.add_tag(&name);
            form.adding_tag = false;
        } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            form.tag_input.clear();
            form.adding_tag = false;
        }
    } else {
        let w = chrome::text_width(ui, "加標籤", &font) + 54.0;
        let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let p = ui.painter();
        crate::widgets::dashed_rect(p, r, 10.0, Stroke::new(1.0, Color32::from_white_alpha(110)));
        icons::paint(
            p,
            icons::square(pos2(r.left() + 20.0, r.center().y), 16.0),
            Icon::Plus,
            Color32::from_rgb(0xB1, 0xC5, 0xFF),
        );
        p.text(
            pos2(r.left() + 34.0, r.center().y),
            Align2::LEFT_CENTER,
            "加標籤",
            font,
            Color32::from_rgb(0xB1, 0xC5, 0xFF),
        );
        if resp.clicked() {
            form.adding_tag = true;
        }
    }
}

/// 回傳按了哪顆：0 捨棄、1 繼續改、2 另存新圖。
fn discard_body(ui: &mut Ui, prompt: &str) -> Option<usize> {
    ui.set_width(480.0);
    ui.label(
        RichText::new("要捨棄這次的修改嗎？")
            .family(theme::bold())
            .size(theme::HEADLINE + 2.0)
            .color(Color32::WHITE),
    );
    ui.add_space(12.0);
    ui.label(
        RichText::new(prompt)
            .size(theme::BODY)
            .color(Color32::from_white_alpha(210)),
    );
    ui.add_space(26.0);
    let mut out = None;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        if button(ui, Btn::Primary, None, "另存新圖").clicked() {
            out = Some(2);
        }
        if button(ui, Btn::Tool, None, "繼續改").clicked() {
            out = Some(1);
        }
        if button(ui, Btn::Danger, None, "捨棄").clicked() {
            out = Some(0);
        }
    });
    out
}
