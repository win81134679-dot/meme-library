//! 第一次打開（庫是空的）：中間一個大拖放區，下面一行三個之後會常用的入口。不做教學精靈。

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Shape, Stroke, StrokeKind,
    Ui, pos2, vec2,
};

use crate::app::App;
use crate::icons::{self, Icon};
use crate::{theme, widgets};

pub fn draw(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let avail = ui.available_rect_before_wrap();
    let w = (avail.width() - 40.0).clamp(300.0, 780.0);
    let h = (avail.height() * 0.62).clamp(300.0, 380.0);
    let top = avail.top() + ((avail.height() - h - 70.0) * 0.45).max(8.0);
    let zone = Rect::from_min_size(pos2(avail.center().x - w / 2.0, top), vec2(w, h));
    ui.painter()
        .rect_filled(zone, CornerRadius::same(28), p.surface_low);
    widgets::dashed_rect(ui.painter(), zone, 28.0, Stroke::new(1.5, p.outline));

    let c = pos2(zone.center().x, zone.top() + 92.0);
    let card = |center: egui::Pos2, angle: f32, fill: Color32, stroke: Color32| {
        let half = vec2(52.0, 52.0);
        let rot = |v: egui::Vec2| {
            center
                + vec2(
                    v.x * angle.cos() - v.y * angle.sin(),
                    v.x * angle.sin() + v.y * angle.cos(),
                )
        };
        let pts = vec![
            rot(-half),
            rot(vec2(half.x, -half.y)),
            rot(half),
            rot(vec2(-half.x, half.y)),
        ];
        ui.painter()
            .add(Shape::convex_polygon(pts.clone(), fill, Stroke::NONE));
        let mut closed = pts;
        closed.push(closed[0]);
        ui.painter()
            .add(Shape::line(closed, Stroke::new(2.0, stroke)));
    };
    card(c + vec2(-40.0, 6.0), -0.22, p.surface, p.outline);
    card(c + vec2(40.0, 6.0), 0.22, p.surface, p.outline);
    let front = Rect::from_center_size(c - vec2(0.0, 4.0), vec2(96.0, 96.0));
    ui.painter()
        .rect_filled(front, CornerRadius::same(16), p.primary_container);
    ui.painter().rect_stroke(
        front,
        CornerRadius::same(16),
        Stroke::new(2.0, p.primary),
        StrokeKind::Inside,
    );
    icons::paint(
        ui.painter(),
        icons::square(front.center(), 36.0),
        Icon::Import,
        p.primary_text,
    );

    let title_y = c.y + 104.0;
    ui.painter().text(
        pos2(zone.center().x, title_y),
        Align2::CENTER_CENTER,
        "把梗圖拖進來",
        FontId::new(theme::HEADLINE + 2.0, theme::bold()),
        p.on_surface,
    );
    ui.painter().text(
        pos2(zone.center().x, title_y + 38.0),
        Align2::CENTER_CENTER,
        "也可以按 Ctrl+V 貼上剛複製的圖，或一次匯入整個資料夾",
        FontId::proportional(theme::BODY),
        p.on_surface_variant,
    );
    let buttons = Rect::from_center_size(pos2(zone.center().x, title_y + 92.0), vec2(330.0, 44.0));
    let mut folder = false;
    let mut paste = false;
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(buttons)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            folder = widgets::button(
                ui,
                widgets::Kind::Filled,
                Some(Icon::Folder),
                "匯入資料夾…",
                true,
            )
            .clicked();
            paste = widgets::button(
                ui,
                widgets::Kind::Tonal,
                Some(Icon::Copy),
                "從剪貼簿貼上",
                true,
            )
            .clicked();
        },
    );

    let hints = Rect::from_min_size(pos2(zone.left(), zone.bottom() + 22.0), vec2(w, 40.0));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(hints)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            let parts = [
                (
                    Icon::Keyboard,
                    "之後在任何程式按",
                    Some("Ctrl+Alt+M"),
                    "找圖",
                ),
                (Icon::Pointer, "檔案總管右鍵圖片 › 加入梗圖庫", None, ""),
                (Icon::Phone, "手機：到 設定 › 手機同步 配對", None, ""),
            ];
            let total: f32 = parts
                .iter()
                .map(|(_, a, k, b)| {
                    24.0 + 8.0
                        + widgets::text_width(ui, a, FontId::proportional(theme::LABEL_LARGE))
                        + k.map_or(0.0, |k| {
                            16.0 + widgets::text_width(ui, k, FontId::proportional(theme::CAPTION))
                                + 14.0
                        })
                        + widgets::text_width(ui, b, FontId::proportional(theme::LABEL_LARGE))
                })
                .sum::<f32>()
                + 2.0 * 40.0;
            ui.add_space(((w - total) / 2.0).max(0.0));
            for (i, (icon, a, k, b)) in parts.into_iter().enumerate() {
                if i > 0 {
                    ui.add_space(40.0);
                }
                let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                icons::paint(ui.painter(), r, icon, p.primary_text);
                ui.label(
                    RichText::new(a)
                        .size(theme::LABEL_LARGE)
                        .color(p.on_surface_variant),
                );
                if let Some(k) = k {
                    widgets::kbd_inline(ui, k);
                }
                if !b.is_empty() {
                    ui.label(
                        RichText::new(b)
                            .size(theme::LABEL_LARGE)
                            .color(p.on_surface_variant),
                    );
                }
            }
        },
    );
    if folder {
        app.import_folder();
    }
    if paste {
        app.paste_from_clipboard();
    }
}
