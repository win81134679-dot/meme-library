//! 圖牆頁：一排篩選 chip、匯入進度列、等高列的圖牆（只畫看得到的列）、右側詳細面板。

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Margin, Rect, RichText, Sense, Stroke, StrokeKind,
    Ui, pos2, vec2,
};
use meme_core::model::{MediaKind, MemeId};

use crate::app::{App, COPIED_FOR, FLASH_FOR};
use crate::catalog::{Item, Order};
use crate::icons::{self, Icon};
use crate::layout;
use crate::nav::{RecentTab, Section};
use crate::select::Mark;
use crate::thumbs::Key;
use crate::{theme, widgets};

const SIDE: i8 = 20;
const MAX_TAG_CHIPS: usize = 8;

/// 詳細面板左右換張時用的清單：目前這一頁、這個順序。
pub fn current_ids(app: &App) -> Vec<MemeId> {
    match app.nav.section() {
        Section::Recent => match app.nav.recent_tab() {
            RecentTab::Used => app.recent_used.iter().map(Item::id).collect(),
            RecentTab::Added => app.recent_added.iter().map(Item::id).collect(),
            RecentTab::Trash => Vec::new(),
        },
        _ => app.shown.iter().map(|&i| app.all[i].id()).collect(),
    }
}

pub fn page(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let first_run = app.force_first_run || app.is_empty_library();
    if !first_run && app.selection.is_active() {
        selection_bar(app, ui);
    } else if !first_run {
        filter_row(app, ui);
    }
    if app.job.is_some() {
        import_strip(app, ui);
    }
    if app.detail.is_some() {
        super::detail::panel(app, ui);
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.surface).inner_margin(Margin {
            left: SIDE,
            right: SIDE,
            top: 2,
            bottom: 0,
        }))
        .show(ui, |ui| {
            if first_run {
                super::first_run::draw(app, ui);
                return;
            }
            if let Ok(lang) = &app.ocr_lang
                && let Some(hint) = lang.chinese_hint()
            {
                widgets::banner(
                    ui,
                    widgets::Tone::Note,
                    &format!("圖裡的字還不能搜：這台 Windows 沒裝繁體中文的文字辨識。{hint}；裝好後會自動補辨識。"),
                );
                ui.add_space(8.0);
            }
            if app.shown.is_empty() {
                no_results(app, ui);
            } else {
                grid(app, ui);
            }
            if let Some(h) = app.drag_hover {
                drop_overlay(ui, h);
            }
        });
    if app.batch_tags.is_some() {
        batch_popover(app, ui.ctx());
    }
}

/// 檔案拖在視窗上還沒放開（桌面-07 下方「拖檔案進視窗時」）：虛線框蓋住圖牆，寫要加入幾張。
fn drop_overlay(ui: &Ui, h: crate::dropfiles::Hover) {
    let p = theme::palette(ui.ctx());
    let rect = ui.max_rect().shrink(8.0);
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("drop-overlay"),
    ));
    painter.rect_filled(
        rect,
        CornerRadius::same(16),
        p.primary_container.gamma_multiply(0.85),
    );
    widgets::dashed_rect(&painter, rect, 16.0, Stroke::new(2.0, p.primary));
    let c = rect.center();
    icons::paint(
        &painter,
        icons::square(c - vec2(0.0, 34.0), 34.0),
        Icon::Import,
        p.primary,
    );
    painter.text(
        c + vec2(0.0, 6.0),
        Align2::CENTER_CENTER,
        h.headline(),
        FontId::new(theme::TITLE, theme::bold()),
        p.on_primary_container,
    );
    painter.text(
        c + vec2(0.0, 34.0),
        Align2::CENTER_CENTER,
        "重複的會自動略過",
        FontId::proportional(theme::LABEL),
        p.on_primary_container,
    );
}

