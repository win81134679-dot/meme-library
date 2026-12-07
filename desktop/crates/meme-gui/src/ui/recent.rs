//! 「最近」頁：最近用過、最近加入、回收區（剩幾天、還原、全部還原、清空要確認）。依日期分組。

use eframe::egui::{self, Align2, FontId, Margin, Rect, RichText, Sense, Ui, pos2, vec2};
use meme_core::model::{MemeId, Time};
use meme_core::tags::fold;

use crate::app::{App, Dialog, GAP};
use crate::catalog::Item;
use crate::icons::{self, Icon};
use crate::layout;
use crate::nav::RecentTab;
use crate::ui::detail::days_between;
use crate::ui::wall::{self, TileInfo};
use crate::{theme, widgets};

const ROW_H: f32 = 170.0;
const CAPTION_H: f32 = 30.0;

pub fn page(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let tab = app.nav.recent_tab();
    egui::Panel::top("recent-tabs")
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(p.surface).inner_margin(Margin { left: 20, right: 20, top: 2, bottom: 10 }))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let trash_label = format!("回收區 {}", app.trash.len());
                let items = [(None, "最近用過"), (None, "最近加入"), (None, trash_label.as_str())];
                let sel = match tab {
                    RecentTab::Used => 0,
                    RecentTab::Added => 1,
                    RecentTab::Trash => 2,
                };
                if let Some(i) = widgets::segmented(ui, "recent-tabs", &items, sel) {
                    app.nav.set_recent_tab([RecentTab::Used, RecentTab::Added, RecentTab::Trash][i]);
                }
                if tab == RecentTab::Trash && !app.trash.is_empty() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::button(ui, widgets::Kind::DangerText, None, "清空回收區", true).clicked() {
                            app.dialog = Some(Dialog::EmptyTrash(app.trash.len()));
                        }
                        if widgets::button(ui, widgets::Kind::Tonal, Some(Icon::Restore), "全部還原", true).clicked() {
                            app.restore_all();
                        }
                    });
                }
            });
            if tab == RecentTab::Trash {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                    icons::paint(ui.painter(), r, Icon::Info, p.on_surface_variant);
                    ui.label(
                        RichText::new(format!("刪掉的圖在這裡放 {} 才會真的刪除（設定可改）。用編輯器改出來的新圖刪掉，不影響原圖。", app.config.trash_days.label()))
                            .size(theme::LABEL_LARGE)
                            .color(p.on_surface_variant),
                    );
                });
            }
        });
    if tab != RecentTab::Trash && app.detail.is_some() {
        super::detail::panel(app, ui);
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.surface).inner_margin(Margin {
            left: 20,
            right: 20,
            top: 0,
            bottom: 0,
        }))
        .show(ui, |ui| {
            let items: Vec<Item> = filtered(app, tab);
            if items.is_empty() {
                empty(app, ui, tab);
                return;
            }
            let groups = group(&items, tab);
            let mut events: Vec<(MemeId, Event)> = Vec::new();
            let mut wanted = Vec::new();
            egui::ScrollArea::vertical()
                .id_salt(("recent", tab as u8))
                .auto_shrink(false)
                .show(ui, |ui| {
                    let width = ui.available_width();
                    for (title, members) in groups {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(title)
                                .family(theme::bold())
                                .size(theme::LABEL)
                                .color(p.on_surface_variant),
                        );
                        ui.add_space(4.0);
                        let aspects: Vec<f32> = members
                            .iter()
                            .map(|i| layout::clamp_aspect(i.facts.width, i.facts.height))
                            .collect();
                        let caption = if tab == RecentTab::Trash {
                            CAPTION_H
                        } else {
                            0.0
                        };
                        let lay = layout::justify(&aspects, width, ROW_H, GAP);
                        let total = lay.height + caption * lay.rows.len() as f32;
                        let (area, _) = ui.allocate_exact_size(vec2(width, total), Sense::hover());
                        for (r, row) in lay.rows.iter().enumerate() {
                            for k in row.items.clone() {
                                let mut cell = lay.cells[k].translate(area.min.to_vec2());
                                cell = cell.translate(vec2(0.0, caption * r as f32));
                                if !ui.is_rect_visible(cell.expand(ROW_H * 2.0)) {
                                    continue;
                                }
                                wanted.push(app.thumb_request(members[k], false));
                                if !ui.is_rect_visible(cell) {
                                    continue;
                                }
                                let info = TileInfo::of(members[k]);
                                let trash = tab == RecentTab::Trash;
                                if let Some(e) = wall::tile(app, ui, cell, info, trash, !trash) {
                                    events.push((info.id, Event::Tile(e)));
                                }
                                if trash {
                                    let cap = Rect::from_min_size(
                                        pos2(cell.left(), cell.bottom()),
                                        vec2(cell.width(), CAPTION_H),
                                    );
                                    if trash_caption(app, ui, cap, members[k]) {
                                        events.push((info.id, Event::Restore));
                                    }
                                }
                            }
                        }
                        ui.add_space(10.0);
                    }
                });
            app.thumbs.want(wanted);
            for (id, e) in events {
                match e {
                    Event::Tile(t) => wall::apply(app, id, t),
                    Event::Restore => app.restore(id),
                }
            }
        });
}

