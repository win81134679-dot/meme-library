//! 主視窗的畫面：頂列（產品名、搜尋框、三段導覽）＋目前這一頁＋浮在上面的對話框與 snackbar。

pub mod detail;
pub mod dialogs;
pub mod first_run;
pub mod quick;
pub mod recent;
pub mod settings;
pub mod states;
#[cfg(test)]
mod tests;
pub mod wall;

use eframe::egui::{self, Margin, RichText, Ui, vec2};

use crate::app::{App, SnackAction};
use crate::icons::Icon;
use crate::nav::{RecentTab, Section};
use crate::{theme, widgets};

const APP_NAME: &str = "梗圖庫";

pub fn draw(app: &mut App, ui: &mut Ui) {
    if let Some(id) = app.nav.editor() {
        crate::editor::draw(app, ui, id);
        snack(app, ui.ctx());
        return;
    }
    crate::editor::release(app);
    keys(app, ui.ctx());
    if app.show_states {
        states::draw(app, ui);
        return;
    }
    top_bar(app, ui);
    match app.nav.section() {
        Section::Wall => wall::page(app, ui),
        Section::Recent => recent::page(app, ui),
        Section::Settings => settings::page(app, ui),
    }
    dialogs::draw(app, ui.ctx());
    snack(app, ui.ctx());
}

fn top_bar(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let frame = egui::Frame::new().fill(p.surface).inner_margin(Margin {
        left: 20,
        right: 20,
        top: 14,
        bottom: 10,
    });
    egui::Panel::top("top")
        .show_separator_line(false)
        .frame(frame)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                let (logo, _) = ui.allocate_exact_size(vec2(40.0, 40.0), egui::Sense::hover());
                widgets::logo(ui.painter(), logo);
                if ui.available_width() > 760.0 {
                    ui.add_space(-6.0);
                    ui.label(
                        RichText::new(APP_NAME)
                            .family(theme::bold())
                            .size(theme::APP_NAME)
                            .color(p.on_surface),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let items = [
                        (Some(Icon::Grid), "圖牆"),
                        (Some(Icon::Clock), "最近"),
                        (Some(Icon::Settings), "設定"),
                    ];
                    let selected = Section::ALL
                        .iter()
                        .position(|s| *s == app.nav.section())
                        .unwrap_or(0);
                    if let Some(i) = widgets::segmented(ui, "nav", &items, selected) {
                        app.nav.go(Section::ALL[i]);
                    }
                    let width = ui.available_width().max(140.0);
                    let hint = search_hint(app);
                    let resp = if app.nav.section() == Section::Settings {
                        widgets::search_field(ui, &mut app.settings_query, hint, "Ctrl+F", width)
                    } else {
                        widgets::search_field(ui, &mut app.query, hint, "Ctrl+F", width)
                    };
                    if std::mem::take(&mut app.focus_search) {
                        resp.request_focus();
                    }
                    if resp.changed() {
                        app.refilter();
                    }
                });
            });
        });
}

fn search_hint(app: &App) -> &'static str {
    match app.nav.section() {
        Section::Wall if app.is_empty_library() => "還沒有圖，先收幾張進來",
        Section::Wall => "搜尋圖裡的字、標籤、備註",
        Section::Recent if app.nav.recent_tab() == RecentTab::Trash => "搜尋回收區",
        Section::Recent => "搜尋最近的圖",
        Section::Settings => "搜尋設定",
    }
}

/// 鍵盤：Ctrl+F 搜尋、Esc 退一步、Delete 刪、Ctrl+C 複製、左右換張、Ctrl+V 收圖。
fn keys(app: &mut App, ctx: &egui::Context) {
    if app.dialog.is_some()
        || !app.near.is_empty()
        || app.report.is_some()
        || app.resident.recording
    {
        return;
    }
    let typing = ctx.egui_wants_keyboard_input();
    let (events, ctrl_f, esc, del, left, right) = ctx.input(|i| {
        (
            i.events.clone(),
            i.modifiers.command && i.key_pressed(egui::Key::F),
            i.key_pressed(egui::Key::Escape),
            i.key_pressed(egui::Key::Delete),
            i.key_pressed(egui::Key::ArrowLeft),
            i.key_pressed(egui::Key::ArrowRight),
        )
    });
    if ctrl_f {
        app.focus_search = true;
    }
    let on_wall = app.nav.section() == Section::Wall;
    if esc && on_wall && app.batch_tags.is_some() {
        app.batch_tags = None;
    } else if esc && on_wall && app.selection.is_active() {
        app.clear_selection();
    } else if esc {
        if typing && !app.query.is_empty() && app.nav.section() != Section::Settings {
            app.query.clear();
            app.refilter();
        } else if !app.nav.back() && typing {
            ctx.memory_mut(|m| m.stop_text_input());
        }
    }
    let selected = app.nav.selected();
    for e in events {
        match e {
            egui::Event::PasteImage(_) => app.paste_from_clipboard(),
            egui::Event::Paste(_) if !typing => app.paste_from_clipboard(),
            egui::Event::Copy if !typing => {
                if let Some(id) = selected {
                    app.copy(id);
                }
            }
            _ => {}
        }
    }
    if typing {
        return;
    }
    if on_wall && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A)) {
        app.select_all();
    }
    if del && on_wall && app.selection.is_active() {
        app.delete_selection();
    } else if del && let Some(id) = selected {
        app.delete(id);
    }
    if (left || right)
        && let Some(id) = selected
    {
        let ids = wall::current_ids(app);
        if let Some(pos) = ids.iter().position(|x| *x == id) {
            let next = if right { pos + 1 } else { pos.wrapping_sub(1) };
            if let Some(n) = ids.get(next) {
                app.nav.select(*n);
            }
        }
    }
}

fn snack(app: &mut App, ctx: &egui::Context) {
    let Some(s) = &app.snack else { return };
    // 相似圖對話框開著時不疊一條「新增 N 張」蓋住它的按鈕列。
    if !app.near.is_empty() {
        return;
    }
    let action = s.action.as_ref().map(|a| match a {
        SnackAction::UndoDelete(_) | SnackAction::UndoDeleteMany(_) => "復原",
    });
    let text = s.text.clone();
    if widgets::snackbar(ctx, &text, action) {
        match app.snack.take().and_then(|s| s.action) {
            Some(SnackAction::UndoDelete(id)) => {
                app.restore(id);
                app.nav.go(Section::Wall);
                app.nav.select(id);
            }
            Some(SnackAction::UndoDeleteMany(ids)) => {
                app.restore_many(&ids);
                app.nav.go(Section::Wall);
            }
            None => {}
        }
    }
}