/// 多選時取代篩選列的藍色動作列（桌面-03）。
fn selection_bar(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let n = app.selection.len();
    let total = app.shown.len();
    let mut clear = false;
    let mut all = false;
    let mut tags = false;
    let mut fav = false;
    let mut collage = false;
    let mut export = false;
    let mut delete = false;
    egui::Panel::top("selection")
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(p.surface).inner_margin(Margin {
            left: SIDE,
            right: SIDE,
            top: 2,
            bottom: 12,
        }))
        .show(ui, |ui| {
            egui::Frame::new()
                .fill(p.primary_container)
                .corner_radius(CornerRadius::same(24))
                .inner_margin(Margin::symmetric(6, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        clear = widgets::icon_button(ui, Icon::Close, "取消選取（Esc）", false)
                            .clicked();
                        ui.label(
                            RichText::new(format!("已選 {n} 張"))
                                .family(theme::bold())
                                .size(theme::BODY)
                                .color(p.on_primary_container),
                        );
                        if n < total {
                            all = widgets::button(
                                ui,
                                widgets::Kind::Text,
                                None,
                                &format!("全選 {total} 張"),
                                true,
                            )
                            .clicked();
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            delete = widgets::button(
                                ui,
                                widgets::Kind::DangerText,
                                Some(Icon::Trash),
                                "刪除",
                                true,
                            )
                            .clicked();
                            export = bar_button(ui, Icon::Upload, "匯出到資料夾", false).clicked();
                            collage = bar_button(ui, Icon::Grid, "拼成一張", false)
                                .on_hover_text("帶進編輯器的拼圖，最多 4 張")
                                .clicked();
                            fav = bar_button(ui, Icon::Star, "收藏", false).clicked();
                            let r = bar_button(ui, Icon::Tag, "加標籤", app.batch_tags.is_some());
                            app.batch_anchor = Some(r.rect.left_bottom());
                            tags = r.clicked();
                        });
                    });
                });
        });
    if clear {
        app.clear_selection();
    }
    if all {
        app.select_all();
    }
    if tags {
        if app.batch_tags.is_some() {
            app.batch_tags = None;
        } else {
            app.open_batch_tags();
        }
    }
    if fav {
        app.favorite_selection();
    }
    if collage {
        app.collage_selection();
    }
    if export {
        app.export_selection();
    }
    if delete {
        app.delete_selection();
    }
}

/// 動作列上的白底膠囊（選中時描 primary 框）。
fn bar_button(ui: &mut Ui, icon: Icon, label: &str, active: bool) -> egui::Response {
    let p = theme::palette(ui.ctx());
    let font = FontId::proportional(theme::BODY);
    let w = 14.0 + 20.0 + 8.0 + widgets::text_width(ui, label, font.clone()) + 16.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let bg = match (active, resp.hovered()) {
        (true, _) => p.secondary_container,
        (false, true) => widgets::blend(p.surface, p.on_surface, 0.08),
        (false, false) => p.surface,
    };
    ui.painter().rect_filled(rect, CornerRadius::same(20), bg);
    if active {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(20),
            Stroke::new(2.0, p.primary),
            StrokeKind::Inside,
        );
    }
    let fg = if active {
        p.on_secondary_container
    } else {
        p.on_surface
    };
    icons::paint(
        ui.painter(),
        icons::square(pos2(rect.left() + 14.0 + 10.0, rect.center().y), 20.0),
        icon,
        fg,
    );
    ui.painter().text(
        pos2(rect.left() + 14.0 + 28.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );
    resp
}

/// 勾選框三種狀態：全部有（勾）、部分有（橫線）、都沒有（空框）。
fn tri_check(painter: &egui::Painter, p: &theme::Palette, rect: Rect, mark: Mark) {
    match mark {
        Mark::None => {
            painter.rect_stroke(
                rect,
                CornerRadius::same(3),
                Stroke::new(2.0, p.on_surface_variant),
                StrokeKind::Inside,
            );
        }
        Mark::All => {
            painter.rect_filled(rect, CornerRadius::same(3), p.primary);
            icons::paint(painter, rect.shrink(1.0), Icon::Check, p.on_primary);
        }
        Mark::Some => {
            painter.rect_filled(rect, CornerRadius::same(3), p.primary);
            painter.hline(
                rect.center().x - 5.0..=rect.center().x + 5.0,
                rect.center().y,
                Stroke::new(2.0, p.on_primary),
            );
        }
    }
}

