//! `--page states`：把幾種狀態並排畫成一張，對照草圖「桌面-10 各種狀態」。每一格都呼叫正式畫面用的同一個元件。

use eframe::egui::{self, CornerRadius, Margin, RichText, Sense, Ui, vec2};

use crate::app::App;
use crate::icons::{self, Icon};
use crate::import::{Failure, Progress};
use crate::ui::dialogs;
use crate::{theme, widgets};

type Cell = fn(&mut App, &mut Ui);

pub fn draw(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(p.surface_highest)
                .inner_margin(Margin::same(24)),
        )
        .show(ui, |ui| {
            let cells: [(&str, Cell); 6] = [
                ("圖牆搜尋找不到", no_results),
                ("Windows 沒裝中文文字辨識", no_chinese),
                ("匯入中", importing),
                ("匯入完成，有幾張沒匯入", report),
                ("同步失敗（設定頁）", sync_failed),
                ("清空回收區（唯一會跳確認的刪除）", empty_trash),
            ];
            let cols = 3;
            let w = (ui.available_width() - 24.0 * (cols as f32 - 1.0)) / cols as f32;
            let h = (ui.available_height() - 24.0 - 2.0 * 28.0) / 2.0;
            for row in cells.chunks(cols) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 24.0;
                    for (title, f) in row {
                        ui.allocate_ui(vec2(w, h + 28.0), |ui| {
                            ui.set_width(w);
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(*title)
                                        .family(theme::bold())
                                        .size(theme::TITLE)
                                        .color(p.on_surface),
                                );
                                egui::Frame::new()
                                    .fill(p.surface)
                                    .corner_radius(CornerRadius::same(24))
                                    .inner_margin(Margin::same(20))
                                    .show(ui, |ui| {
                                        ui.set_width(w - 40.0);
                                        ui.set_height(h - 40.0);
                                        f(app, ui);
                                    });
                            });
                        });
                    }
                });
                ui.add_space(12.0);
            }
        });
}

fn no_results(_: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let mut q = "加班到天亮".to_string();
    widgets::search_field(ui, &mut q, "", "Ctrl+F", ui.available_width());
    ui.add_space(20.0);
    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new("沒有符合「加班到天亮」的圖")
                .family(theme::bold())
                .size(theme::TITLE + 2.0)
                .color(p.on_surface),
        );
        ui.label(
            RichText::new("圖裡的字可能被認成別的字，試試只打兩三個字")
                .size(theme::LABEL)
                .color(p.on_surface_variant),
        );
        ui.add_space(8.0);
        ui.allocate_ui_with_layout(
            vec2(240.0, 40.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                widgets::button(ui, widgets::Kind::Tonal, None, "搜「加班」", true);
                widgets::button(ui, widgets::Kind::Text, None, "清除篩選", true);
            },
        );
    });
}

fn no_chinese(_: &mut App, ui: &mut Ui) {
    let status = meme_core::ocr::LanguageStatus {
        using: Some("en-US".into()),
        installed: vec!["en-US".into()],
    };
    widgets::banner(
        ui,
        widgets::Tone::Note,
        &format!(
            "圖裡的字還不能搜：這台 Windows 沒裝繁體中文的文字辨識。{}；裝好後會自動補辨識。",
            status.chinese_hint().unwrap_or_default()
        ),
    );
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        widgets::button(
            ui,
            widgets::Kind::Tonal,
            None,
            "開啟 Windows 語言設定",
            true,
        );
    });
}

fn importing(app: &mut App, ui: &mut Ui) {
    let p = app.palette();
    egui::Frame::new()
        .fill(p.surface_low)
        .corner_radius(CornerRadius::same(20))
        .inner_margin(Margin {
            left: 16,
            right: 12,
            top: 10,
            bottom: 10,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                icons::paint(ui.painter(), r, Icon::Import, p.primary_text);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("正在匯入「下載\\梗圖」")
                            .size(theme::BODY)
                            .color(p.on_surface),
                    );
                    let (bar, _) = ui.allocate_exact_size(
                        vec2(ui.available_width() - 10.0, 4.0),
                        Sense::hover(),
                    );
                    widgets::progress(ui.painter(), p, bar, 0.36);
                    ui.label(
                        RichText::new("120 / 336 · 重複略過 6 · 相似 2")
                            .size(theme::LABEL)
                            .color(p.on_surface_variant),
                    );
                });
            });
        });
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        widgets::button(ui, widgets::Kind::Text, None, "停止匯入", true);
    });
}

fn report(_: &mut App, ui: &mut Ui) {
    let r = Progress {
        label: "下載\\梗圖".into(),
        total: 339,
        done: 339,
        added: (0..336)
            .map(|n| meme_core::model::MemeId::from_parts(1_765_000_000_000 + n, u128::from(n)))
            .collect(),
        duplicates: vec![],
        near: 0,
        failed: vec![
            Failure {
                name: "IMG_2231.heic".into(),
                reason: "還不支援 HEIC，先用相簿另存成 JPEG".into(),
            },
            Failure {
                name: "壞掉了.png".into(),
                reason: "檔案損毀，打不開".into(),
            },
            Failure {
                name: "跳舞.mp4".into(),
                reason: "影片要等之後的版本".into(),
            },
        ],
        finished: true,
        stopped: false,
    };
    let w = ui.available_width();
    let _ = dialogs::report_body(ui, &r, w);
}

fn sync_failed(_: &mut App, ui: &mut Ui) {
    widgets::banner(
        ui,
        widgets::Tone::Error,
        "手機連不到這台電腦：192.168.25.4:45790 綁不上。連上 VPN 後重開梗圖庫會自動補同步，不會遺漏。",
    );
    ui.add_space(10.0);
    widgets::banner(
        ui,
        widgets::Tone::Error,
        "雲端推送失敗：儲存桶回 403（金鑰不對或沒有權限）。到 設定 › 雲端 按「測試連線」檢查。",
    );
}

fn empty_trash(_: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    egui::Frame::new()
        .fill(p.surface_high)
        .corner_radius(CornerRadius::same(28))
        .inner_margin(Margin::same(24))
        .show(ui, |ui| {
            let w = ui.available_width();
            let _ = dialogs::empty_trash_body(ui, 6, w);
        });
}
