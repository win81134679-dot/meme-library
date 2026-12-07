//! 設定頁：三欄群組卡（視窗窄時變兩欄、一欄）。一般、外觀｜手機同步、雲端｜梗圖庫、文字辨識、關於。

use eframe::egui::{
    self, Align2, CornerRadius, FontId, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2,
};
use meme_core::model::Time;
use meme_core::tags::fold;

use crate::app::App;
use crate::config::{ThemeChoice, ThumbSize, TrashDays};
use crate::hotkey::{Hotkey, Status};
use crate::icons::{self, Icon};
use crate::services::ServerState;
use crate::ui::detail::{date, human_bytes};
use crate::{theme, widgets};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Card {
    General,
    Look,
    Phone,
    Cloud,
    Library,
    Ocr,
    About,
}

impl Card {
    fn keywords(self) -> &'static str {
        match self {
            Card::General => {
                "一般 快捷鍵 快速面板 ctrl alt m 剪貼簿 貼上 開機 啟動 系統匣 關閉 附上檔案 discord gif"
            }
            Card::Look => "外觀 主題 深色 淺色 跟隨系統 縮圖大小",
            Card::Phone => "手機同步 配對 qr pin 號碼 裝置 移除 電腦名稱 暫停 vpn 伺服器",
            Card::Cloud => {
                "雲端 儲存桶 s3 r2 b2 minio endpoint bucket region access key secret 金鑰 推送 分享連結"
            }
            Card::Library => "梗圖庫 位置 資料夾 用量 匯入 回收區 保留 天數 重建縮圖",
            Card::Ocr => "文字辨識 ocr 語言 中文 辨識",
            Card::About => "關於 版本 右鍵選單 更新 檢查更新 新版 下載 安裝",
        }
    }
}

pub fn page(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    app.ensure_pairing();
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.surface).inner_margin(Margin {
            left: 20,
            right: 20,
            top: 4,
            bottom: 0,
        }))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("settings")
                .auto_shrink(false)
                .show(ui, |ui| {
                    let q = fold(app.settings_query.trim());
                    let shown = |c: Card| q.is_empty() || fold(c.keywords()).contains(&q);
                    let columns: [&[Card]; 3] = [
                        &[Card::General, Card::Look],
                        &[Card::Phone, Card::Cloud],
                        &[Card::Library, Card::Ocr, Card::About],
                    ];
                    let width = ui.available_width();
                    let n = if width >= 1000.0 {
                        3
                    } else if width >= 640.0 {
                        2
                    } else {
                        1
                    };
                    let cols: Vec<Vec<Card>> = match n {
                        3 => columns.iter().map(|c| c.to_vec()).collect(),
                        2 => vec![
                            vec![
                                Card::General,
                                Card::Look,
                                Card::Library,
                                Card::Ocr,
                                Card::About,
                            ],
                            vec![Card::Phone, Card::Cloud],
                        ],
                        _ => vec![columns.concat()],
                    };
                    let cols: Vec<Vec<Card>> = cols
                        .into_iter()
                        .map(|c| c.into_iter().filter(|x| shown(*x)).collect())
                        .collect();
                    if cols.iter().all(Vec::is_empty) {
                        ui.add_space(40.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "沒有跟「{}」有關的設定",
                                    app.settings_query.trim()
                                ))
                                .size(theme::BODY)
                                .color(p.on_surface_variant),
                            );
                        });
                        return;
                    }
                    ui.columns(n, |uis| {
                        for (ui, cards) in uis.iter_mut().zip(cols) {
                            // columns 給的是左右撐滿的版面，換行的說明文字會被左右對齊、中英文之間拉出大空隙。
                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                ui.spacing_mut().item_spacing.y = 12.0;
                                for c in cards {
                                    draw_card(app, ui, c);
                                }
                            });
                        }
                    });
                    ui.add_space(20.0);
                });
        });
}

fn draw_card(app: &mut App, ui: &mut Ui, card: Card) {
    match card {
        Card::General => general(app, ui),
        Card::Look => look(app, ui),
        Card::Phone => phone(app, ui),
        Card::Cloud => cloud(app, ui),
        Card::Library => library(app, ui),
        Card::Ocr => ocr(app, ui),
        Card::About => about(app, ui),
    }
}

