//! 對話框：很像的圖要怎麼處理、清空回收區的確認（唯一會跳確認的刪除）、匯入完成但有幾張沒匯入。

use eframe::egui::{self, CornerRadius, Margin, RichText, Sense, Stroke, Ui, vec2};
use meme_core::model::MemeId;

use crate::app::{App, Dialog};
use crate::import::{NearChoice, Progress};
use crate::layout;
use crate::thumbs::Key;
use crate::ui::detail::human_bytes;
use crate::{theme, widgets};

fn frame(ctx: &egui::Context) -> egui::Frame {
    let p = theme::palette(ctx);
    egui::Frame::new()
        .fill(p.surface_high)
        .corner_radius(CornerRadius::same(28))
        .inner_margin(Margin::same(24))
        .shadow(egui::Shadow {
            offset: [0, 8],
            blur: 28,
            spread: 0,
            color: egui::Color32::from_black_alpha(72),
        })
}

pub fn draw(app: &mut App, ctx: &egui::Context) {
    if let Some(prompt) = app.near.front().cloned() {
        near_dialog(app, ctx, prompt.new, prompt.existing, prompt.distance);
        return;
    }
    match &app.dialog {
        Some(Dialog::EmptyTrash(n)) => {
            let n = *n;
            empty_trash(app, ctx, n);
            return;
        }
        Some(Dialog::Unpair(d)) => {
            let d = d.clone();
            unpair(app, ctx, &d);
            return;
        }
        Some(Dialog::EditOcr(..)) => {
            edit_ocr(app, ctx);
            return;
        }
        None => {}
    }
    if let Some(report) = app.report.clone() {
        import_report(app, ctx, &report);
    }
}

pub fn empty_trash_body(ui: &mut Ui, n: usize, width: f32) -> (bool, bool) {
    let p = theme::palette(ui.ctx());
    ui.set_width(width);
    ui.label(
        RichText::new(format!("永久刪除 {n} 張？"))
            .family(theme::bold())
            .size(theme::HEADLINE)
            .color(p.on_surface),
    );
    ui.add_space(10.0);
    ui.label(
        RichText::new("刪掉就找不回來了。用這幾張改出來的新圖不會受影響。")
            .size(theme::LABEL_LARGE)
            .color(p.on_surface_variant),
    );
    ui.add_space(22.0);
    let mut cancel = false;
    let mut ok = false;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ok = widgets::button(ui, widgets::Kind::Danger, None, "永久刪除", true).clicked();
        cancel = widgets::button(ui, widgets::Kind::Text, None, "取消", true).clicked();
    });
    (cancel, ok)
}

fn empty_trash(app: &mut App, ctx: &egui::Context, n: usize) {
    let p = theme::palette(ctx);
    let r = egui::Modal::new(egui::Id::unique("empty-trash"))
        .frame(frame(ctx))
        .backdrop_color(p.scrim)
        .show(ctx, |ui| empty_trash_body(ui, n, 440.0));
    let (cancel, ok) = r.inner;
    if ok {
        app.dialog = None;
        app.empty_trash();
    } else if cancel || r.should_close() {
        app.dialog = None;
    }
}

/// 移除一台手機的確認：說清楚後果（要重新配對、它送來的圖留著）。
fn unpair(app: &mut App, ctx: &egui::Context, d: &meme_core::token::PairedDevice) {
    let p = theme::palette(ctx);
    let name = crate::app::device_label(&d.name).to_string();
    let r = egui::Modal::new(egui::Id::unique("unpair"))
        .frame(frame(ctx))
        .backdrop_color(p.scrim)
        .show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(
                RichText::new(format!("移除「{name}」？"))
                    .family(theme::bold())
                    .size(theme::HEADLINE)
                    .color(p.on_surface),
            );
            ui.add_space(10.0);
            ui.label(
                RichText::new(
                    "這支手機會立刻斷開，之後要在手機上重新配對才能同步。它已經送來的圖都留在庫裡。",
                )
                .size(theme::LABEL_LARGE)
                .color(p.on_surface_variant),
            );
            ui.add_space(22.0);
            let mut cancel = false;
            let mut ok = false;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ok = widgets::button(ui, widgets::Kind::Danger, None, "移除", true).clicked();
                cancel = widgets::button(ui, widgets::Kind::Text, None, "取消", true).clicked();
            });
            (cancel, ok)
        });
    let (cancel, ok) = r.inner;
    if ok {
        app.dialog = None;
        app.unpair_device(d);
    } else if cancel || r.should_close() {
        app.dialog = None;
    }
}

