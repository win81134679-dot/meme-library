//! 右側 340px 的詳細面板：大圖、標籤、備註、命中的片段、圖裡的字、詳細資料、動作列。

use eframe::egui::{
    self, CornerRadius, FontId, Margin, RichText, Sense, Stroke, StrokeKind, Ui, vec2,
};
use meme_core::model::{MediaKind, OcrText, Source, Time};
use meme_core::search::Field;
use meme_core::tags::fold;

use crate::app::App;
use crate::icons::{self, Icon};
use crate::layout;
use crate::thumbs::Key;
use crate::{theme, widgets};

pub const WIDTH: f32 = 340.0;

pub fn panel(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let frame = egui::Frame::new()
        .fill(p.surface_low)
        .corner_radius(CornerRadius {
            nw: 24,
            ne: 0,
            sw: 0,
            se: 0,
        })
        .inner_margin(Margin {
            left: 18,
            right: 18,
            top: 16,
            bottom: 14,
        });
    egui::Panel::right("detail")
        .exact_size(WIDTH)
        .resizable(false)
        .show_separator_line(false)
        .frame(frame)
        .show(ui, |ui| {
            egui::Panel::bottom("detail-actions")
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(p.surface_low).inner_margin(Margin {
                    left: 0,
                    right: 0,
                    top: 10,
                    bottom: 0,
                }))
                .show(ui, |ui| {
                    let r = ui.max_rect();
                    ui.painter().hline(
                        r.x_range(),
                        r.top() - 4.0,
                        Stroke::new(1.0, p.outline_variant),
                    );
                    actions(app, ui)
                });
            egui::ScrollArea::vertical()
                .id_salt("detail-scroll")
                .auto_shrink(false)
                .show(ui, |ui| body(app, ui));
        });
}

fn header(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("詳細")
                .family(theme::bold())
                .size(theme::BODY)
                .color(p.on_surface),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::icon_button(ui, Icon::Close, "關閉（Esc）", false).clicked() {
                app.nav.back();
            }
            if widgets::icon_button(ui, Icon::ChevronRight, "下一張（→）", false).clicked()
                && let Some(id) = app.nav.selected()
            {
                let ids = super::wall::current_ids(app);
                if let Some(next) = ids
                    .iter()
                    .position(|x| *x == id)
                    .and_then(|i| ids.get(i + 1))
                {
                    app.nav.select(*next);
                }
            }
        });
    });
}