fn general(app: &mut App, ui: &mut Ui) {
    let mut save = false;
    widgets::card(ui, "一般", |ui| {
        // 程式不自己寫開機自啟動（會被防毒擋，也不該偷偷改），由安裝程式的選項決定。
        widgets::setting_row(
            ui,
            "開機時在背景啟動",
            Some("由安裝程式設定；要改請重新執行安裝並勾選或取消「開機時啟動」"),
            |_| {},
        );
        widgets::divider(ui);
        widgets::setting_row(
            ui,
            "按 X 時縮到系統匣",
            Some("關掉的話，按 X 就結束梗圖庫，快捷鍵也跟著不能用"),
            |ui| {
                save |= widgets::switch(ui, &mut app.config.close_to_tray).changed();
            },
        );
        widgets::divider(ui);
        hotkey_row(app, ui);
        widgets::divider(ui);
        widgets::setting_row(
            ui,
            "複製時同時附上檔案",
            Some("Discord 貼 GIF 才會動；附件名是圖的標題"),
            |ui| {
                save |= widgets::switch(ui, &mut app.config.attach_file).changed();
            },
        );
        widgets::divider(ui);
        widgets::setting_row(
            ui,
            "收圖",
            Some("在這個視窗按 Ctrl+V，或把檔案、資料夾拖進來"),
            |ui| {
                widgets::kbd_inline(ui, "Ctrl + V");
            },
        );
    });
    if save {
        app.save_config();
    }
}

/// 快速面板的快捷鍵：現在的組合、被別的程式佔用時的錯誤列、「變更」後等使用者按新的組合。
fn hotkey_row(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let current = app.config.hotkey;
    widgets::setting_row(
        ui,
        "快速面板快捷鍵",
        Some("在任何程式按下叫出搜尋；Word 裡會蓋過它的「插入註解」"),
        |ui| widgets::kbd_inline(ui, &current.spaced()),
    );
    if !app.resident.recording {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 40.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                if current != Hotkey::default()
                    && widgets::button(ui, widgets::Kind::Text, None, "重設", true).clicked()
                {
                    app.register_hotkey(Hotkey::default());
                }
                if widgets::button(ui, widgets::Kind::Tonal, None, "變更", true).clicked() {
                    app.resident.recording = true;
                    app.resident.record_error = None;
                }
            },
        );
    }
    let problem = match &app.resident.hotkey {
        Status::Taken(k) => Some(format!(
            "{} 這組快捷鍵被其他程式佔用，快速面板現在叫不出來。按「變更」換一組。",
            k.spaced()
        )),
        Status::Failed(k, e) => Some(format!(
            "{} 註冊失敗（{e}）。按「變更」換一組。",
            k.spaced()
        )),
        Status::Off | Status::Registered(_) => None,
    };
    if let Some(text) = problem {
        widgets::banner(ui, widgets::Tone::Error, &text);
    }
    if !app.resident.recording {
        return;
    }
    let pressed = ui.ctx().input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => Some((*key, *modifiers)),
            _ => None,
        })
    });
    match pressed {
        Some((egui::Key::Escape, _)) => app.resident.recording = false,
        Some((key, mods)) => match Hotkey::from_egui(key, mods) {
            Some(Ok(k)) => {
                app.resident.recording = false;
                app.register_hotkey(k);
            }
            Some(Err(e)) => app.resident.record_error = Some(e),
            None => {}
        },
        None => {}
    }
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(16), p.surface);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(16),
        Stroke::new(2.0, p.primary),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        pos2(rect.left() + 14.0, rect.center().y),
        Align2::LEFT_CENTER,
        "按下新的組合…",
        FontId::proportional(theme::LABEL_LARGE),
        p.on_surface_variant,
    );
    let esc = "Esc 取消";
    let w = widgets::text_width(ui, esc, FontId::proportional(theme::CAPTION)) + 12.0;
    widgets::kbd(
        ui.painter(),
        p,
        Rect::from_min_size(
            pos2(rect.right() - 12.0 - w, rect.center().y - 11.0),
            vec2(w, 22.0),
        ),
        esc,
    );
    let note =
        app.resident.record_error.clone().unwrap_or_else(|| {
            "建議：Ctrl + Alt + B、Win + Alt + V（Win 組合要在設定檔裡寫）".into()
        });
    ui.label(
        RichText::new(note)
            .size(theme::CAPTION)
            .color(p.on_surface_variant),
    );
    ui.ctx().request_repaint();
}