/// 手動修正「圖裡的字」（詳細面板的筆鈕）。
fn edit_ocr(app: &mut App, ctx: &egui::Context) {
    let p = theme::palette(ctx);
    let Some(Dialog::EditOcr(id, text)) = &mut app.dialog else {
        return;
    };
    let id = *id;
    let r = egui::Modal::new(egui::Id::unique("edit-ocr"))
        .frame(frame(ctx))
        .backdrop_color(p.scrim)
        .show(ctx, |ui| {
            ui.set_width(480.0);
            ui.label(
                RichText::new("修正圖裡的字")
                    .family(theme::bold())
                    .size(theme::HEADLINE)
                    .color(p.on_surface),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new("辨識錯的字改掉，搜尋就找得到。一行一段；只改這台電腦，不會同步。")
                    .size(theme::LABEL)
                    .color(p.on_surface_variant),
            );
            ui.add_space(10.0);
            egui::Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(2.0, p.primary))
                .corner_radius(CornerRadius::same(16))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    let resp = ui.add(
                        egui::TextEdit::multiline(text)
                            .id_salt("ocr-text")
                            .frame(egui::Frame::NONE)
                            .font(egui::FontId::proportional(theme::BODY))
                            .text_color(p.on_surface)
                            .desired_rows(4)
                            .desired_width(f32::INFINITY),
                    );
                    if !resp.has_focus() && ui.memory(|m| m.focused().is_none()) {
                        resp.request_focus();
                    }
                });
            ui.add_space(18.0);
            let mut cancel = false;
            let mut ok = false;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ok = widgets::button(ui, widgets::Kind::Filled, None, "儲存", true).clicked();
                cancel = widgets::button(ui, widgets::Kind::Text, None, "取消", true).clicked();
            });
            (cancel, ok)
        });
    let (cancel, ok) = r.inner;
    if ok {
        if let Some(Dialog::EditOcr(_, text)) = app.dialog.take() {
            app.set_ocr_text(id, &text);
        }
    } else if cancel || r.should_close() {
        app.dialog = None;
    }
}

fn picture(app: &mut App, ui: &mut Ui, id: MemeId, w: f32) -> Option<String> {
    let p = theme::palette(ui.ctx());
    let item = app
        .item(id)
        .cloned()
        .or_else(|| app.trash.iter().find(|i| i.id() == id).cloned());
    // 對話框其餘部分約 520 高：視窗矮的時候圖縮小，確定鈕才不會掉到視窗外。
    let h = (ui.ctx().content_rect().height() - 520.0).clamp(96.0, 200.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(16), p.surface_container);
    let item = item?;
    app.thumbs.want([app.thumb_request(&item, false)]);
    if let Some(tex) = app.thumbs.get(Key { id, big: false }) {
        egui::Image::from_texture((tex.id(), tex.size_vec2()))
            .corner_radius(CornerRadius::same(16))
            .paint_at(
                ui,
                layout::contain(rect, item.facts.width, item.facts.height),
            );
    }
    let f = &item.facts;
    Some(
        format!(
            "{} × {} · {:?} · {}",
            f.width,
            f.height,
            f.kind,
            human_bytes(f.bytes)
        )
        .replace("Png", "PNG")
        .replace("Jpeg", "JPEG")
        .replace("Webp", "WebP")
        .replace("Gif", "GIF"),
    )
}

