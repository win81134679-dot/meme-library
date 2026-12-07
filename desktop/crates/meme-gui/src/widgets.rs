//! Material 3 風格的元件：三段導覽、搜尋框、按鈕、chip、卡片、提醒帶、snackbar、App 標誌。
//! 從 淨機Sweep 的 widgets.rs 複製後改；egui 內建元件的外觀改不到這個程度，所以自己畫，行為仍走 egui 的 Response。
//! 尺寸與圓角照 `DESIGN.md` 的 components。

use std::f32::consts::{FRAC_PI_2, PI};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Mesh, Painter, Pos2, Rect, Response, RichText,
    Sense, Shape, Stroke, StrokeKind, Ui, pos2, text::LayoutJob, vec2,
};

use crate::icons::{self, Icon};
use crate::theme::{self, Palette};

pub fn blend(base: Color32, over: Color32, a: f32) -> Color32 {
    let mix = |b: u8, o: u8| (b as f32 + (o as f32 - b as f32) * a).round() as u8;
    Color32::from_rgb(
        mix(base.r(), over.r()),
        mix(base.g(), over.g()),
        mix(base.b(), over.b()),
    )
}

fn hover_tint(p: &Palette, bg: Color32, resp: &Response) -> Color32 {
    if resp.is_pointer_button_down_on() {
        blend(bg, p.on_surface, 0.12)
    } else if resp.hovered() {
        blend(bg, p.on_surface, 0.08)
    } else {
        bg
    }
}

fn focus_ring(ui: &Ui, rect: Rect, radius: u8, resp: &Response) {
    if resp.has_focus() {
        let p = theme::palette(ui.ctx());
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(radius),
            Stroke::new(2.0, p.primary),
            StrokeKind::Outside,
        );
    }
}

pub fn text_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_string(), font, Color32::WHITE)
        .size()
        .x
}

/// 三段導覽（也用在「最近」頁的分頁與設定頁的主題選擇）：`surface_container` 40px 軌道、4px 內距，
/// 選中段 `secondary_container` 32px、粗體。回傳被點的那一段。
pub fn segmented(
    ui: &mut Ui,
    id: &str,
    items: &[(Option<Icon>, &str)],
    selected: usize,
) -> Option<usize> {
    let p = theme::palette(ui.ctx());
    let font = |sel: bool| {
        if sel {
            FontId::new(theme::LABEL_LARGE, theme::bold())
        } else {
            FontId::proportional(theme::LABEL_LARGE)
        }
    };
    let widths: Vec<f32> = items
        .iter()
        .enumerate()
        .map(|(i, (icon, l))| {
            let icon_w = if icon.is_some() { 18.0 + 6.0 } else { 0.0 };
            14.0 + icon_w + text_width(ui, l, font(i == selected)) + 14.0
        })
        .collect();
    let (rect, _) =
        ui.allocate_exact_size(vec2(widths.iter().sum::<f32>() + 8.0, 40.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(20), p.surface_container);
    let mut x = rect.left() + 4.0;
    let mut clicked = None;
    for (i, ((icon, label), w)) in items.iter().zip(widths).enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.top() + 4.0), vec2(w, 32.0));
        let resp = ui
            .interact(r, ui.make_persistent_id((id, i)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let sel = i == selected;
        let bg = if sel {
            p.secondary_container
        } else {
            hover_tint(p, p.surface_container, &resp)
        };
        ui.painter().rect_filled(r, CornerRadius::same(16), bg);
        let fg = if sel {
            p.on_secondary_container
        } else {
            p.on_surface_variant
        };
        let mut tx = r.left() + 14.0;
        if let Some(icon) = icon {
            icons::paint(
                ui.painter(),
                icons::square(pos2(tx + 9.0, r.center().y), 18.0),
                *icon,
                fg,
            );
            tx += 24.0;
        }
        ui.painter().text(
            pos2(tx, r.center().y),
            Align2::LEFT_CENTER,
            *label,
            font(sel),
            if sel {
                p.on_secondary_container
            } else {
                p.on_surface
            },
        );
        focus_ring(ui, r, 16, &resp);
        if resp.clicked() {
            clicked = Some(i);
        }
        x += w;
    }
    clicked
}