fn look(app: &mut App, ui: &mut Ui) {
    widgets::card(ui, "外觀", |ui| {
        widgets::setting_row(ui, "主題", None, |ui| {
            let items: Vec<(Option<Icon>, &str)> =
                ThemeChoice::ALL.iter().map(|t| (None, t.label())).collect();
            let sel = ThemeChoice::ALL
                .iter()
                .position(|t| *t == app.config.theme)
                .unwrap_or(0);
            if let Some(i) = widgets::segmented(ui, "theme", &items, sel) {
                app.config.theme = ThemeChoice::ALL[i];
                app.apply_theme();
                app.save_config();
            }
        });
        widgets::divider(ui);
        widgets::setting_row(ui, "縮圖大小", None, |ui| {
            let items: Vec<(Option<Icon>, &str)> =
                ThumbSize::ALL.iter().map(|t| (None, t.label())).collect();
            let sel = ThumbSize::ALL
                .iter()
                .position(|t| *t == app.config.thumb_size)
                .unwrap_or(1);
            if let Some(i) = widgets::segmented(ui, "thumb-size", &items, sel) {
                app.config.thumb_size = ThumbSize::ALL[i];
                app.save_config();
            }
        });
    });
}

fn phone(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let mut refresh = false;
    let mut resume = false;
    let mut rename = false;
    let mut unpair = None;
    widgets::card(ui, "手機同步", |ui| {
        let Some(pair) = &app.pairing else {
            ui.label(RichText::new("配對碼發不出來，請重開程式").color(p.error));
            return;
        };
        ui.label(
            RichText::new("在手機的「設定 › 連到電腦」掃這個 QR 碼，或輸入下面 6 碼")
                .size(theme::LABEL)
                .color(p.on_surface_variant),
        );
        ui.add_space(8.0);
        ui.horizontal_top(|ui| {
            let side = 140.0;
            let (r, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
            match (&pair.qr, app.qr_hidden) {
                (Some(tex), false) => {
                    // 一格模組對齊整數個實體像素，相機才讀得穩（不做非整數倍的縮放）。
                    let n = tex.size()[0] as f32;
                    let ppp = ui.ctx().pixels_per_point();
                    let k = (side * ppp / n).floor().max(1.0);
                    let code = Rect::from_center_size(r.center(), vec2(n * k / ppp, n * k / ppp));
                    ui.painter()
                        .rect_filled(r, CornerRadius::same(12), egui::Color32::WHITE);
                    egui::Image::from_texture((tex.id(), tex.size_vec2())).paint_at(ui, code);
                }
                (Some(_), true) => {
                    ui.painter()
                        .rect_filled(r, CornerRadius::same(12), p.surface_container);
                    icons::paint(
                        ui.painter(),
                        icons::square(r.center() - vec2(0.0, 10.0), 32.0),
                        Icon::EyeOff,
                        p.on_surface_variant,
                    );
                    ui.painter().text(
                        r.center() + vec2(0.0, 22.0),
                        Align2::CENTER_CENTER,
                        "QR 碼已隱藏",
                        FontId::proportional(theme::LABEL),
                        p.on_surface_variant,
                    );
                }
                (None, _) => {
                    ui.painter()
                        .rect_filled(r, CornerRadius::same(12), p.surface_container);
                    let msg = pair.error.as_deref().unwrap_or("QR 碼畫不出來");
                    ui.put(
                        r.shrink(12.0),
                        egui::Label::new(
                            RichText::new(short_pair_error(msg))
                                .size(theme::CAPTION)
                                .color(p.on_surface_variant),
                        )
                        .wrap(),
                    );
                }
            }
            ui.add_space(4.0);
            ui.vertical(|ui| {
                let pin = pair.pin.as_str();
                let shown = format!("{} {}", &pin[..3], &pin[3..]);
                ui.add(
                    egui::Label::new(
                        RichText::new(shown)
                            .family(theme::bold())
                            .size(30.0)
                            .color(p.on_surface)
                            .extra_letter_spacing(4.0),
                    )
                    .extend(),
                );
                let left = ((pair.expires.0 - Time::now().0).max(0) / 1000) as u64;
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    icons::paint(ui.painter(), r, Icon::Clock, p.on_surface_variant);
                    ui.label(
                        RichText::new(format!("{}:{:02} 後失效", left / 60, left % 60))
                            .size(theme::LABEL)
                            .color(p.on_surface_variant),
                    );
                });
                if let Some(h) = pair.addrs.first() {
                    ui.label(
                        RichText::new(format!("本機 {}", h.ip()))
                            .size(theme::LABEL)
                            .color(p.on_surface_variant),
                    );
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs(1));
            });
        });
        ui.horizontal(|ui| {
            if widgets::button(ui, widgets::Kind::Text, Some(Icon::Refresh), "換一組", true)
                .clicked()
            {
                refresh = true;
            }
            if pair.qr.is_some() {
                let (icon, label) = if app.qr_hidden {
                    (Icon::Eye, "顯示 QR 碼")
                } else {
                    (Icon::EyeOff, "隱藏 QR 碼")
                };
                if widgets::button(ui, widgets::Kind::Text, Some(icon), label, true).clicked() {
                    app.qr_hidden = !app.qr_hidden;
                }
            }
        });
        if pair.has_secret && pair.qr.is_some() {
            ui.add_space(8.0);
            widgets::banner(
                ui,
                widgets::Tone::Note,
                "這個 QR 含雲端金鑰，不要給別人看，也不要截圖傳出去",
            );
        }
        ui.add_space(6.0);
        widgets::divider(ui);
        if app.resident.sync_paused {
            widgets::banner(
                ui,
                widgets::Tone::Note,
                "同步已暫停：手機連不進來，雲端也不推送。恢復後會自動補上，不會遺漏。",
            );
            ui.add_space(4.0);
            if widgets::button(
                ui,
                widgets::Kind::Tonal,
                Some(Icon::Refresh),
                "繼續同步",
                true,
            )
            .clicked()
            {
                resume = true;
            }
        } else {
            match &app.server.state {
                ServerState::Running(addrs) => {
                    let a: Vec<String> = addrs.iter().map(ToString::to_string).collect();
                    status_line(ui, true, &format!("同步伺服器開著：{}", a.join("、")));
                    if let Some(log) = app.server.last_log() {
                        ui.label(
                            RichText::new(format!("最近：{log}"))
                                .size(theme::CAPTION)
                                .color(p.on_surface_variant),
                        );
                    }
                }
                ServerState::Off if app.other_instance => {
                    status_line(ui, false, "另一個梗圖庫視窗開著同步伺服器")
                }
                ServerState::Off => status_line(ui, false, "這次沒有開同步伺服器"),
                ServerState::Failed(e) => {
                    widgets::banner(
                        ui,
                        widgets::Tone::Error,
                        &format!(
                            "手機連不到這台電腦：{e}。連上 VPN 後重開梗圖庫會自動補同步，不會遺漏。"
                        ),
                    );
                }
            }
        }
        widgets::divider(ui);
        if app.devices.is_empty() {
            ui.label(
                RichText::new("還沒有配對的手機")
                    .size(theme::LABEL)
                    .color(p.on_surface_variant),
            );
        }
        let now = Time::now();
        for d in app.devices.clone() {
            if device_row(ui, &d, now) {
                unpair = Some(d);
            }
        }
        widgets::divider(ui);
        ui.label(
            RichText::new("電腦名稱")
                .size(theme::CAPTION)
                .color(p.on_surface_variant),
        );
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 104.0).max(120.0);
            let r =
                widgets::text_field(ui, "pc-name", &mut app.pc_name_input, "這台電腦", false, w);
            ui.add_space(10.0);
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let changed = app.pc_name_input.trim() != app.pc_name();
            if (widgets::button(ui, widgets::Kind::Tonal, None, "儲存", changed).clicked() || enter)
                && changed
            {
                rename = true;
            }
        });
        ui.label(
            RichText::new("手機找電腦、輸入配對碼時看到的名字；清空就用 Windows 的電腦名稱")
                .size(theme::CAPTION)
                .color(p.on_surface_variant),
        );
    });
    if refresh {
        app.refresh_pairing();
    }
    if resume {
        app.toggle_pause();
    }
    if rename {
        app.save_pc_name();
    }
    if let Some(d) = unpair {
        app.dialog = Some(crate::app::Dialog::Unpair(d));
    }
}