fn near_dialog(app: &mut App, ctx: &egui::Context, new: MemeId, existing: MemeId, distance: u32) {
    let p = theme::palette(ctx);
    let similarity = 100 - (distance * 100 / 64).min(100);
    let new_px = app
        .item(new)
        .map(|i| u64::from(i.facts.width) * u64::from(i.facts.height))
        .unwrap_or(0);
    let old = app.item(existing).cloned();
    let old_px = old
        .as_ref()
        .map(|i| u64::from(i.facts.width) * u64::from(i.facts.height))
        .unwrap_or(0);
    let old_used = old.as_ref().map(|i| i.use_count).unwrap_or(0);
    let remaining = app.near.len().saturating_sub(1);
    let mut stop = false;
    let mut ok = false;
    egui::Modal::new(egui::Id::unique("near"))
        .frame(frame(ctx))
        .backdrop_color(p.scrim)
        .show(ctx, |ui| {
            ui.set_width(720.0);
            ui.label(
                RichText::new("這張跟庫裡的一張很像")
                    .family(theme::bold())
                    .size(theme::HEADLINE)
                    .color(p.on_surface),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "可能是同一張圖的不同版本（相似度 {similarity}%）。要怎麼處理？"
                ))
                .size(theme::BODY)
                .color(p.on_surface_variant),
            );
            ui.add_space(14.0);
            ui.columns(2, |cols| {
                for (k, (ui, (title, id, badge))) in cols
                    .iter_mut()
                    .zip([
                        (
                            "要匯入的",
                            new,
                            (new_px > old_px).then(|| "畫質較好".to_string()),
                        ),
                        (
                            "庫裡已有的",
                            existing,
                            (old_used > 0)
                                .then(|| format!("用過 {old_used} 次"))
                                .or_else(|| (old_px > new_px).then(|| "畫質較好".to_string())),
                        ),
                    ])
                    .enumerate()
                {
                    egui::Frame::new()
                        .fill(p.surface_low)
                        .corner_radius(CornerRadius::same(20))
                        .inner_margin(Margin::same(16))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(title)
                                        .family(theme::bold())
                                        .size(theme::LABEL_LARGE)
                                        .color(p.on_surface),
                                );
                                if let Some(b) = badge {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let good = k == 0 || b == "畫質較好";
                                            let (bg, fg) = if good && b == "畫質較好" {
                                                (p.success.gamma_multiply(0.14), p.success)
                                            } else {
                                                (p.secondary_container, p.on_secondary_container)
                                            };
                                            egui::Frame::new()
                                                .fill(bg)
                                                .corner_radius(CornerRadius::same(12))
                                                .inner_margin(Margin::symmetric(10, 3))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new(b)
                                                            .size(theme::CAPTION)
                                                            .color(fg),
                                                    );
                                                });
                                        },
                                    );
                                }
                            });
                            ui.add_space(8.0);
                            let w = ui.available_width();
                            if let Some(meta) = picture(app, ui, id, w) {
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(meta)
                                        .size(theme::CAPTION)
                                        .color(p.on_surface_variant),
                                );
                            }
                        });
                }
            });
            ui.add_space(14.0);
            for (choice, label, caption) in [
                (
                    NearChoice::ReplaceOld,
                    "用新的換掉舊的",
                    Some("保留舊的標籤、備註、收藏；舊的進回收區"),
                ),
                (NearChoice::KeepBoth, "兩張都留", None),
                (
                    NearChoice::SkipNew,
                    "不要匯入這張",
                    Some("新的這張進回收區"),
                ),
            ] {
                if widgets::radio(ui, app.near_choice == choice, label, caption).clicked() {
                    app.near_choice = choice;
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let same = if remaining > 0 {
                    format!("剩下 {remaining} 張相似的也這樣處理")
                } else {
                    "這次匯入之後相似的也這樣處理".to_string()
                };
                widgets::check(ui, &mut app.near_same_for_rest, &same);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ok = widgets::button(ui, widgets::Kind::Filled, None, "確定", true).clicked();
                    if app.job.is_some() {
                        stop = widgets::button(ui, widgets::Kind::Text, None, "停止匯入", true)
                            .clicked();
                    }
                });
            });
        });
    if ok {
        app.answer_near();
    }
    if stop {
        app.answer_near();
        app.stop_job();
    }
}

pub fn report_body(ui: &mut Ui, r: &Progress, width: f32) -> (bool, bool) {
    let p = theme::palette(ui.ctx());
    ui.set_width(width);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
        crate::icons::paint(ui.painter(), rect, crate::icons::Icon::Check, p.success);
        ui.label(
            RichText::new(format!(
                "新增 {} 張，{} 張沒匯入",
                r.added.len(),
                r.failed.len()
            ))
            .family(theme::bold())
            .size(theme::TITLE + 2.0)
            .color(p.on_surface),
        );
    });
    if !r.duplicates.is_empty() {
        ui.label(
            RichText::new(format!(
                "另有 {} 張本來就在庫裡，略過了",
                r.duplicates.len()
            ))
            .size(theme::LABEL)
            .color(p.on_surface_variant),
        );
    }
    ui.add_space(10.0);
    egui::ScrollArea::vertical()
        .max_height(220.0)
        .show(ui, |ui| {
            for f in &r.failed {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(&f.name)
                            .size(theme::LABEL_LARGE)
                            .color(p.on_surface),
                    );
                    ui.label(
                        RichText::new(format!("· {}", f.reason))
                            .size(theme::LABEL_LARGE)
                            .color(p.on_surface_variant),
                    );
                });
            }
        });
    ui.add_space(18.0);
    let mut ok = false;
    let mut reveal = false;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ok = widgets::button(ui, widgets::Kind::Tonal, None, "知道了", true).clicked();
        reveal = widgets::button(ui, widgets::Kind::Text, None, "複製清單", true).clicked();
    });
    (ok, reveal)
}

fn import_report(app: &mut App, ctx: &egui::Context, report: &Progress) {
    let p = theme::palette(ctx);
    let r = egui::Modal::new(egui::Id::unique("import-report"))
        .frame(frame(ctx))
        .backdrop_color(p.scrim)
        .show(ctx, |ui| report_body(ui, report, 480.0));
    let (ok, copy) = r.inner;
    if copy {
        let text: Vec<String> = report
            .failed
            .iter()
            .map(|f| format!("{}\t{}", f.name, f.reason))
            .collect();
        ctx.copy_text(text.join("\n"));
        app.notify("沒匯入的清單已複製");
    }
    if ok || r.should_close() {
        app.report = None;
    }
}