/// 主視窗的搜尋框：44px 膠囊、`surface_high` 底、左邊搜尋圖示、右端快捷鍵框。
pub fn search_field(
    ui: &mut Ui,
    text: &mut String,
    hint: &str,
    shortcut: &str,
    width: f32,
) -> Response {
    let p = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(width, 44.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(22), p.surface_high);
    icons::paint(
        ui.painter(),
        icons::square(pos2(rect.left() + 16.0 + 10.0, rect.center().y), 20.0),
        Icon::Search,
        p.on_surface_variant,
    );
    let kbd_w = text_width(ui, shortcut, FontId::proportional(theme::CAPTION)) + 12.0;
    let show_kbd = width > 260.0;
    let kbd_rect = Rect::from_min_size(
        pos2(rect.right() - 12.0 - kbd_w, rect.center().y - 11.0),
        vec2(kbd_w, 22.0),
    );
    if show_kbd {
        kbd(ui.painter(), p, kbd_rect, shortcut);
    }
    let right = if show_kbd {
        kbd_rect.left() - 8.0
    } else {
        rect.right() - 16.0
    };
    let field = Rect::from_min_max(
        pos2(rect.left() + 16.0 + 20.0 + 10.0, rect.top()),
        pos2(right, rect.bottom()),
    );
    ui.put(
        field,
        egui::TextEdit::singleline(text)
            .id_salt("search")
            .frame(egui::Frame::NONE)
            .font(FontId::proportional(theme::BODY))
            .text_color(p.on_surface)
            .hint_text(RichText::new(hint).color(p.on_surface_variant))
            .align(Align2::LEFT_CENTER)
            .desired_width(field.width()),
    )
}

/// 快捷鍵框：`surface` 底、1px `outline_variant`、6px 圓角、12px 字。
pub fn kbd(painter: &Painter, p: &Palette, rect: Rect, text: &str) {
    painter.rect_filled(rect, CornerRadius::same(6), p.surface);
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, p.outline_variant),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(theme::CAPTION),
        p.on_surface_variant,
    );
}

/// 排一個快捷鍵框在目前位置，回傳它佔的大小。
pub fn kbd_inline(ui: &mut Ui, text: &str) {
    let p = theme::palette(ui.ctx());
    let w = text_width(ui, text, FontId::proportional(theme::CAPTION)) + 14.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
    kbd(ui.painter(), p, rect, text);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 一個畫面只有一顆。
    Filled,
    Tonal,
    Text,
    /// 永久刪除這種找不回來的動作。
    Danger,
    DangerText,
}

/// 40px 膠囊按鈕。`enabled` 為 false 時灰掉、按不下去。
pub fn button(ui: &mut Ui, kind: Kind, icon: Option<Icon>, label: &str, enabled: bool) -> Response {
    let p = theme::palette(ui.ctx());
    let font = FontId::proportional(theme::BODY);
    let icon_w = if icon.is_some() { 20.0 + 8.0 } else { 0.0 };
    let pad = match kind {
        Kind::Text | Kind::DangerText => 12.0,
        _ => 18.0,
    };
    let w = pad
        + icon_w
        + text_width(ui, label, font.clone())
        + pad
        + if kind == Kind::Filled { 4.0 } else { 0.0 };
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 40.0), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    let (bg, fg) = if !enabled {
        (
            Color32::from_rgba_unmultiplied(127, 127, 127, 36),
            Color32::from_rgba_unmultiplied(127, 127, 127, 178),
        )
    } else {
        match kind {
            Kind::Filled => (p.primary, p.on_primary),
            Kind::Tonal => (p.secondary_container, p.on_secondary_container),
            Kind::Text => (Color32::TRANSPARENT, p.primary_text),
            Kind::Danger => (
                p.error,
                if ui.ctx().theme() == egui::Theme::Dark {
                    Color32::from_rgb(0x69, 0x00, 0x05)
                } else {
                    p.on_primary
                },
            ),
            Kind::DangerText => (Color32::TRANSPARENT, p.error),
        }
    };
    let bg = if enabled && bg != Color32::TRANSPARENT {
        hover_tint(p, bg, &resp)
    } else if enabled && resp.hovered() {
        fg.gamma_multiply(0.10)
    } else {
        bg
    };
    ui.painter().rect_filled(rect, CornerRadius::same(20), bg);
    let mut x = rect.left() + pad;
    if let Some(icon) = icon {
        icons::paint(
            ui.painter(),
            icons::square(pos2(x + 10.0, rect.center().y), 20.0),
            icon,
            fg,
        );
        x += icon_w;
    }
    ui.painter().text(
        pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );
    focus_ring(ui, rect, 20, &resp);
    resp
}