/// 一台已配對的手機：名字、最後同步（綠點＝一天內同步過）、配對日期、「移除」。回傳有沒有按移除。
fn device_row(ui: &mut Ui, d: &meme_core::token::PairedDevice, now: Time) -> bool {
    let p = theme::palette(ui.ctx());
    let mut clicked = false;
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
        ui.painter()
            .circle_filled(r.center(), 22.0, p.secondary_container);
        ui.painter()
            .circle_stroke(r.center(), 22.0, Stroke::new(2.0, p.primary));
        icons::paint(
            ui.painter(),
            icons::square(r.center(), 22.0),
            Icon::Phone,
            p.on_secondary_container,
        );
        let fresh = d
            .last_sync_at
            .is_some_and(|t| now.0 - t.0 < 24 * 3600 * 1000);
        if fresh {
            let dot = r.right_bottom() - vec2(6.0, 6.0);
            ui.painter().circle_filled(dot, 6.0, p.surface_low);
            ui.painter().circle_filled(dot, 4.5, p.success);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            clicked = widgets::button(ui, widgets::Kind::DangerText, None, "移除", true)
                .on_hover_text("這支手機要重新配對才能再同步")
                .clicked();
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(crate::app::device_label(&d.name))
                        .size(theme::BODY)
                        .color(p.on_surface),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "{} · {}配對",
                            crate::app::last_sync_text(d.last_sync_at, now),
                            date(d.paired_at)
                        ))
                        .size(theme::CAPTION)
                        .color(p.on_surface_variant),
                    )
                    .wrap(),
                );
            });
        });
    });
    clicked
}