/// 「給 N 張加標籤」浮動面板：打字新增、勾選框三態、套用時一張一筆寫進去。
fn batch_popover(app: &mut App, ctx: &egui::Context) {
    let p = theme::palette(ctx);
    let at = app.batch_anchor.unwrap_or(pos2(560.0, 160.0)) + vec2(0.0, 8.0);
    let mut apply = false;
    let mut cancel = false;
    egui::Area::new(egui::Id::unique("batch-tags"))
        .order(egui::Order::Foreground)
        .fixed_pos(at)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(p.surface_high)
                .corner_radius(CornerRadius::same(20))
                .inner_margin(Margin::same(14))
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(60),
                })
                .show(ui, |ui| {
                    ui.set_width(320.0);
                    let Some(b) = app.batch_tags.as_mut() else {
                        return;
                    };
                    ui.label(
                        RichText::new(format!("給 {} 張加標籤", b.total))
                            .family(theme::bold())
                            .size(theme::LABEL_LARGE)
                            .color(p.on_surface),
                    );
                    ui.add_space(6.0);
                    let resp = widgets::text_field(
                        ui,
                        "batch-tag-input",
                        &mut b.input,
                        "打字新增標籤",
                        false,
                        ui.available_width(),
                    );
                    if !resp.has_focus() && ui.memory(|m| m.focused().is_none()) {
                        resp.request_focus();
                    }
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        apply = true;
                    }
                    ui.add_space(4.0);
                    if let Some(name) = b.typed_is_new()
                        && pop_row(
                            ui,
                            p,
                            None,
                            &format!("加標籤「{name}」"),
                            Some("新的"),
                            true,
                        )
                        .clicked()
                    {
                        b.add_typed();
                    }
                    let total = b.total;
                    let mut toggle = None;
                    for r in b.present.iter() {
                        let note = format!("{}／{total} 張有", r.have);
                        let note = if r.new { "新的".to_string() } else { note };
                        if pop_row(ui, p, Some(r.want), &r.name, Some(&note), false).clicked() {
                            toggle = Some(r.name.clone());
                        }
                    }
                    if !b.common.is_empty() {
                        ui.label(
                            RichText::new("常用")
                                .size(theme::CAPTION)
                                .color(p.on_surface_variant),
                        );
                        for r in b.common.iter() {
                            if pop_row(ui, p, Some(r.want), &r.name, None, false).clicked() {
                                toggle = Some(r.name.clone());
                            }
                        }
                    }
                    if let Some(name) = toggle {
                        b.toggle(&name);
                    }
                    ui.add_space(6.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        apply |= widgets::button(ui, widgets::Kind::Filled, None, "套用", true)
                            .clicked();
                        cancel =
                            widgets::button(ui, widgets::Kind::Text, None, "取消", true).clicked();
                    });
                });
        });
    if apply {
        app.apply_batch_tags();
    } else if cancel {
        app.batch_tags = None;
    }
}

/// 浮動面板的一列：勾選框（或加號）、名字、右邊的小字。
fn pop_row(
    ui: &mut Ui,
    p: &theme::Palette,
    mark: Option<Mark>,
    label: &str,
    note: Option<&str>,
    highlight: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if highlight || resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(10), p.primary.gamma_multiply(0.10));
    }
    let box_rect =
        Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(18.0, 18.0));
    match mark {
        Some(m) => tri_check(ui.painter(), p, box_rect, m),
        None => icons::paint(ui.painter(), box_rect.expand(2.0), Icon::Plus, p.primary),
    }
    ui.painter().text(
        pos2(rect.left() + 42.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(theme::BODY),
        p.on_surface,
    );
    if let Some(n) = note {
        ui.painter().text(
            pos2(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            n,
            FontId::proportional(theme::LABEL),
            p.on_surface_variant,
        );
    }
    resp
}

fn filter_row(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    egui::Panel::top("filters")
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(p.surface).inner_margin(Margin {
            left: SIDE,
            right: SIDE,
            top: 2,
            bottom: 12,
        }))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let right_w = 250.0;
                let mut room = ui.available_width() - right_w;
                let fav = app.filter.favorite;
                room -= widgets::filter_chip_width(ui, true, "收藏", fav) + 8.0;
                if widgets::filter_chip(ui, Some(Icon::Star), "收藏", fav).clicked() {
                    app.filter.favorite = !fav;
                    app.refilter();
                }
                if let Some(d) = app.filter.derived_of {
                    let label = "改過的版本";
                    room -= widgets::filter_chip_width(ui, true, label, true) + 8.0;
                    if widgets::filter_chip(ui, Some(Icon::Close), label, true)
                        .on_hover_text("點一下回到全部")
                        .clicked()
                    {
                        app.filter.derived_of = None;
                        app.refilter();
                        app.nav.select(d);
                    }
                }
                let gif_w = widgets::filter_chip_width(ui, false, "GIF", app.filter.gif) + 8.0;
                room -= gif_w;
                let mut tags: Vec<String> = app.filter.tags.clone();
                for (t, _) in app.tags.iter().take(MAX_TAG_CHIPS) {
                    if !tags.contains(t) {
                        tags.push(t.clone());
                    }
                }
                for t in tags {
                    let on = app.filter.tags.contains(&t);
                    let label = format!("#{t}");
                    let w = widgets::filter_chip_width(ui, on, &label, on) + 8.0;
                    if w > room {
                        break;
                    }
                    room -= w;
                    let icon = on.then_some(Icon::Tag);
                    if widgets::filter_chip(ui, icon, &label, on).clicked() {
                        if on {
                            app.filter.tags.retain(|x| *x != t);
                        } else {
                            app.filter.tags.push(t.clone());
                        }
                        app.refilter();
                    }
                }
                if widgets::filter_chip(ui, None, "GIF", app.filter.gif).clicked() {
                    app.filter.gif = !app.filter.gif;
                    app.refilter();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    sort_menu(app, ui);
                    let (r, _) = ui.allocate_exact_size(vec2(1.0, 22.0), Sense::hover());
                    ui.painter().vline(
                        r.center().x,
                        r.y_range(),
                        Stroke::new(1.0, p.outline_variant),
                    );
                    let filtering = !app.query.trim().is_empty() || !app.filter.is_empty();
                    let count = if filtering {
                        format!("符合 {} 張", app.shown.len())
                    } else {
                        format!("共 {} 張", app.all.len())
                    };
                    ui.label(
                        RichText::new(count)
                            .size(theme::LABEL_LARGE)
                            .color(p.on_surface_variant),
                    );
                });
            });
        });
}

