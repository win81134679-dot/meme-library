//! 快速面板的畫面（`DESIGN.md` 的 `quick-panel`）：580×470，視窗就是面板（圓角與陰影由系統畫，見 `panel_frame`），上面 48px 搜尋框，
//! 下面是跟主視窗圖牆一樣的等高列縮圖（照圖的比例排、整張不裁），最下面一行快捷鍵提示。
//! 四種樣子：剛叫出來、有結果、找不到、庫是空的。
//!
//! 這個函式在面板自己的視窗裡跑（eframe 的 deferred viewport），主視窗藏著時也照樣畫。

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Key, Modifiers, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use meme_core::model::{MediaKind, MemeId};
use meme_core::search::{self, Query};

use crate::app::App;
use crate::icons::{self, Icon};
use crate::quick::{self, GAP, Input, Shelf, View, ViewKind};
use crate::resident::{self, PANEL_SIZE, PANEL_TITLE};
use crate::thumbs::Key as ThumbKey;
use crate::{layout, panel_frame, theme, widgets};

const PAD: f32 = 16.0;
const SEARCH_H: f32 = 48.0;
const KEYS_H: f32 = 28.0;
const SEARCH_LIMIT: usize = 500;

/// 目前要顯示的清單；搜尋框的字或庫變了才重算。
pub fn view(app: &mut App) -> View {
    let key = (app.quick.query.clone(), app.revision());
    if let Some((q, rev, v)) = &app.quick.view
        && (q, *rev) == (&key.0, key.1)
    {
        return v.clone();
    }
    let q = app.quick.query.trim().to_string();
    let v = if app.all.is_empty() {
        quick::home(&[], &[])
    } else if q.is_empty() {
        quick::home(&app.recent_used, &app.all)
    } else {
        match search::search(&app.store, &Query::parse(&q), SEARCH_LIMIT) {
            Ok(hits) => {
                let live: Vec<MemeId> = hits
                    .into_iter()
                    .map(|h| h.id)
                    .filter(|id| app.item(*id).is_some())
                    .collect();
                quick::results(&live, |id| app.item(id).map_or(0, |i| i.use_count))
            }
            Err(e) => {
                app.quick.error = Some(e.to_string());
                quick::results(&[], |_| 0)
            }
        }
    };
    app.quick.view = Some((key.0, key.1, v.clone()));
    v
}

/// `--do quick-key=…` 與面板的按鍵走同一條：照目前的清單與排法算 `Effect` 再交給 `App` 做。
pub fn press(app: &mut App, input: Input) {
    let v = view(app);
    let (_, tiles) = arrange(app, &v);
    let effect = app.quick.step(input, &tiles);
    app.apply_quick(effect);
}

fn arrange(app: &App, v: &View) -> (Vec<layout::Layout>, Vec<quick::Tile>) {
    quick::arrange(v, PANEL_SIZE.x - 2.0 * PAD, |id| {
        app.item(id)
            .map_or(1.0, |i| layout::clamp_aspect(i.facts.width, i.facts.height))
    })
}