fn short_pair_error(e: &str) -> String {
    if e.contains("沒有電腦位址也沒有雲端設定") {
        "還沒有手機連得到的位址：連上 VPN 重開程式，或在下面填雲端儲存桶".into()
    } else {
        e.to_string()
    }
}

fn status_line(ui: &mut Ui, ok: bool, text: &str) {
    let p = theme::palette(ui.ctx());
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(12.0, 18.0), Sense::hover());
        ui.painter()
            .circle_filled(r.center(), 4.5, if ok { p.success } else { p.outline });
        ui.add(
            egui::Label::new(
                RichText::new(text)
                    .size(theme::LABEL)
                    .color(p.on_surface_variant),
            )
            .wrap(),
        );
    });
}

fn cloud(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let mut save = false;
    let mut test = false;
    let mut push = false;
    let mut clear = false;
    let busy_test = app.cloud.test.is_some();
    let busy_sync = app.cloud.sync.is_some();
    let configured = app.config.cloud.is_some();
    widgets::card(ui, "雲端儲存桶（選用）", |ui| {
        ui.label(
            RichText::new("不在 VPN 上時，手機改從你自己的雲端儲存桶下載與分享。")
                .size(theme::LABEL)
                .color(p.on_surface_variant),
        );
        ui.label(
            RichText::new("支援 S3 相容的服務：Cloudflare R2、Backblaze B2、MinIO")
                .size(theme::LABEL)
                .color(p.on_surface_variant),
        );
        ui.label(
            RichText::new("雲端儲存桶保持私有，分享連結 7 天後失效。")
                .size(theme::LABEL)
                .color(p.on_surface_variant),
        );
        ui.add_space(6.0);
        let w = ui.available_width();
        let f = &mut app.cloud.form;
        for (label, id, value, hint) in [
            (
                "Endpoint",
                "cloud-endpoint",
                &mut f.endpoint,
                "https://<帳號>.r2.cloudflarestorage.com",
            ),
            ("Bucket", "cloud-bucket", &mut f.bucket, "memes"),
            ("Region", "cloud-region", &mut f.region, "auto"),
            (
                "Access key",
                "cloud-access",
                &mut f.access_key,
                "存取金鑰 ID",
            ),
        ] {
            ui.label(
                RichText::new(label)
                    .size(theme::CAPTION)
                    .color(p.on_surface_variant),
            );
            widgets::text_field(ui, id, value, hint, false, w);
        }
        ui.label(
            RichText::new("Secret")
                .size(theme::CAPTION)
                .color(p.on_surface_variant),
        );
        ui.horizontal(|ui| {
            let show = f.show_secret;
            widgets::text_field(
                ui,
                "cloud-secret",
                &mut f.secret,
                "秘密存取金鑰",
                !show,
                w - 44.0,
            );
            let icon = if show { Icon::EyeOff } else { Icon::Eye };
            if widgets::icon_button(ui, icon, if show { "遮起來" } else { "顯示" }, false).clicked()
            {
                f.show_secret = !show;
            }
        });
        widgets::check(
            ui,
            &mut f.virtual_host,
            "網址用 bucket.主機名稱 的寫法（AWS S3 才需要）",
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            save = widgets::button(ui, widgets::Kind::Tonal, None, "儲存", true).clicked();
            test = widgets::button(
                ui,
                widgets::Kind::Tonal,
                Some(Icon::Cloud),
                if busy_test {
                    "測試中…"
                } else {
                    "測試連線"
                },
                !busy_test,
            )
            .clicked();
            push = widgets::button(
                ui,
                widgets::Kind::Tonal,
                Some(Icon::Upload),
                if busy_sync {
                    "推送中…"
                } else {
                    "立即推送"
                },
                configured && !busy_sync,
            )
            .clicked();
            if configured {
                clear = widgets::button(ui, widgets::Kind::DangerText, None, "關掉雲端", true)
                    .clicked();
            }
        });
        match &app.cloud.status {
            Some(Ok(m)) => status_line(ui, true, m),
            Some(Err(e)) => widgets::banner(ui, widgets::Tone::Error, e),
            None if configured => status_line(ui, true, "已設定；每 10 分鐘自動推送一次"),
            None => {}
        }
    });
    if save {
        app.save_cloud();
    }
    if test {
        app.test_cloud();
    }
    if push {
        app.sync_cloud_now();
    }
    if clear {
        app.clear_cloud();
    }
}