fn sort_menu(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let label = app.order.label();
    let font = FontId::proportional(theme::LABEL_LARGE);
    let w = 12.0 + 20.0 + 6.0 + widgets::text_width(ui, label, font.clone()) + 6.0 + 16.0 + 8.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("排序");
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(18),
            widgets::blend(p.surface, p.on_surface, 0.08),
        );
    }
    icons::paint(
        ui.painter(),
        icons::square(pos2(rect.left() + 22.0, rect.center().y), 20.0),
        Icon::Sort,
        p.on_surface_variant,
    );
    ui.painter().text(
        pos2(rect.left() + 38.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        p.on_surface,
    );
    icons::paint(
        ui.painter(),
        icons::square(pos2(rect.right() - 16.0, rect.center().y), 16.0),
        Icon::ChevronDown,
        p.on_surface_variant,
    );
    egui::Popup::menu(&resp).show(|ui| {
        ui.set_min_width(140.0);
        for o in Order::ALL {
            if ui.selectable_label(app.order == o, o.label()).clicked() {
                app.order = o;
                app.reload();
                ui.close();
            }
        }
    });
}

fn import_strip(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let Some(job) = &app.job else { return };
    let pr = job.progress.clone();
    let mut stop = false;
    egui::Panel::top("import")
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(p.surface).inner_margin(Margin {
            left: SIDE,
            right: SIDE,
            top: 0,
            bottom: 10,
        }))
        .show(ui, |ui| {
            egui::Frame::new()
                .fill(p.surface_low)
                .corner_radius(CornerRadius::same(20))
                .inner_margin(Margin {
                    left: 16,
                    right: 12,
                    top: 8,
                    bottom: 8,
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                        icons::paint(ui.painter(), r, Icon::Import, p.primary_text);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;
                            ui.label(
                                RichText::new(format!("正在匯入「{}」", pr.label))
                                    .size(theme::BODY)
                                    .color(p.on_surface),
                            );
                            let (bar, _) = ui.allocate_exact_size(
                                vec2((ui.available_width() - 260.0).max(120.0), 4.0),
                                Sense::hover(),
                            );
                            let frac = if pr.total == 0 {
                                0.0
                            } else {
                                pr.done as f32 / pr.total as f32
                            };
                            widgets::progress(ui.painter(), p, bar, frac);
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::button(ui, widgets::Kind::Text, None, "停止匯入", true)
                                .clicked()
                            {
                                stop = true;
                            }
                            ui.label(
                                RichText::new(format!(
                                    "{} / {} · 重複略過 {} · 相似 {}",
                                    pr.done,
                                    pr.total,
                                    pr.duplicates.len(),
                                    pr.near
                                ))
                                .size(theme::LABEL)
                                .color(p.on_surface_variant),
                            );
                        });
                    });
                });
        });
    if stop {
        app.stop_job();
    }
}