pub fn frame(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    panel_frame::sync(
        PANEL_TITLE,
        theme::palette(&ctx).surface_high,
        &mut app.resident.panel_frame,
    );
    app.drain_shell();
    if !app.quick.is_open() {
        app.hide_panel_window();
        return;
    }
    app.reload_if_dirty();
    let focused = ctx.input(|i| i.viewport().focused);
    if focused == Some(true) {
        app.quick.was_focused = true;
    } else if focused == Some(false) && app.quick.was_focused {
        press(app, Input::FocusLost);
        return;
    }
    handle_paste(app, &ctx);
    if !app.quick.is_open() {
        return;
    }
    for input in take_keys(&ctx) {
        press(app, input);
        if !app.quick.is_open() {
            return;
        }
    }
    let mut v = view(app);
    let panel = ui.max_rect();
    ui.painter()
        .rect_filled(panel, 0.0, theme::palette(&ctx).surface_high);
    let inner = panel.shrink(PAD);
    let mut wants = Vec::new();
    ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        if search_box(app, ui) {
            press(app, Input::QueryChanged);
            v = view(app);
        }
        if let Some(e) = app.quick.error.clone() {
            widgets::banner(ui, widgets::Tone::Error, &e);
        }
        let body = Rect::from_min_max(
            pos2(inner.left(), ui.cursor().top()),
            pos2(inner.right(), inner.bottom() - KEYS_H - 4.0),
        );
        ui.scope_builder(UiBuilder::new().max_rect(body), |ui| match v.kind {
            ViewKind::Home | ViewKind::Results => grid(app, ui, &v, &mut wants),
            ViewKind::NoResults => no_results(app, ui),
            ViewKind::EmptyLibrary => empty_library(app, ui),
        });
        key_hints(
            ui,
            Rect::from_min_max(pos2(inner.left(), inner.bottom() - KEYS_H), inner.max),
            &v,
        );
    });
    if !app.quick.is_open() {
        return;
    }
    app.thumbs.want(wants.iter().cloned());
    app.resident.panel_wants = wants;
    app.thumbs.flush();
    let uploading = app.thumbs.upload(&ctx);
    let waiting = app
        .resident
        .panel_wants
        .iter()
        .any(|r| app.thumbs.get(r.key).is_none() && !app.thumbs.failed(r.key));
    if uploading || waiting {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }
    after_frame(app, &ctx, waiting || uploading);
}

/// 開了之後第二格開始時，第一格已經畫到螢幕上：這時算快捷鍵到畫面的時間。
fn after_frame(app: &mut App, ctx: &egui::Context, loading: bool) {
    app.quick.frames += 1;
    if app.quick.frames == 2
        && let Some(at) = app.quick.opened_at
    {
        let ms = at.elapsed().as_secs_f64() * 1000.0;
        println!("hotkey fired, quick panel shown in {ms:.0} ms");
        if let Some(b) = &mut app.resident.bench {
            b.hotkey_to_frame_ms.push(ms);
            press(app, Input::Enter);
            if let Some(b) = &app.resident.bench
                && resident::bench_done(b)
            {
                println!(
                    "bench=quick rounds={} hotkey_to_frame_ms_median={:.1} copy_ms_median={:.1} hotkey_to_frame_ms_max={:.1} copy_ms_max={:.1}",
                    b.hotkey_to_frame_ms.len(),
                    resident::median(&b.hotkey_to_frame_ms),
                    resident::median(&b.copy_ms),
                    b.hotkey_to_frame_ms.iter().copied().fold(0.0, f64::max),
                    b.copy_ms.iter().copied().fold(0.0, f64::max),
                );
                app.finish_headless();
            }
            return;
        }
    }
    // 螢幕外拍照要一直畫到縮圖都到齊；平常只補到第三格（量第一格的時間要有第二格），之後交給 egui 自己決定。
    if app.headless || app.quick.frames < 3 {
        ctx.request_repaint();
    }
    let settled = app.quick.frames >= 4 && !loading && app.debug.actions.is_empty();
    if app.headless
        && settled
        && !app.debug.requested
        && let Some(path) = app.debug.screenshot.clone()
    {
        app.debug.requested = true;
        let done = app.debug.done.clone();
        let root = app.ctx.clone();
        ctx.request_screenshot(move |img| {
            crate::app::save_screenshot(&path, &img);
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            root.request_repaint_of(egui::ViewportId::ROOT);
        });
    }
}