fn library(app: &mut App, ui: &mut Ui) {
    let mut change = false;
    let mut open = false;
    let mut import = false;
    let mut rebuild = false;
    let mut keep = None;
    widgets::card(ui, "梗圖庫", |ui| {
        let dir = if app.demo {
            r"C:\Users\使用者\Documents\梗圖庫".to_string()
        } else {
            app.dir.display().to_string()
        };
        widgets::setting_row(ui, "位置", Some(&dir), |ui| {
            change = widgets::button(ui, widgets::Kind::Tonal, None, "變更", true).clicked();
        });
        widgets::divider(ui);
        let u = app.usage;
        let line = format!(
            "{} 張 · {} · 回收區 {} 張",
            u.count,
            human_bytes(u.bytes),
            u.trash
        );
        widgets::setting_row(ui, "用量", Some(&line), |_| {});
        widgets::divider(ui);
        widgets::setting_row(
            ui,
            "回收區保留",
            Some("放滿就清掉原圖；圖的紀錄留著，同步才知道它被刪過"),
            |ui| {
                let items: Vec<(Option<Icon>, &str)> =
                    TrashDays::ALL.iter().map(|t| (None, t.label())).collect();
                let sel = TrashDays::ALL
                    .iter()
                    .position(|t| *t == app.config.trash_days)
                    .unwrap_or(1);
                if let Some(i) = widgets::segmented(ui, "trash-days", &items, sel) {
                    keep = Some(TrashDays::ALL[i]);
                }
            },
        );
        widgets::divider(ui);
        ui.horizontal_wrapped(|ui| {
            open = widgets::button(
                ui,
                widgets::Kind::Tonal,
                Some(Icon::Folder),
                "開啟資料夾",
                true,
            )
            .clicked();
            import = widgets::button(
                ui,
                widgets::Kind::Tonal,
                Some(Icon::Import),
                "匯入資料夾…",
                true,
            )
            .clicked();
            let busy = app.rebuild.is_some();
            rebuild = widgets::button(
                ui,
                widgets::Kind::Tonal,
                Some(Icon::Refresh),
                if busy { "重建中…" } else { "重建縮圖" },
                !busy,
            )
            .on_hover_text("縮圖看起來不對、或手動刪過縮圖資料夾時用")
            .clicked();
        });
    });
    if let Some(k) = keep {
        app.config.trash_days = k;
        app.save_config();
        app.purge_expired_trash();
    }
    if rebuild {
        app.rebuild_thumbs();
    }
    if change {
        app.change_library();
    }
    if open {
        app.open_library_folder();
    }
    if import {
        app.import_folder();
    }
}