fn no_results(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    ui.add_space((ui.available_height() * 0.22).max(24.0));
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
        ui.painter()
            .circle_filled(r.center(), 32.0, p.secondary_container);
        icons::paint(
            ui.painter(),
            icons::square(r.center(), 30.0),
            Icon::Search,
            p.on_secondary_container,
        );
        ui.add_space(12.0);
        let q = app.query.trim().to_string();
        let title = if q.is_empty() {
            "沒有符合的圖".to_string()
        } else {
            format!("沒有符合「{q}」的圖")
        };
        ui.label(
            RichText::new(title)
                .family(theme::bold())
                .size(theme::HEADLINE)
                .color(p.on_surface),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new("圖裡的字可能被認成別的字，試試只打兩三個字")
                .size(theme::LABEL_LARGE)
                .color(p.on_surface_variant),
        );
        ui.add_space(12.0);
        let shorter: String = q.chars().take(2).collect();
        let w = if q.chars().count() > 2 { 300.0 } else { 140.0 };
        ui.allocate_ui_with_layout(
            vec2(w, 40.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                if q.chars().count() > 2
                    && widgets::button(
                        ui,
                        widgets::Kind::Tonal,
                        None,
                        &format!("搜「{shorter}」"),
                        true,
                    )
                    .clicked()
                {
                    app.query = shorter.clone();
                    app.refilter();
                }
                if widgets::button(ui, widgets::Kind::Text, None, "清除篩選", true).clicked() {
                    app.query.clear();
                    app.filter = Default::default();
                    app.refilter();
                }
            },
        );
    });
}

/// 縮圖磚要的資料（從 `Item` 抄出來，畫的時候不必借著整個清單）。
#[derive(Debug, Clone, Copy)]
pub struct TileInfo {
    pub id: MemeId,
    pub width: u32,
    pub height: u32,
    pub gif: bool,
    pub favorite: bool,
}