/// 面板要攔下來自己處理的鍵（不讓搜尋框把方向鍵、Enter 拿去用）。
fn take_keys(ctx: &egui::Context) -> Vec<Input> {
    ctx.input_mut(|i| {
        let mut out = Vec::new();
        let ctrl = Modifiers::COMMAND;
        for (m, k, input) in [
            (ctrl, Key::Enter, Input::CtrlEnter),
            (Modifiers::NONE, Key::Enter, Input::Enter),
            (ctrl, Key::E, Input::CtrlE),
            (Modifiers::NONE, Key::Escape, Input::Esc),
            (Modifiers::NONE, Key::ArrowUp, Input::Up),
            (Modifiers::NONE, Key::ArrowDown, Input::Down),
            (Modifiers::NONE, Key::ArrowLeft, Input::Left),
            (Modifiers::NONE, Key::ArrowRight, Input::Right),
        ] {
            while i.consume_key(m, k) {
                out.push(input);
            }
        }
        out
    })
}

/// 48px 搜尋框：`surface` 底、2px `primary` 框（表示已聚焦）、`field` 圓角。回傳字有沒有變。
fn search_box(app: &mut App, ui: &mut Ui) -> bool {
    let p = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), SEARCH_H), Sense::hover());
    let radius = CornerRadius::same(16);
    ui.painter().rect_filled(rect, radius, p.surface);
    ui.painter().rect_stroke(
        rect,
        radius,
        Stroke::new(2.0, p.primary),
        StrokeKind::Inside,
    );
    icons::paint(
        ui.painter(),
        icons::square(pos2(rect.left() + 16.0 + 10.0, rect.center().y), 20.0),
        Icon::Search,
        p.on_surface_variant,
    );
    let field = Rect::from_min_max(
        pos2(rect.left() + 46.0, rect.top() + 2.0),
        pos2(rect.right() - 16.0, rect.bottom() - 2.0),
    );
    let resp = ui.put(
        field,
        egui::TextEdit::singleline(&mut app.quick.query)
            .id_salt("quick-search")
            .frame(egui::Frame::NONE)
            .font(FontId::proportional(theme::BODY))
            .text_color(p.on_surface)
            .hint_text(RichText::new("打圖裡的字、標籤或備註").color(p.on_surface_variant))
            .align(Align2::LEFT_CENTER)
            .desired_width(field.width()),
    );
    if std::mem::take(&mut app.quick.focus_search) || !resp.has_focus() {
        resp.request_focus();
    }
    resp.changed()
}

fn caption(ui: &mut Ui, left: &str, right: Option<&str>) {
    let p = theme::palette(ui.ctx());
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    let font = FontId::proportional(theme::CAPTION);
    ui.painter().text(
        pos2(r.left() + 4.0, r.center().y),
        Align2::LEFT_CENTER,
        left,
        font.clone(),
        p.on_surface_variant,
    );
    if let Some(t) = right {
        ui.painter().text(
            pos2(r.right() - 4.0, r.center().y),
            Align2::RIGHT_CENTER,
            t,
            font,
            p.on_surface_variant,
        );
    }
}

fn grid(app: &mut App, ui: &mut Ui, v: &View, wants: &mut Vec<crate::thumbs::Request>) {
    let selected = app.quick.selected;
    let scroll = std::mem::take(&mut app.quick.scroll);
    let (layouts, _) = arrange(app, v);
    let mut index = 0usize;
    let mut clicked = None;
    egui::ScrollArea::vertical()
        .id_salt("quick-grid")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            let pending = app.ocr_counts.not_run;
            for (section, lay) in v.sections.iter().zip(&layouts) {
                if v.kind == ViewKind::Results && pending > 0 {
                    // 新圖還沒辨識完時搜尋可能漏掉它們（草圖桌面-10「還有圖在辨識」）。
                    caption(
                        ui,
                        &format!("符合 {} 張", v.matches),
                        Some(&format!("還有 {pending} 張新圖在辨識，可能還有更多")),
                    );
                    let (bar, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
                    let total = app.all.len().max(1) as f32;
                    widgets::progress(
                        ui.painter(),
                        theme::palette(ui.ctx()),
                        bar.shrink2(vec2(4.0, 0.0)),
                        1.0 - pending as f32 / total,
                    );
                } else if v.kind == ViewKind::Results {
                    caption(ui, &format!("符合 {} 張", v.matches), Some("依最常用排序"));
                } else {
                    caption(ui, section.shelf.label(), None);
                }
                let (area, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), lay.height), Sense::hover());
                for (id, cell) in section.ids.iter().zip(&lay.cells) {
                    let rect = cell.translate(area.min.to_vec2());
                    if let Some(item) = app.item(*id) {
                        wants.push(app.thumb_request(item, false));
                    }
                    if tile(app, ui, rect, *id, index == selected).clicked() {
                        clicked = Some(index);
                    }
                    if index == selected && scroll {
                        ui.scroll_to_rect(rect.expand(4.0), None);
                    }
                    index += 1;
                }
            }
        });
    if let Some(i) = clicked {
        press(app, Input::Click(i));
    }
}