fn body(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    header(app, ui);
    ui.add_space(8.0);
    let Some(d) = &app.detail else { return };
    let id = d.id;
    let facts = d.meme.facts.clone();

    let w = ui.available_width();
    // 視窗矮時圖縮小，標籤與「加標籤」才不會一打開就被擠到底部動作列底下（要捲才看得到）。
    let tallest = (ui.ctx().content_rect().height() * 0.30).clamp(96.0, 200.0);
    let h = (w * facts.height as f32 / facts.width.max(1) as f32).clamp(96.0, tallest);
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let big = Key { id, big: true };
    let small = Key { id, big: false };
    if app.thumbs.get(big).is_none()
        && let Some(item) = app.item(id)
    {
        let reqs = vec![
            app.thumb_request(item, true),
            app.thumb_request(item, false),
        ];
        app.thumbs.want(reqs);
    }
    let tex = app.thumbs.get(big).or_else(|| app.thumbs.get(small));
    ui.painter()
        .rect_filled(rect, CornerRadius::same(16), p.surface_container);
    if let Some(tex) = tex {
        egui::Image::from_texture((tex.id(), tex.size_vec2()))
            .corner_radius(CornerRadius::same(16))
            .paint_at(ui, layout::contain(rect, facts.width, facts.height));
    }

    let terms: Vec<String> = query_needles(app);
    let hits = app.hits.get(&id).cloned().unwrap_or_default();
    let Some(d) = &mut app.detail else { return };

    ui.add_space(14.0);
    widgets::section_label(ui, "標籤");
    ui.add_space(2.0);
    let mut remove: Option<String> = None;
    let mut add: Option<String> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for tag in d.meme.tags.iter() {
            let name = tag.as_str();
            let hit = terms.iter().any(|t| fold(name).contains(t.as_str()));
            let (_, x) = widgets::tag_chip(ui, name, hit);
            if x {
                remove = Some(name.to_string());
            }
        }
        if d.adding_tag {
            let r = widgets::text_field(ui, "new-tag", &mut d.tag_input, "標籤名稱", false, 150.0);
            if !r.has_focus() && !r.lost_focus() {
                r.request_focus();
            }
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if enter && !d.tag_input.trim().is_empty() {
                add = Some(std::mem::take(&mut d.tag_input));
                r.request_focus();
            } else if r.lost_focus() {
                d.adding_tag = false;
                d.tag_input.clear();
            }
        } else if widgets::add_chip(ui, "加標籤").clicked() {
            d.adding_tag = true;
        }
    });

    ui.add_space(14.0);
    widgets::section_label(ui, "備註");
    ui.add_space(2.0);
    let note_resp = {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(16), p.surface);
        let inner = rect.shrink2(vec2(14.0, 8.0));
        let r = ui.put(
            inner,
            egui::TextEdit::multiline(&mut d.note)
                .id_salt(("note", id))
                .frame(egui::Frame::NONE)
                .font(FontId::proportional(theme::LABEL_LARGE))
                .text_color(p.on_surface)
                .hint_text(RichText::new("什麼時候用、回誰用…").color(p.on_surface_variant))
                .desired_rows(2)
                .desired_width(inner.width()),
        );
        let stroke = if r.has_focus() {
            Stroke::new(2.0, p.primary)
        } else {
            Stroke::new(1.0, p.outline_variant)
        };
        ui.painter()
            .rect_stroke(rect, CornerRadius::same(16), stroke, StrokeKind::Inside);
        r
    };
    let save_note = note_resp.lost_focus().then(|| d.note.clone());

    if !hits.is_empty() {
        ui.add_space(14.0);
        widgets::section_label(ui, "為什麼符合");
        ui.add_space(2.0);
        for m in hits.iter().take(4) {
            let field = match m.field {
                Field::Tag => "標籤",
                Field::Note => "備註",
                Field::Ocr => "圖裡的字",
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(field)
                        .size(theme::CAPTION)
                        .color(p.on_surface_variant),
                );
                let s = &m.snippet;
                let job = widgets::highlighted(
                    &s.text,
                    &[(s.start, s.end)],
                    theme::LABEL,
                    p.on_surface,
                    p.primary_container,
                    p.on_primary_container,
                );
                ui.label(job);
            });
        }
    }

    ui.add_space(14.0);
    let mut edit_ocr = false;
    let header = ui.horizontal(|ui| {
        let head = ui.horizontal(|ui| {
            widgets::section_label(ui, "圖裡的字");
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            let icon = if d.ocr_open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            };
            icons::paint(ui.painter(), r, icon, p.primary_text);
        });
        if !matches!(d.meme.ocr, OcrText::NotRun) {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                edit_ocr = widgets::icon_button(ui, Icon::Edit, "修正辨識錯的字", false).clicked();
            });
        }
        head.response.rect
    });
    if ui
        .interact(
            header.inner,
            egui::Id::unique(("ocr-toggle", id)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        d.ocr_open = !d.ocr_open;
    }
    if d.ocr_open {
        ui.add_space(2.0);
        egui::Frame::new()
            .fill(p.surface_container)
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                match &d.meme.ocr {
                    OcrText::NotRun => {
                        ui.label(
                            RichText::new("還在辨識，一下就好")
                                .size(theme::LABEL)
                                .color(p.on_surface_variant),
                        );
                    }
                    OcrText::Empty => {
                        ui.label(
                            RichText::new("沒有認到字；可以用標籤或備註找它")
                                .size(theme::LABEL)
                                .color(p.on_surface_variant),
                        );
                    }
                    ocr @ OcrText::Text(_) => {
                        let text = ocr.plain();
                        let ranges = match_ranges(&text, &terms);
                        ui.label(widgets::highlighted(
                            &text,
                            &ranges,
                            theme::LABEL,
                            p.on_surface,
                            p.primary_container,
                            p.on_primary_container,
                        ));
                    }
                }
            });
    }

    ui.add_space(12.0);
    let source = source_text(&facts.source, facts.added_at);
    let used = match (d.meme.use_count, d.meme.last_used_at) {
        (0, _) | (_, None) => "還沒用過".to_string(),
        (n, Some(at)) => format!("{n} 次 · 上次 {}", when(at)),
    };
    let size = format!(
        "{} · {} × {} · {}",
        kind_name(facts.kind),
        facts.width,
        facts.height,
        human_bytes(facts.bytes)
    );
    let derived = d.derived.clone();
    let origin = facts.derived_from.as_ref().map(|x| x.from);
    let mut go_derived = false;
    let mut go_origin = false;
    egui::Grid::new(("meta", id))
        .num_columns(2)
        .spacing(vec2(14.0, 6.0))
        .show(ui, |ui| {
            for (k, v) in [("大小", size), ("來源", source), ("用過", used)] {
                ui.label(
                    RichText::new(k)
                        .size(theme::CAPTION)
                        .color(p.on_surface_variant),
                );
                ui.add(
                    egui::Label::new(RichText::new(v).size(theme::LABEL).color(p.on_surface))
                        .wrap(),
                );
                ui.end_row();
            }
            if !derived.is_empty() || origin.is_some() {
                ui.label(
                    RichText::new("相關")
                        .size(theme::CAPTION)
                        .color(p.on_surface_variant),
                );
                ui.horizontal_wrapped(|ui| {
                    if !derived.is_empty()
                        && ui
                            .link(
                                RichText::new(format!("改過的版本 {} 張", derived.len()))
                                    .size(theme::LABEL)
                                    .color(p.primary_text),
                            )
                            .clicked()
                    {
                        go_derived = true;
                    }
                    if origin.is_some()
                        && ui
                            .link(
                                RichText::new("原圖")
                                    .size(theme::LABEL)
                                    .color(p.primary_text),
                            )
                            .clicked()
                    {
                        go_origin = true;
                    }
                });
                ui.end_row();
            }
        });
    ui.add_space(8.0);

    if edit_ocr {
        let current = app
            .detail
            .as_ref()
            .map(|d| d.meme.ocr.plain())
            .unwrap_or_default();
        app.dialog = Some(crate::app::Dialog::EditOcr(id, current));
    }
    if let Some(name) = remove {
        app.remove_tag(id, &name);
    }
    if let Some(name) = add {
        app.add_tag(id, &name);
    }
    if let Some(note) = save_note {
        app.save_note(id, &note);
    }
    if go_derived {
        app.filter = Default::default();
        app.filter.derived_of = Some(id);
        app.query.clear();
        app.nav.go(crate::nav::Section::Wall);
        app.refilter();
    }
    if go_origin && let Some(o) = origin {
        app.nav.go(crate::nav::Section::Wall);
        app.nav.select(o);
    }
}