/// 36px 圓形圖示按鈕。`selected` 時 `secondary_container` 底。
pub fn icon_button(ui: &mut Ui, icon: Icon, tooltip: &str, selected: bool) -> Response {
    let p = theme::palette(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip);
    let bg = if selected {
        p.secondary_container
    } else {
        Color32::TRANSPARENT
    };
    let bg = if resp.hovered() {
        blend(if selected { bg } else { p.surface }, p.on_surface, 0.08)
    } else {
        bg
    };
    ui.painter().circle_filled(rect.center(), 18.0, bg);
    let fg = if selected {
        p.on_secondary_container
    } else {
        p.on_surface_variant
    };
    icons::paint(ui.painter(), icons::square(rect.center(), 20.0), icon, fg);
    focus_ring(ui, rect, 18, &resp);
    resp
}

/// 篩選 chip：32px、10px 圓角、1px `outline_variant` 框，選中時 `secondary_container` 底、粗體。
pub fn filter_chip(ui: &mut Ui, icon: Option<Icon>, label: &str, selected: bool) -> Response {
    let p = theme::palette(ui.ctx());
    let font = if selected {
        FontId::new(theme::LABEL, theme::bold())
    } else {
        FontId::proportional(theme::LABEL)
    };
    let icon_w = if icon.is_some() { 18.0 + 6.0 } else { 0.0 };
    let w = 12.0 + icon_w + text_width(ui, label, font.clone()) + 12.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let bg = if selected {
        p.secondary_container
    } else {
        p.surface
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(10), hover_tint(p, bg, &resp));
    if !selected {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(1.0, p.outline_variant),
            StrokeKind::Inside,
        );
    }
    let fg = if selected {
        p.on_secondary_container
    } else {
        p.on_surface_variant
    };
    let mut x = rect.left() + 12.0;
    if let Some(icon) = icon {
        icons::paint(
            ui.painter(),
            icons::square(pos2(x + 9.0, rect.center().y), 18.0),
            icon,
            fg,
        );
        x += icon_w;
    }
    ui.painter().text(
        pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );
    focus_ring(ui, rect, 10, &resp);
    resp
}

/// 篩選 chip 的寬度（排版時先量，放不下的不畫）。
pub fn filter_chip_width(ui: &Ui, icon: bool, label: &str, selected: bool) -> f32 {
    let font = if selected {
        FontId::new(theme::LABEL, theme::bold())
    } else {
        FontId::proportional(theme::LABEL)
    };
    12.0 + if icon { 24.0 } else { 0.0 } + text_width(ui, label, font) + 12.0
}