fn tile(app: &mut App, ui: &mut Ui, rect: Rect, id: MemeId, selected: bool) -> egui::Response {
    let p = theme::palette(ui.ctx());
    let resp = ui
        .interact(rect, egui::Id::unique(("quick-tile", id)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let radius = CornerRadius::same(12);
    let Some((w, h, gif)) = app.item(id).map(|i| {
        (
            i.facts.width,
            i.facts.height,
            i.facts.kind == MediaKind::Gif,
        )
    }) else {
        return resp;
    };
    // 格子照圖的比例排，圖本身就是磚：整張、不裁字幕，也不墊灰底（草圖桌面-08）。
    // 只有比例被 `clamp_aspect` 夾過的極端長條圖會比格子小，旁邊露出的是面板本身的底色。
    let rect = layout::contain(rect, w, h);
    let key = ThumbKey { id, big: false };
    match app.thumbs.get(key) {
        Some(tex) => {
            egui::Image::from_texture((tex.id(), tex.size_vec2()))
                .corner_radius(radius)
                .paint_at(ui, rect);
        }
        None => {
            ui.painter().rect_filled(rect, radius, p.surface_container);
            if app.thumbs.failed(key) {
                icons::paint(
                    ui.painter(),
                    icons::square(rect.center(), 28.0),
                    Icon::Image,
                    p.outline,
                );
            }
        }
    }
    if gif {
        let r = Rect::from_min_size(
            pos2(rect.left() + 8.0, rect.bottom() - 8.0 - 20.0),
            vec2(34.0, 20.0),
        );
        ui.painter()
            .rect_filled(r, CornerRadius::same(6), Color32::from_black_alpha(150));
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            "GIF",
            FontId::new(theme::BADGE, theme::bold()),
            Color32::WHITE,
        );
    }
    if selected {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(13),
            Stroke::new(3.0, p.primary),
            StrokeKind::Outside,
        );
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, radius, Color32::from_white_alpha(28));
    }
    resp
}

fn centered_message(ui: &mut Ui, title: &str, body: &str) {
    let p = theme::palette(ui.ctx());
    ui.add_space((ui.available_height() * 0.16).max(8.0));
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
        ui.painter()
            .circle_filled(r.center(), 28.0, p.secondary_container);
        icons::paint(
            ui.painter(),
            icons::square(r.center(), 26.0),
            Icon::Search,
            p.on_secondary_container,
        );
        ui.add_space(6.0);
        ui.label(
            RichText::new(title)
                .family(theme::bold())
                .size(17.0)
                .color(p.on_surface),
        );
        ui.add(
            egui::Label::new(
                RichText::new(body)
                    .size(theme::LABEL)
                    .color(p.on_surface_variant),
            )
            .wrap(),
        );
    });
}