impl TileInfo {
    pub fn of(item: &Item) -> TileInfo {
        TileInfo {
            id: item.id(),
            width: item.facts.width,
            height: item.facts.height,
            gif: item.facts.kind == MediaKind::Gif,
            favorite: item.favorite,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileEvent {
    Select,
    Copy,
    Edit,
    Favorite,
    Reveal,
    Delete,
    /// 右鍵選單「選取」：加進多選。
    Pick,
}

/// 一張縮圖磚：圖（12px 圓角）、選中的 3px 外框、新進來的閃一下、滑過時的複製膠囊／編輯／收藏、複製後的打勾。
pub fn tile(
    app: &mut App,
    ui: &mut Ui,
    rect: Rect,
    info: TileInfo,
    dim: bool,
    interactive: bool,
) -> Option<TileEvent> {
    let p = theme::palette(ui.ctx());
    let resp = if interactive {
        ui.interact(rect, egui::Id::unique(("tile", info.id)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        ui.interact(rect, egui::Id::unique(("tile", info.id)), Sense::hover())
    };
    let radius = CornerRadius::same(12);
    let key = Key {
        id: info.id,
        big: false,
    };
    match app.thumbs.get(key) {
        Some(tex) => {
            let img_rect = layout::contain(rect, info.width, info.height);
            if img_rect.width() < rect.width() - 1.0 || img_rect.height() < rect.height() - 1.0 {
                ui.painter().rect_filled(rect, radius, p.surface_container);
            }
            let tint = if dim {
                Color32::from_white_alpha(184)
            } else {
                Color32::WHITE
            };
            egui::Image::from_texture((tex.id(), tex.size_vec2()))
                .corner_radius(radius)
                .tint(tint)
                .paint_at(ui, img_rect);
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
    if let Some(at) = app.flash.get(&info.id) {
        let a = 1.0 - at.elapsed().as_secs_f32() / FLASH_FOR.as_secs_f32();
        if a > 0.0 {
            ui.painter()
                .rect_filled(rect, radius, p.primary_container.gamma_multiply(0.75 * a));
            ui.ctx().request_repaint();
        }
    }
    if info.gif {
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
    let picking = interactive && app.selection.is_active() && app.nav.section() == Section::Wall;
    let picked = picking && app.selection.contains(info.id);
    if app.nav.selected() == Some(info.id) || picked {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(13),
            Stroke::new(3.0, p.primary),
            StrokeKind::Outside,
        );
    }
    if picking {
        pick_mark(
            ui,
            pos2(rect.left() + 10.0 + 13.0, rect.top() + 10.0 + 13.0),
            picked,
        );
    }

    let mut event = None;
    let hovered = interactive && ui.rect_contains_pointer(rect) && !dim && !picking;
    if hovered {
        let copy_font = FontId::new(theme::LABEL, theme::bold());
        let w = 10.0 + 18.0 + 6.0 + widgets::text_width(ui, "複製", copy_font.clone()) + 12.0;
        let pill = Rect::from_min_size(
            pos2(rect.right() - 10.0 - w, rect.bottom() - 10.0 - 32.0),
            vec2(w, 32.0),
        );
        if pill.left() > rect.left() + 50.0 && rect.height() > 70.0 {
            let r = ui
                .interact(pill, egui::Id::unique(("copy", info.id)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let shadow = egui::Shadow {
                offset: [0, 1],
                blur: 4,
                spread: 0,
                color: Color32::from_black_alpha(64),
            };
            ui.painter()
                .add(shadow.as_shape(pill, CornerRadius::same(16)));
            let bg = if r.hovered() {
                widgets::blend(p.primary, Color32::BLACK, 0.12)
            } else {
                p.primary
            };
            ui.painter().rect_filled(pill, CornerRadius::same(16), bg);
            icons::paint(
                ui.painter(),
                icons::square(pos2(pill.left() + 10.0 + 9.0, pill.center().y), 18.0),
                Icon::Copy,
                p.on_primary,
            );
            ui.painter().text(
                pos2(pill.left() + 34.0, pill.center().y),
                Align2::LEFT_CENTER,
                "複製",
                copy_font,
                p.on_primary,
            );
            if r.clicked() {
                event = Some(TileEvent::Copy);
            }
            let edit = Rect::from_center_size(
                pos2(rect.left() + 10.0 + 16.0, pill.center().y),
                vec2(32.0, 32.0),
            );
            let er = ui
                .interact(edit, egui::Id::unique(("edit", info.id)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("編輯");
            ui.painter().circle_filled(
                edit.center(),
                16.0,
                Color32::from_black_alpha(if er.hovered() { 190 } else { 140 }),
            );
            icons::paint(
                ui.painter(),
                icons::square(edit.center(), 18.0),
                Icon::Edit,
                Color32::WHITE,
            );
            if er.clicked() {
                event = Some(TileEvent::Edit);
            }
        }
    }
    if hovered || (info.favorite && !picking) {
        let star = Rect::from_center_size(
            pos2(rect.right() - 10.0 - 14.0, rect.top() + 10.0 + 14.0),
            vec2(28.0, 28.0),
        );
        let sr = if hovered {
            ui.interact(star, egui::Id::unique(("fav", info.id)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(if info.favorite {
                    "從收藏拿掉"
                } else {
                    "加進收藏"
                })
        } else {
            ui.interact(star, egui::Id::unique(("fav", info.id)), Sense::hover())
        };
        ui.painter()
            .circle_filled(star.center(), 14.0, Color32::from_white_alpha(235));
        let (icon, color) = if info.favorite {
            (Icon::StarFilled, p.favorite)
        } else {
            (Icon::Star, Color32::from_rgb(0x44, 0x47, 0x4F))
        };
        icons::paint(
            ui.painter(),
            icons::square(star.center(), 18.0),
            icon,
            color,
        );
        if hovered && sr.clicked() {
            event = Some(TileEvent::Favorite);
        }
    }
    if let Some((id, at)) = app.copied
        && id == info.id
    {
        let e = at.elapsed();
        if e < COPIED_FOR {
            let t = e.as_secs_f32() / 0.25;
            icons::check_badge(
                ui.painter(),
                pos2(rect.right() - 10.0 - 13.0, rect.top() + 10.0 + 13.0),
                13.0,
                p.success,
                t,
            );
            ui.ctx().request_repaint();
        }
    }
    if event.is_none() && interactive && resp.clicked() {
        event = Some(TileEvent::Select);
    }
    if interactive {
        resp.context_menu(|ui| {
            ui.set_min_width(170.0);
            for (ev, label) in [
                (TileEvent::Copy, "複製"),
                (TileEvent::Edit, "編輯"),
                (
                    TileEvent::Favorite,
                    if info.favorite {
                        "從收藏拿掉"
                    } else {
                        "加進收藏"
                    },
                ),
                (TileEvent::Reveal, "在檔案總管顯示"),
                (TileEvent::Pick, "選取（Ctrl＋點、Shift＋點）"),
                (TileEvent::Delete, "刪除（移到回收區）"),
            ]
            .into_iter()
            .filter(|(ev, _)| *ev != TileEvent::Pick || app.nav.section() == Section::Wall)
            {
                if ui.button(label).clicked() {
                    event = Some(ev);
                    ui.close();
                }
            }
        });
    }
    event
}

/// 多選模式時每張左上角的圓：選了是藍底白勾，沒選是半透明白圈。
fn pick_mark(ui: &Ui, center: egui::Pos2, on: bool) {
    let p = theme::palette(ui.ctx());
    if on {
        ui.painter().circle_filled(center, 13.0, p.primary);
        icons::paint(
            ui.painter(),
            icons::square(center, 16.0),
            Icon::Check,
            p.on_primary,
        );
    } else {
        ui.painter()
            .circle_filled(center, 13.0, Color32::from_black_alpha(60));
        ui.painter()
            .circle_stroke(center, 12.0, Stroke::new(2.0, Color32::WHITE));
    }
}

pub fn apply(app: &mut App, id: MemeId, event: TileEvent) {
    match event {
        TileEvent::Select => {
            app.nav.select(id);
        }
        TileEvent::Copy => app.copy(id),
        TileEvent::Edit => app.open_editor(id),
        TileEvent::Favorite => app.toggle_favorite(id),
        TileEvent::Reveal => app.reveal(id),
        TileEvent::Delete => app.delete(id),
        TileEvent::Pick => app.click_tile(id, true, false),
    }
}

fn grid(app: &mut App, ui: &mut Ui) {
    let width = ui.available_width();
    app.layout_for(width);
    let layout = std::mem::take(&mut app.layout);
    let mut area = egui::ScrollArea::vertical()
        .id_salt("wall")
        .auto_shrink(false);
    if let Some(off) = app.bench_offset {
        area = area.vertical_scroll_offset(off);
    } else if std::mem::take(&mut app.scroll_to_top) {
        area = area.vertical_scroll_offset(0.0);
    }
    let mut events: Vec<(MemeId, TileEvent)> = Vec::new();
    area.show_viewport(ui, |ui, viewport| {
        let (all, _) = ui.allocate_exact_size(vec2(width, layout.height + 20.0), Sense::hover());
        let origin = all.min.to_vec2();
        let visible = layout::rows_between(&layout.rows, viewport.min.y, viewport.max.y, 0);
        let around = layout::rows_between(&layout.rows, viewport.min.y, viewport.max.y, 2);
        let items_of =
            |rows: std::ops::Range<usize>| rows.flat_map(|r| layout.rows[r].items.clone());
        let mut wanted: Vec<usize> = items_of(visible.clone()).collect();
        wanted.extend(items_of(around.clone()).filter(|k| {
            !layout.rows[visible.clone()]
                .iter()
                .any(|r| r.items.contains(k))
        }));
        let requests: Vec<_> = wanted
            .iter()
            .map(|&k| app.thumb_request(&app.all[app.shown[k]], false))
            .collect();
        app.thumbs.want(requests);
        app.visible.clear();
        for k in items_of(visible) {
            let item = &app.all[app.shown[k]];
            let info = TileInfo::of(item);
            let cell = layout.cells[k].translate(origin);
            if cell.bottom() < viewport.min.y + all.top() || cell.top() > viewport.max.y + all.top()
            {
                continue;
            }
            app.visible.push(info.id);
            if let Some(e) = tile(app, ui, cell, info, false, app.bench_offset.is_none()) {
                events.push((info.id, e));
            }
        }
    });
    app.layout = layout;
    // 放開滑鼠那一刻按著的修飾鍵（同一格裡修飾鍵可能已經放掉了）。
    let mods = ui.input(|i| {
        i.events
            .iter()
            .rev()
            .find_map(|e| match e {
                egui::Event::PointerButton {
                    pressed: false,
                    modifiers,
                    ..
                } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or(i.modifiers)
    });
    for (id, e) in events {
        match e {
            TileEvent::Select => app.click_tile(id, mods.command, mods.shift),
            e => apply(app, id, e),
        }
    }
}