/// 詳細面板的標籤 chip：30px、`surface` 底、1px 框；命中搜尋時 `secondary_container` 底。
/// 滑過時右端出現 ×，回傳（chip 的 Response, 按了 ×）。
pub fn tag_chip(ui: &mut Ui, label: &str, hit: bool) -> (Response, bool) {
    let p = theme::palette(ui.ctx());
    let font = FontId::proportional(theme::LABEL);
    let w = 12.0 + text_width(ui, label, font.clone()) + 6.0 + 16.0 + 6.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
    let bg = if hit {
        p.secondary_container
    } else {
        p.surface
    };
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    if !hit {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(1.0, p.outline_variant),
            StrokeKind::Inside,
        );
    }
    let fg = if hit {
        p.on_secondary_container
    } else {
        p.on_surface
    };
    ui.painter().text(
        pos2(rect.left() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );
    let x_rect = icons::square(pos2(rect.right() - 6.0 - 8.0, rect.center().y), 16.0);
    let x_resp = ui
        .interact(x_rect.expand(3.0), resp.id.with("remove"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("拿掉「{label}」"));
    let show_x = resp.hovered() || x_resp.hovered() || resp.has_focus();
    let x_color = if x_resp.hovered() {
        p.error
    } else {
        p.on_surface_variant
    };
    if show_x {
        icons::paint(ui.painter(), x_rect, Icon::Close, x_color);
    } else {
        icons::paint(
            ui.painter(),
            x_rect,
            Icon::Close,
            x_color.gamma_multiply(0.35),
        );
    }
    (resp, x_resp.clicked())
}

/// 「＋ 加標籤」：虛線框的 chip。
pub fn add_chip(ui: &mut Ui, label: &str) -> Response {
    let p = theme::palette(ui.ctx());
    let font = FontId::proportional(theme::LABEL);
    let w = 10.0 + 16.0 + 6.0 + text_width(ui, label, font.clone()) + 12.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(10),
            p.primary_text.gamma_multiply(0.08),
        );
    }
    dashed_rect(ui.painter(), rect, 10.0, Stroke::new(1.0, p.outline));
    icons::paint(
        ui.painter(),
        icons::square(pos2(rect.left() + 10.0 + 8.0, rect.center().y), 16.0),
        Icon::Plus,
        p.primary_text,
    );
    ui.painter().text(
        pos2(rect.left() + 32.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        p.primary_text,
    );
    focus_ring(ui, rect, 10, &resp);
    resp
}

/// 圓角矩形的虛線框。
pub fn dashed_rect(painter: &Painter, rect: Rect, radius: f32, stroke: Stroke) {
    let mut pts = rounded_rect_points(rect, radius, 8);
    pts.push(pts[0]);
    painter.extend(Shape::dashed_line(&pts, stroke, 6.0, 4.0));
}

/// 設定群組卡：`surface_low`、24px 圓角、標題 `primary_text` 粗體。
pub fn card<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = theme::palette(ui.ctx());
    egui::Frame::new()
        .fill(p.surface_low)
        .corner_radius(CornerRadius::same(24))
        .inner_margin(egui::Margin {
            left: 20,
            right: 20,
            top: 16,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(title)
                    .family(theme::bold())
                    .size(theme::TITLE)
                    .color(p.primary_text),
            );
            ui.add_space(6.0);
            add(ui)
        })
        .inner
}

/// 設定列的分隔線。
pub fn divider(ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, p.outline_variant),
    );
}

/// 設定列左邊的標題＋說明，右邊放 `right` 的內容。
pub fn setting_row(ui: &mut Ui, title: &str, caption: Option<&str>, right: impl FnOnce(&mut Ui)) {
    let p = theme::palette(ui.ctx());
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        vec2(width, 44.0),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.set_min_height(44.0);
            right(ui);
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(
                    egui::Label::new(RichText::new(title).size(theme::BODY).color(p.on_surface))
                        .wrap(),
                );
                if let Some(c) = caption {
                    ui.add(
                        egui::Label::new(
                            RichText::new(c)
                                .size(theme::CAPTION)
                                .color(p.on_surface_variant),
                        )
                        .wrap(),
                    );
                }
            });
        },
    );
}