fn actions(app: &mut App, ui: &mut Ui) {
    let Some(id) = app.nav.selected() else { return };
    let fav = app.item(id).is_some_and(|i| i.favorite);
    let cloud = app.config.cloud.is_some();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if widgets::button(ui, widgets::Kind::Filled, Some(Icon::Copy), "複製", true).clicked() {
            app.copy(id);
        }
        if widgets::button(ui, widgets::Kind::Tonal, Some(Icon::Edit), "編輯", true).clicked() {
            app.open_editor(id);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let more = widgets::icon_button(ui, Icon::More, "更多", false);
            egui::Popup::menu(&more).show(|ui| {
                ui.set_min_width(190.0);
                if ui
                    .add_enabled(cloud, egui::Button::new("複製分享連結（7 天）"))
                    .on_disabled_hover_text("要先在設定填雲端儲存桶")
                    .clicked()
                {
                    app.share_link(id);
                    ui.close();
                }
                if ui.button("在檔案總管顯示").clicked() {
                    app.reveal(id);
                    ui.close();
                }
                let p = theme::palette(ui.ctx());
                if ui
                    .button(RichText::new("刪除（移到回收區）").color(p.error))
                    .clicked()
                {
                    app.delete(id);
                    ui.close();
                }
            });
            let star = if fav { Icon::StarFilled } else { Icon::Star };
            if widgets::icon_button(
                ui,
                star,
                if fav {
                    "從收藏拿掉"
                } else {
                    "加進收藏"
                },
                fav,
            )
            .clicked()
            {
                app.toggle_favorite(id);
            }
        });
    });
}

/// 目前搜尋與標籤篩選的詞（fold 過），詳細面板用來標命中的字與標籤。
pub fn query_needles(app: &App) -> Vec<String> {
    let mut out: Vec<String> = meme_core::search::Query::parse(&app.query)
        .terms
        .iter()
        .map(|t| t.needle().to_string())
        .collect();
    out.extend(app.filter.tags.iter().map(|t| fold(t)));
    out
}

/// `text` 裡每個詞出現的字元位置。`fold` 一個字換一個字，所以 fold 後的位置就是原文的位置。
pub fn match_ranges(text: &str, needles: &[String]) -> Vec<(usize, usize)> {
    let folded: Vec<char> = fold(text).chars().collect();
    let mut out = Vec::new();
    for n in needles {
        let n: Vec<char> = n.chars().collect();
        if n.is_empty() || n.len() > folded.len() {
            continue;
        }
        for i in 0..=folded.len() - n.len() {
            if folded[i..i + n.len()] == n[..] {
                out.push((i, i + n.len()));
            }
        }
    }
    out
}