enum Event {
    Tile(wall::TileEvent),
    Restore,
}

fn filtered(app: &App, tab: RecentTab) -> Vec<Item> {
    let list = match tab {
        RecentTab::Used => &app.recent_used,
        RecentTab::Added => &app.recent_added,
        RecentTab::Trash => &app.trash,
    };
    let q = fold(app.query.trim());
    if q.is_empty() {
        return list.clone();
    }
    list.iter()
        .filter(|it| match tab {
            RecentTab::Trash => app.store.meme(it.id()).ok().flatten().is_some_and(|m| {
                fold(&format!(
                    "{} {} {}",
                    m.note,
                    m.ocr.plain(),
                    m.tags
                        .iter()
                        .map(|t| t.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                ))
                .contains(&q)
            }),
            _ => app.hits.contains_key(&it.id()),
        })
        .cloned()
        .collect()
}

/// 依日期分組：今天、昨天、這週、更早。回收區用刪除的時間，最近用過用使用時間，其他用加入時間。
fn group(items: &[Item], tab: RecentTab) -> Vec<(&'static str, Vec<&Item>)> {
    let now = Time::now();
    let mut out: Vec<(&'static str, Vec<&Item>)> = Vec::new();
    for it in items {
        let at = match tab {
            RecentTab::Used => it.last_used_at.unwrap_or(it.facts.added_at),
            RecentTab::Added => it.facts.added_at,
            RecentTab::Trash => it.deleted_at.unwrap_or(it.facts.added_at),
        };
        let title = match days_between(at, now) {
            ..=0 => "今天",
            1 => "昨天",
            2..=6 => "這週",
            _ => "更早",
        };
        match out.last_mut() {
            Some((t, v)) if *t == title => v.push(it),
            _ => out.push((title, vec![it])),
        }
    }
    out
}

/// 回收區縮圖下面那一行：「剩 N 天」與「還原」。回傳有沒有按還原。
fn trash_caption(app: &App, ui: &mut Ui, rect: Rect, item: &Item) -> bool {
    let p = app.palette();
    let left = item.days_left(Time::now(), app.config.trash_days.days());
    let text = if left == 0 {
        "今天到期".to_string()
    } else {
        format!("剩 {left} 天")
    };
    ui.painter().text(
        pos2(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(theme::LABEL),
        p.on_surface_variant,
    );
    let font = FontId::new(theme::LABEL, theme::bold());
    let w = 16.0 + 6.0 + widgets::text_width(ui, "還原", font.clone()) + 8.0;
    let r = Rect::from_min_size(
        pos2(rect.right() - w - 4.0, rect.top() + 2.0),
        vec2(w, rect.height() - 4.0),
    );
    let resp = ui
        .interact(r, egui::Id::unique(("restore", item.id())), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() {
        ui.painter().rect_filled(
            r,
            egui::CornerRadius::same(13),
            p.primary_text.gamma_multiply(0.08),
        );
    }
    icons::paint(
        ui.painter(),
        icons::square(pos2(r.left() + 12.0, r.center().y), 16.0),
        Icon::Restore,
        p.primary_text,
    );
    ui.painter().text(
        pos2(r.left() + 24.0, r.center().y),
        Align2::LEFT_CENTER,
        "還原",
        font,
        p.primary_text,
    );
    resp.clicked()
}

fn empty(app: &App, ui: &mut Ui, tab: RecentTab) {
    let p = app.palette();
    let keep = format!("刪掉的圖會在這裡放 {}", app.config.trash_days.label());
    let (title, caption) = match (tab, app.query.trim().is_empty()) {
        (_, false) => ("沒有符合的圖", "試試別的字，或到圖牆搜尋全部"),
        (RecentTab::Used, _) => ("還沒用過任何一張", "在圖牆按「複製」之後，會依時間排在這裡"),
        (RecentTab::Added, _) => ("還沒有圖", "拖圖進視窗或按 Ctrl+V 收進來"),
        (RecentTab::Trash, _) => ("回收區是空的", keep.as_str()),
    };
    ui.add_space((ui.available_height() * 0.25).max(24.0));
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
        ui.painter()
            .circle_filled(r.center(), 32.0, p.secondary_container);
        let icon = if tab == RecentTab::Trash {
            Icon::Trash
        } else {
            Icon::Clock
        };
        icons::paint(
            ui.painter(),
            icons::square(r.center(), 30.0),
            icon,
            p.on_secondary_container,
        );
        ui.add_space(12.0);
        ui.label(
            RichText::new(title)
                .family(theme::bold())
                .size(theme::TITLE)
                .color(p.on_surface),
        );
        ui.label(
            RichText::new(caption)
                .size(theme::LABEL_LARGE)
                .color(p.on_surface_variant),
        );
    });
}