/// 開關（52×32，開著 `primary` 軌道＋白色圓點）。回傳的回應 `changed()` 表示這一格被切換了。
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let p = theme::palette(ui.ctx());
    let (rect, mut resp) = ui.allocate_exact_size(vec2(52.0, 32.0), Sense::click());
    resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let (track, knob, x, r) = if *on {
        (p.primary, p.on_primary, rect.right() - 16.0, 12.0)
    } else {
        (p.surface_container, p.outline, rect.left() + 16.0, 8.0)
    };
    let track = if resp.hovered() {
        blend(track, p.on_surface, 0.08)
    } else {
        track
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(16), track);
    if !*on {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(16),
            Stroke::new(2.0, p.outline),
            StrokeKind::Inside,
        );
    }
    ui.painter()
        .circle_filled(pos2(x, rect.center().y), r, knob);
    focus_ring(ui, rect, 16, &resp);
    resp
}

/// 單選列：左邊 20px 圓圈（選到是 `primary` 外圈＋實心點），右邊標題與可有可無的一行說明，整列都可以點。
/// egui 內建的 radio 在這套主題下畫不出圓圈（未選的外框是透明的），對話框裡的選項一律用這個。
pub fn radio(ui: &mut Ui, on: bool, label: &str, caption: Option<&str>) -> Response {
    let p = theme::palette(ui.ctx());
    let h = if caption.is_some() { 48.0 } else { 30.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let c = pos2(rect.left() + 11.0, rect.top() + 15.0);
    if resp.hovered() {
        ui.painter()
            .circle_filled(c, 18.0, p.on_surface.gamma_multiply(0.08));
    }
    let ring = if on { p.primary } else { p.on_surface_variant };
    ui.painter().circle_stroke(c, 9.0, Stroke::new(2.0, ring));
    if on {
        ui.painter().circle_filled(c, 5.0, p.primary);
    }
    ui.painter().text(
        pos2(rect.left() + 36.0, c.y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(theme::BODY),
        p.on_surface,
    );
    if let Some(cap) = caption {
        ui.painter().text(
            pos2(rect.left() + 36.0, c.y + 24.0),
            Align2::LEFT_CENTER,
            cap,
            FontId::proportional(theme::CAPTION),
            p.on_surface_variant,
        );
    }
    focus_ring(ui, Rect::from_center_size(c, vec2(26.0, 26.0)), 13, &resp);
    resp
}

/// 勾選列：20px 方框（勾著是 `primary` 底＋白勾）＋標題，整列可點；回應 `changed()` 表示這一格被切換了。
pub fn check(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let p = theme::palette(ui.ctx());
    let font = FontId::proportional(theme::LABEL_LARGE);
    let w = 30.0 + text_width(ui, label, font.clone());
    let (rect, mut resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
    resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let b = Rect::from_center_size(pos2(rect.left() + 10.0, rect.center().y), vec2(20.0, 20.0));
    if *on {
        ui.painter()
            .rect_filled(b, CornerRadius::same(4), p.primary);
        icons::paint(ui.painter(), b.shrink(1.0), Icon::Check, p.on_primary);
    } else {
        ui.painter().rect_stroke(
            b,
            CornerRadius::same(4),
            Stroke::new(2.0, p.on_surface_variant),
            StrokeKind::Inside,
        );
    }
    ui.painter().text(
        pos2(rect.left() + 30.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        p.on_surface,
    );
    focus_ring(ui, b.expand(3.0), 6, &resp);
    resp
}

/// 區塊標題：14px 粗體 `primary_text`（詳細面板的「標籤」「備註」）。
pub fn section_label(ui: &mut Ui, text: &str) {
    let p = theme::palette(ui.ctx());
    ui.label(
        RichText::new(text)
            .family(theme::bold())
            .size(theme::LABEL_LARGE)
            .color(p.primary_text),
    );
}

/// 單行文字框：44px、`surface` 底、1px `outline_variant` 框（聚焦時 2px primary）、16px 圓角。
pub fn text_field(
    ui: &mut Ui,
    id: &str,
    text: &mut String,
    hint: &str,
    password: bool,
    width: f32,
) -> Response {
    let p = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(width, 44.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(16), p.surface);
    let inner = rect.shrink2(vec2(14.0, 0.0));
    let resp = ui.put(
        inner,
        egui::TextEdit::singleline(text)
            .id_salt(id)
            .frame(egui::Frame::NONE)
            .password(password)
            .font(FontId::proportional(theme::LABEL_LARGE))
            .text_color(p.on_surface)
            .hint_text(RichText::new(hint).color(p.on_surface_variant))
            .align(Align2::LEFT_CENTER)
            .desired_width(inner.width()),
    );
    let stroke = if resp.has_focus() {
        Stroke::new(2.0, p.primary)
    } else {
        Stroke::new(1.0, p.outline_variant)
    };
    ui.painter()
        .rect_stroke(rect, CornerRadius::same(16), stroke, StrokeKind::Inside);
    resp
}

/// 進度條：4px 高、膠囊；軌道 `secondary_container`。
pub fn progress(painter: &Painter, p: &Palette, rect: Rect, frac: f32) {
    painter.rect_filled(rect, CornerRadius::same(2), p.secondary_container);
    let w = rect.width() * frac.clamp(0.0, 1.0);
    if w > 0.5 {
        painter.rect_filled(
            Rect::from_min_size(rect.min, vec2(w, rect.height())),
            CornerRadius::same(2),
            p.primary,
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// 青：注意事項（沒裝中文 OCR）。
    Note,
    /// 紅：失敗。
    Error,
}

/// 提醒帶：16px 圓角，青或紅底，左邊圖示。
pub fn banner(ui: &mut Ui, tone: Tone, text: &str) {
    let p = theme::palette(ui.ctx());
    let dark = ui.ctx().theme() == egui::Theme::Dark;
    let (bg, fg, icon) = match tone {
        Tone::Note => (
            p.tertiary_container,
            if dark {
                p.on_surface
            } else {
                Color32::from_rgb(0x00, 0x1F, 0x26)
            },
            Icon::Warning,
        ),
        Tone::Error => (
            p.error_container,
            if dark {
                p.on_surface
            } else {
                Color32::from_rgb(0x41, 0x00, 0x02)
            },
            Icon::Error,
        ),
    };
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(16))
        .inner_margin(egui::Margin {
            left: 14,
            right: 16,
            top: 12,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                icons::paint(ui.painter(), r, icon, fg);
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(RichText::new(text).size(theme::LABEL_LARGE).color(fg)).wrap(),
                );
            });
        });
}

/// 底部 snackbar：`inverse_surface`、12px 圓角、帶陰影；回傳有沒有按動作字。
pub fn snackbar(ctx: &egui::Context, text: &str, action: Option<&str>) -> bool {
    let p = theme::palette(ctx);
    let mut clicked = false;
    egui::Area::new(egui::Id::unique("snackbar"))
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -28.0))
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(p.inverse_surface)
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin {
                    left: 18,
                    right: 10,
                    top: 6,
                    bottom: 6,
                })
                .shadow(egui::Shadow {
                    offset: [0, 3],
                    blur: 12,
                    spread: 0,
                    color: Color32::from_black_alpha(64),
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_min_height(36.0);
                        ui.label(
                            RichText::new(text)
                                .size(theme::LABEL_LARGE)
                                .color(p.inverse_on_surface),
                        );
                        if let Some(a) = action {
                            ui.add_space(8.0);
                            let r = ui.add(
                                egui::Button::new(
                                    RichText::new(a)
                                        .family(theme::bold())
                                        .size(theme::LABEL_LARGE)
                                        .color(p.inverse_primary),
                                )
                                .frame(false),
                            );
                            clicked = r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                        } else {
                            ui.add_space(8.0);
                        }
                    });
                });
        });
    clicked
}