fn kind_name(k: MediaKind) -> &'static str {
    match k {
        MediaKind::Png => "PNG",
        MediaKind::Jpeg => "JPEG",
        MediaKind::Webp => "WebP",
        MediaKind::Gif => "GIF",
        MediaKind::Mp4 => "MP4",
    }
}

pub fn human_bytes(b: u64) -> String {
    match b {
        0..1024 => format!("{b} B"),
        1024..1_048_576 => format!("{:.0} KB", b as f64 / 1024.0),
        1_048_576..1_073_741_824 => format!("{:.1} MB", b as f64 / 1_048_576.0),
        _ => format!("{:.1} GB", b as f64 / 1_073_741_824.0),
    }
}

fn source_text(s: &Source, added: Time) -> String {
    let from = match s {
        Source::Clipboard => "從剪貼簿貼上".to_string(),
        Source::Drop { original_name } => format!("拖進來的 {original_name}"),
        Source::ShareSheet { from_app } => format!("手機從 {from_app} 分享"),
        Source::File { path } => {
            let name = std::path::Path::new(path)
                .file_name()
                .map_or(path.clone(), |n| n.to_string_lossy().into_owned());
            format!("匯入的 {name}")
        }
        Source::Url { url } => {
            let host = url
                .split("//")
                .nth(1)
                .and_then(|r| r.split('/').next())
                .unwrap_or(url);
            format!("從網頁 {host} 複製")
        }
        Source::Editor => "用編輯器改出來的".to_string(),
    };
    format!("{from} · {}", date(added))
}

/// 本地時間的「11 月 28 日」。Windows 的時區由系統決定，這裡用台灣時間（UTC+8）。
pub fn date(t: Time) -> String {
    let (_, m, d, _, _) = civil(t);
    format!("{m} 月 {d} 日")
}

/// 「今天 17:52」「昨天 17:52」「11 月 28 日」。
pub fn when(t: Time) -> String {
    let now = civil(Time::now());
    let (y, m, d, hh, mm) = civil(t);
    let days = days_between(t, Time::now());
    if (y, m, d) == (now.0, now.1, now.2) {
        format!("今天 {hh:02}:{mm:02}")
    } else if days == 1 {
        format!("昨天 {hh:02}:{mm:02}")
    } else {
        format!("{m} 月 {d} 日")
    }
}

const TZ_MS: i64 = 8 * 3600 * 1000;
const DAY_MS: i64 = 24 * 3600 * 1000;

/// 兩個時間點相隔幾個本地日（日曆日，不是 24 小時）。
pub fn days_between(earlier: Time, later: Time) -> i64 {
    (later.0 + TZ_MS).div_euclid(DAY_MS) - (earlier.0 + TZ_MS).div_euclid(DAY_MS)
}

/// UTC 毫秒轉台灣時間的 年、月、日、時、分。
pub fn civil(t: Time) -> (i64, u32, u32, u32, u32) {
    let ms = t.0 + TZ_MS;
    let days = ms.div_euclid(DAY_MS);
    let in_day = ms.rem_euclid(DAY_MS) / 60_000;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, (in_day / 60) as u32, (in_day % 60) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_are_taiwan_time() {
        assert_eq!(civil(Time(0)), (1970, 1, 1, 8, 0));
        assert_eq!(civil(Time(1_764_288_720_000)), (2025, 11, 28, 8, 12));
        assert_eq!(civil(Time(951_782_400_000)), (2000, 2, 29, 8, 0), "閏日");
        assert_eq!(days_between(Time(0), Time(DAY_MS)), 1);
        assert_eq!(
            days_between(Time(15 * 3600 * 1000), Time(17 * 3600 * 1000)),
            1,
            "台灣時間過了午夜就是隔天"
        );
    }

    #[test]
    fn match_ranges_ignore_case_and_width() {
        assert_eq!(
            match_ranges("距離下班還有 OK", &["下班".into(), "ok".into()]),
            vec![(2, 4), (7, 9)]
        );
        assert_eq!(match_ranges("ＯＫ啦", &["ok".into()]), vec![(0, 2)]);
        assert!(match_ranges("短", &["很長的詞".into()]).is_empty());
    }

    #[test]
    fn sizes_read_like_people_say_them() {
        assert_eq!(human_bytes(182 * 1024), "182 KB");
        assert_eq!(human_bytes(1_300_000_000), "1.2 GB");
        assert_eq!(human_bytes(12), "12 B");
    }
}