fn ocr(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let mut rerun = false;
    let mut open_lang = false;
    widgets::card(ui, "文字辨識（OCR）", |ui| {
        match &app.ocr_lang {
            Ok(lang) if lang.is_chinese() => {
                let name = lang.using.clone().unwrap_or_default();
                let shown = if name.contains("Hant") || name.ends_with("TW") || name.ends_with("HK")
                {
                    "繁體中文".to_string()
                } else {
                    format!("中文（{name}）")
                };
                widgets::setting_row(
                    ui,
                    "辨識語言",
                    Some("Windows 內建\n離線、免費"),
                    |ui| {
                        chip_ok(ui, &shown);
                    },
                );
            }
            Ok(lang) => {
                widgets::banner(
                    ui,
                    widgets::Tone::Note,
                    &format!(
                        "圖裡的字還不能搜：{}",
                        lang.chinese_hint().unwrap_or("沒有中文辨識")
                    ),
                );
                ui.add_space(4.0);
                open_lang = widgets::button(
                    ui,
                    widgets::Kind::Tonal,
                    None,
                    "開啟 Windows 語言設定",
                    true,
                )
                .clicked();
            }
            Err(e) => widgets::banner(
                ui,
                widgets::Tone::Error,
                &format!("這台沒有可用的文字辨識：{e}"),
            ),
        }
        widgets::divider(ui);
        let pending = app.ocr_counts.not_run;
        widgets::setting_row(
            ui,
            "待辨識",
            Some("新加入的圖會在背景辨識"),
            |ui| {
                ui.label(
                    RichText::new(format!("{pending} 張"))
                        .size(theme::BODY)
                        .color(p.on_surface),
                );
            },
        );
        widgets::divider(ui);
        widgets::setting_row(
            ui,
            "全部重新辨識",
            Some("換了語言包之後用"),
            |ui| {
                rerun = widgets::button(ui, widgets::Kind::Tonal, Some(Icon::Scan), "開始", true)
                    .clicked();
            },
        );
    });
    if rerun {
        app.rerun_ocr();
    }
    if open_lang {
        app.open_language_settings();
    }
}

fn chip_ok(ui: &mut Ui, text: &str) {
    let p = theme::palette(ui.ctx());
    let font = FontId::proportional(theme::LABEL);
    let w = 10.0 + 16.0 + 6.0 + widgets::text_width(ui, text, font.clone()) + 12.0;
    let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
    ui.painter()
        .rect_filled(r, CornerRadius::same(15), p.success.gamma_multiply(0.14));
    icons::paint(
        ui.painter(),
        icons::square(pos2(r.left() + 18.0, r.center().y), 16.0),
        Icon::Check,
        p.success,
    );
    ui.painter().text(
        pos2(r.left() + 32.0, r.center().y),
        Align2::LEFT_CENTER,
        text,
        font,
        p.success,
    );
}

fn about(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let mut act = None;
    widgets::card(ui, "關於", |ui| {
        ui.label(
            RichText::new(format!("梗圖庫 {}", app.updater.current))
                .size(theme::BODY)
                .color(p.on_surface),
        );
        let menu = if crate::toast::context_menu_installed() {
            "檔案總管右鍵「加入梗圖庫」已啟用"
        } else {
            "檔案總管右鍵「加入梗圖庫」沒有裝；重新執行安裝程式並勾選就有"
        };
        ui.label(
            RichText::new(menu)
                .size(theme::CAPTION)
                .color(p.on_surface_variant),
        );
        if let Some(w) = &app.config_warning {
            ui.label(RichText::new(w).size(theme::CAPTION).color(p.error));
        }
        widgets::divider(ui);
        act = update_section(app, ui);
    });
    match act {
        Some(UpdateAct::Check) => app.check_update_now(),
        Some(UpdateAct::Download) => app.download_update(),
        Some(UpdateAct::Install) => app.install_update(),
        None => {}
    }
}

enum UpdateAct {
    Check,
    Download,
    Install,
}