/// 一段字，`ranges`（字元位置）用 `primary_container` 底標出來。
pub fn highlighted(
    text: &str,
    ranges: &[(usize, usize)],
    size: f32,
    fg: Color32,
    hit_bg: Color32,
    hit_fg: Color32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let chars: Vec<char> = text.chars().collect();
    let mut marks = vec![false; chars.len()];
    for &(s, e) in ranges {
        for m in marks.iter_mut().take(e.min(chars.len())).skip(s) {
            *m = true;
        }
    }
    let mut i = 0;
    while i < chars.len() {
        let hit = marks[i];
        let mut j = i;
        while j < chars.len() && marks[j] == hit {
            j += 1;
        }
        let piece: String = chars[i..j].iter().collect();
        let mut fmt =
            egui::TextFormat::simple(FontId::proportional(size), if hit { hit_fg } else { fg });
        if hit {
            fmt.background = hit_bg;
        }
        job.append(&piece, 0.0, fmt);
        i = j;
    }
    job
}

/// App 標誌：種子藍→青的斜向漸層圓角方塊，白色對話框裡一道笑臉弧線。跟 `tools\make_icon.py` 同一個幾何（24 格 × 4.5 = 108 格）。
pub fn logo(painter: &Painter, rect: Rect) {
    let top_left = Color32::from_rgb(0x3B, 0x6F, 0xD8);
    let bottom_right = Color32::from_rgb(0x14, 0xA3, 0xB8);
    let shape = rounded_rect_points(rect, rect.width() * 30.0 / 108.0, 6);
    let color_at = |pt: Pos2| {
        let t = ((pt.x - rect.left()) + (pt.y - rect.top())) / (rect.width() + rect.height());
        blend(top_left, bottom_right, t.clamp(0.0, 1.0))
    };
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.center(), color_at(rect.center()));
    for pt in &shape {
        mesh.colored_vertex(*pt, color_at(*pt));
    }
    let n = shape.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    painter.add(Shape::mesh(mesh));

    let s = rect.width() / 24.0;
    let p = |x: f32, y: f32| rect.min + vec2(x, y) * s;
    let st = Stroke::new(1.9 * s, Color32::WHITE);
    painter.rect_stroke(
        Rect::from_min_max(p(5.0, 5.5), p(19.0, 16.5)),
        CornerRadius::same((3.5 * s) as u8),
        st,
        StrokeKind::Middle,
    );
    painter.add(Shape::line(
        vec![p(8.5, 16.5), p(7.5, 19.8), p(12.0, 16.5)],
        st,
    ));
    let smile: Vec<Pos2> = (0..=20)
        .map(|i| 0.2 * PI + 0.6 * PI * i as f32 / 20.0)
        .map(|a| p(12.0 + 4.2 * a.cos(), 9.2 + 4.2 * a.sin()))
        .collect();
    painter.add(Shape::line(smile, st));
}