fn no_results(app: &mut App, ui: &mut Ui) {
    let q = app.quick.query.trim().to_string();
    let short = quick::shorter(&q);
    let hint = match &short {
        Some(s) => format!("圖裡的字可能被辨識成別的字，試試只打兩三個字，例如「{s}」"),
        None => "圖裡的字可能被辨識成別的字，或換一個說法試試".to_string(),
    };
    centered_message(ui, &format!("沒有符合「{q}」的圖"), &hint);
    ui.add_space(8.0);
    let width = if short.is_some() { 260.0 } else { 140.0 };
    ui.vertical_centered(|ui| {
        ui.allocate_ui_with_layout(
            vec2(width, 40.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                if let Some(s) = &short
                    && widgets::button(ui, widgets::Kind::Tonal, None, &format!("搜「{s}」"), true)
                        .clicked()
                {
                    app.quick.query = s.clone();
                    press(app, Input::QueryChanged);
                }
                if widgets::button(ui, widgets::Kind::Text, None, "開梗圖庫找", true).clicked()
                {
                    app.search_in_main(q.clone());
                }
            },
        );
    });
}

fn empty_library(app: &mut App, ui: &mut Ui) {
    centered_message(
        ui,
        "庫裡還沒有圖",
        "把圖拖進梗圖庫的視窗，或複製一張圖後在這裡按 Ctrl+V 收進來",
    );
    ui.add_space(8.0);
    ui.vertical_centered(|ui| {
        if widgets::button(ui, widgets::Kind::Tonal, None, "開梗圖庫", true).clicked() {
            app.search_in_main(String::new());
        }
    });
}

fn key_hints(ui: &mut Ui, rect: Rect, v: &View) {
    let p = theme::palette(ui.ctx());
    let kind = v.kind;
    let used_before = v
        .sections
        .first()
        .is_some_and(|s| s.shelf == Shelf::RecentlyUsed);
    let left: &[(&str, &str)] = match kind {
        ViewKind::Home if used_before => &[("Enter", "複製剛用過的那張"), ("Esc", "關閉")],
        ViewKind::Home => &[("Enter", "複製選到的那張"), ("Esc", "關閉")],
        ViewKind::Results => &[
            ("方向鍵", "選"),
            ("Enter", "複製並關閉"),
            ("Ctrl+E", "編輯"),
        ],
        ViewKind::NoResults | ViewKind::EmptyLibrary => {
            &[("Esc", "關閉"), ("Ctrl+V", "把剪貼簿的圖收進庫")]
        }
    };
    let right: Option<(&str, &str)> =
        (kind == ViewKind::Results).then_some(("Ctrl+Enter", "複製不關"));
    let font = FontId::proportional(theme::CAPTION);
    let mut x = rect.left() + 2.0;
    let y = rect.center().y;
    let draw = |x: f32, k: &str, label: &str| -> f32 {
        let kw = widgets::text_width(ui, k, font.clone()) + 12.0;
        let kr = Rect::from_min_size(pos2(x, y - 11.0), vec2(kw, 22.0));
        widgets::kbd(ui.painter(), p, kr, k);
        let lw = widgets::text_width(ui, label, font.clone());
        ui.painter().text(
            pos2(kr.right() + 6.0, y),
            Align2::LEFT_CENTER,
            label,
            font.clone(),
            p.on_surface_variant,
        );
        kw + 6.0 + lw
    };
    for (k, label) in left {
        x += draw(x, k, label) + 16.0;
    }
    if let Some((k, label)) = right {
        let kw = widgets::text_width(ui, k, font.clone()) + 12.0;
        let lw = widgets::text_width(ui, label, font.clone());
        draw(rect.right() - 2.0 - kw - 6.0 - lw, k, label);
    }
}

/// Ctrl+V 收圖：剪貼簿裡是圖（不是字）才收，收的時候打開主視窗讓人看到結果。
pub fn handle_paste(app: &mut App, ctx: &egui::Context) {
    let pasted_image = ctx.input(|i| {
        i.events
            .iter()
            .any(|e| matches!(e, egui::Event::PasteImage(_)))
    });
    if pasted_image {
        app.hide_panel_for_main();
        app.paste_from_clipboard();
    }
}