fn check_button(ui: &mut Ui, busy: bool) -> bool {
    let label = if busy { "檢查中…" } else { "檢查更新" };
    widgets::button(ui, widgets::Kind::Tonal, Some(Icon::Refresh), label, !busy).clicked()
}

/// 「關於」裡的更新：目前狀態一行、需要時的說明，與當下唯一該按的那顆鈕。
fn update_section(app: &App, ui: &mut Ui) -> Option<UpdateAct> {
    use crate::updater::Phase;
    let p = theme::palette(ui.ctx());
    let last = app
        .config
        .last_update_check
        .map(|t| format!("上次自動檢查：{}", crate::ui::detail::when(t)))
        .unwrap_or_else(|| "每天自動檢查一次，有新版會通知你；要不要裝由你決定".into());
    let mut act = None;
    let check = |ui: &mut Ui, act: &mut Option<UpdateAct>, busy: bool| {
        if check_button(ui, busy) {
            *act = Some(UpdateAct::Check);
        }
    };
    match &app.updater.phase {
        Phase::Idle => {
            widgets::setting_row(ui, "更新", Some(&last), |ui| check(ui, &mut act, false));
        }
        Phase::Checking { .. } => {
            widgets::setting_row(
                ui,
                "更新",
                Some("正在向 GitHub 查最新版…"),
                |ui| check(ui, &mut act, true),
            );
        }
        Phase::Latest => {
            widgets::setting_row(ui, "已是最新版", Some(&last), |ui| {
                check(ui, &mut act, false)
            });
        }
        Phase::Available(o) => {
            let title = format!("有新版 {}", o.version);
            let sub = format!("{} 發佈 · {}", o.published, human_bytes(o.asset.size));
            widgets::setting_row(ui, &title, Some(&sub), |ui| {
                let clicked = widgets::button(
                    ui,
                    widgets::Kind::Filled,
                    Some(Icon::Import),
                    "下載並安裝",
                    true,
                )
                .clicked();
                if clicked {
                    act = Some(UpdateAct::Download);
                }
            });
            ui.label(
                RichText::new(&o.notes)
                    .size(theme::CAPTION)
                    .color(p.on_surface_variant),
            );
        }
        Phase::ManualOnly(v) => {
            widgets::banner(
                ui,
                widgets::Tone::Note,
                &format!(
                    "有新版 {v}，但這一版太舊，不能直接更新；請到 github.com/win81134679-dot/meme-library/releases 下載安裝檔重新安裝（梗圖與設定都會留著）"
                ),
            );
            check(ui, &mut act, false);
        }
        Phase::Downloading { offer, received } => {
            let got = received.load(std::sync::atomic::Ordering::Relaxed);
            let sub = format!(
                "下載中… {} / {}",
                human_bytes(got),
                human_bytes(offer.asset.size)
            );
            widgets::setting_row(ui, &format!("新版 {}", offer.version), Some(&sub), |_| {});
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
            widgets::progress(
                ui.painter(),
                p,
                rect,
                got as f32 / offer.asset.size.max(1) as f32,
            );
        }
        Phase::Ready { offer, path } => {
            let title = format!("新版 {} 已下載並核對過", offer.version);
            let shown = if app.demo {
                format!(
                    r"C:\Users\使用者\Downloads\梗圖庫更新\{}",
                    offer.asset.name.as_str()
                )
            } else {
                path.display().to_string()
            };
            widgets::setting_row(ui, &title, Some(&shown), |ui| {
                let clicked =
                    widgets::button(ui, widgets::Kind::Filled, Some(Icon::Check), "安裝", true)
                        .clicked();
                if clicked {
                    act = Some(UpdateAct::Install);
                }
            });
            ui.label(
                RichText::new("按「安裝」會關掉梗圖庫並打開安裝程式；梗圖、標籤與設定都會留著")
                    .size(theme::CAPTION)
                    .color(p.on_surface_variant),
            );
        }
        Phase::Failed { message, offer } => {
            widgets::banner(ui, widgets::Tone::Error, message);
            if offer.is_some() {
                let clicked = widgets::button(
                    ui,
                    widgets::Kind::Tonal,
                    Some(Icon::Refresh),
                    "重新下載",
                    true,
                )
                .clicked();
                if clicked {
                    act = Some(UpdateAct::Download);
                }
            } else {
                check(ui, &mut act, false);
            }
        }
    }
    act
}