fn rounded_rect_points(rect: Rect, r: f32, steps: usize) -> Vec<Pos2> {
    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -FRAC_PI_2),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), FRAC_PI_2),
        (pos2(rect.left() + r, rect.top() + r), PI),
    ];
    let mut out = Vec::new();
    for (c, a0) in corners {
        for i in 0..=steps {
            let a = a0 + FRAC_PI_2 * i as f32 / steps as f32;
            out.push(c + vec2(a.cos(), a.sin()) * r);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlighted_marks_exactly_the_given_characters() {
        let job = highlighted(
            "距離下班還有",
            &[(2, 4)],
            13.0,
            Color32::BLACK,
            Color32::BLUE,
            Color32::WHITE,
        );
        let pieces: Vec<(&str, bool)> = job
            .sections
            .iter()
            .map(|s| {
                (
                    &job.text[s.byte_range.start.0..s.byte_range.end.0],
                    s.format.background == Color32::BLUE,
                )
            })
            .collect();
        assert_eq!(
            pieces,
            vec![("距離", false), ("下班", true), ("還有", false)]
        );
        let none = highlighted(
            "abc",
            &[],
            13.0,
            Color32::BLACK,
            Color32::BLUE,
            Color32::WHITE,
        );
        assert_eq!(none.sections.len(), 1);
    }
}
