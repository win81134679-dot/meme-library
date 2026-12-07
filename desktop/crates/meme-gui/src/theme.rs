//! 外觀：Material 3 tonal 配色（種子 #3B6FD8）、字型、egui 預設 Visuals 全部覆寫。
//! 從 淨機Sweep 的 theme.rs 複製後改（各自一份，不跨專案引用）。色值的正本是 `DESIGN.md` 的 front matter，
//! 測試會逐一比對；淺色與深色各一套，畫面程式用 `palette(ctx)` 取當下那套。

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow,
    Stroke, TextStyle, Theme, Visuals,
};

#[allow(dead_code, reason = "整套 token 先定好，M4、M9 的畫面才會全部用到")]
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub primary: Color32,
    /// 淺色模式的藍字；種子藍在淺底上只有 4.49:1。
    pub primary_text: Color32,
    pub on_primary: Color32,
    pub primary_container: Color32,
    pub on_primary_container: Color32,
    pub secondary_container: Color32,
    pub on_secondary_container: Color32,
    pub tertiary: Color32,
    pub tertiary_container: Color32,
    pub surface: Color32,
    pub surface_low: Color32,
    pub surface_container: Color32,
    pub surface_high: Color32,
    pub surface_highest: Color32,
    pub on_surface: Color32,
    pub on_surface_variant: Color32,
    pub outline: Color32,
    pub outline_variant: Color32,
    pub error: Color32,
    pub error_container: Color32,
    pub success: Color32,
    pub checker: Color32,
    /// snackbar 的底、字與動作字。
    pub inverse_surface: Color32,
    pub inverse_on_surface: Color32,
    pub inverse_primary: Color32,
    /// 點亮的收藏星號（只用在這裡）。
    pub favorite: Color32,
    pub scrim: Color32,
    pub shadow: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const LIGHT: Palette = Palette {
    primary: rgb(0x3B6FD8),
    primary_text: rgb(0x2F5FC9),
    on_primary: rgb(0xFFFFFF),
    primary_container: rgb(0xDAE2FF),
    on_primary_container: rgb(0x001946),
    secondary_container: rgb(0xDCE2F9),
    on_secondary_container: rgb(0x141B2C),
    tertiary: rgb(0x00849B),
    tertiary_container: rgb(0xA9EDFF),
    surface: rgb(0xF8F9FF),
    surface_low: rgb(0xF2F3FA),
    surface_container: rgb(0xECEEF4),
    surface_high: rgb(0xE6E8EF),
    surface_highest: rgb(0xE1E2E9),
    on_surface: rgb(0x191C20),
    on_surface_variant: rgb(0x44474F),
    outline: rgb(0x74777F),
    outline_variant: rgb(0xC4C6D0),
    error: rgb(0xBA1A1A),
    error_container: rgb(0xFFDAD6),
    success: rgb(0x1B7A43),
    checker: rgb(0xE9EBF1),
    inverse_surface: rgb(0x2E3036),
    inverse_on_surface: rgb(0xEFF0F7),
    inverse_primary: rgb(0xB1C5FF),
    favorite: rgb(0xE8B008),
    scrim: Color32::from_black_alpha(82),
    shadow: Color32::from_black_alpha(36),
};

/// 深色模式沒有專屬 token 的角色（`primary_text`、`on_*_container`）沿用 VPN快傳 的對應值；
/// snackbar 在深色模式是淺色條（`inverse_surface` = `on-surface-dark`），動作字用 `inverse-primary-dark`。
pub const DARK: Palette = Palette {
    primary: rgb(0xB1C5FF),
    primary_text: rgb(0xB1C5FF),
    on_primary: rgb(0x002C71),
    primary_container: rgb(0x1E4396),
    on_primary_container: rgb(0xDAE2FF),
    secondary_container: rgb(0x3F4759),
    on_secondary_container: rgb(0xDCE2F9),
    tertiary: rgb(0x5ED5F0),
    tertiary_container: rgb(0x004E5C),
    surface: rgb(0x111318),
    surface_low: rgb(0x191C20),
    surface_container: rgb(0x1D2024),
    surface_high: rgb(0x282A2F),
    surface_highest: rgb(0x33353A),
    on_surface: rgb(0xE2E2E9),
    on_surface_variant: rgb(0xC4C6D0),
    outline: rgb(0x8E9099),
    outline_variant: rgb(0x44474F),
    error: rgb(0xFFB4AB),
    error_container: rgb(0x93000A),
    success: rgb(0x7DDC9A),
    checker: rgb(0x24272C),
    inverse_surface: rgb(0xE2E2E9),
    inverse_on_surface: rgb(0x2E3036),
    inverse_primary: rgb(0x2F5FC9),
    favorite: rgb(0xE8B008),
    scrim: Color32::from_black_alpha(128),
    shadow: Color32::from_black_alpha(90),
};

pub fn palette_for(theme: Theme) -> &'static Palette {
    match theme {
        Theme::Light => &LIGHT,
        Theme::Dark => &DARK,
    }
}

pub fn palette(ctx: &egui::Context) -> &'static Palette {
    palette_for(ctx.theme())
}

/// 粗體字族：egui 沒有字重，粗體是另一個字型檔。
pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub const HEADLINE: f32 = 22.0;
pub const APP_NAME: f32 = 18.0;
pub const TITLE: f32 = 16.0;
pub const BODY: f32 = 15.0;
pub const LABEL_LARGE: f32 = 14.0;
pub const LABEL: f32 = 13.0;
pub const CAPTION: f32 = 12.0;
pub const BADGE: f32 = 11.0;

fn load_font(file: &str, index: u32) -> Option<FontData> {
    let dir = std::env::var_os("WINDIR")
        .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
        .join("Fonts");
    let mut data = FontData::from_owned(std::fs::read(dir.join(file)).ok()?);
    data.index = index;
    Some(data)
}

/// Microsoft JhengHei UI（`msjh.ttc` 的第 2 個字面）排第一，egui 內建字型當後備。
/// 回傳有沒有讀到；讀不到時中文會變方塊，程式照樣能用。
pub fn install_fonts(ctx: &egui::Context) -> bool {
    let mut fonts = FontDefinitions::default();
    let base: Vec<String> = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let regular = load_font("msjh.ttc", 1);
    let found = regular.is_some();
    let bold_data = load_font("msjhbd.ttc", 1);
    let mut regular_chain = Vec::new();
    let mut bold_chain = Vec::new();
    if let Some(d) = regular {
        fonts.font_data.insert("jhenghei".into(), Arc::new(d));
        regular_chain.push("jhenghei".to_string());
    }
    match bold_data {
        Some(d) => {
            fonts.font_data.insert("jhenghei-bold".into(), Arc::new(d));
            bold_chain.push("jhenghei-bold".to_string());
        }
        None => bold_chain.extend(regular_chain.iter().cloned()),
    }
    let with = |first: Vec<String>| {
        first
            .into_iter()
            .chain(base.iter().cloned())
            .collect::<Vec<_>>()
    };
    fonts
        .families
        .insert(FontFamily::Proportional, with(regular_chain.clone()));
    fonts
        .families
        .insert(FontFamily::Monospace, with(regular_chain));
    fonts.families.insert(bold(), with(bold_chain));
    ctx.set_fonts(fonts);
    found
}

/// 配色、字級、間距；字型另由 `install_fonts` 裝。
pub fn install(ctx: &egui::Context) {
    for theme in [Theme::Light, Theme::Dark] {
        ctx.set_visuals_of(theme, visuals(palette_for(theme), theme == Theme::Dark));
        ctx.style_mut_of(theme, |s| {
            s.text_styles = [
                (TextStyle::Heading, FontId::new(22.0, bold())),
                (TextStyle::Body, FontId::proportional(BODY)),
                (TextStyle::Button, FontId::proportional(BODY)),
                (TextStyle::Small, FontId::proportional(13.0)),
                (TextStyle::Monospace, FontId::monospace(14.0)),
            ]
            .into();
            let sp = &mut s.spacing;
            sp.item_spacing = egui::vec2(8.0, 8.0);
            sp.button_padding = egui::vec2(16.0, 8.0);
            sp.interact_size = egui::vec2(40.0, 36.0);
            sp.window_margin = Margin::same(24);
            sp.menu_margin = Margin::same(8);
            sp.scroll = egui::style::ScrollStyle::floating();
            sp.scroll.bar_width = 8.0;
            s.interaction.selectable_labels = false;
        });
    }
}

fn visuals(p: &Palette, dark: bool) -> Visuals {
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    let pill = CornerRadius::same(255);
    let widget = |bg: Color32, fg: Color32| egui::style::WidgetVisuals {
        bg_fill: bg,
        weak_bg_fill: bg,
        bg_stroke: Stroke::NONE,
        corner_radius: pill,
        fg_stroke: Stroke::new(1.5, fg),
        expansion: 0.0,
    };
    v.override_text_color = None;
    v.weak_text_color = Some(p.on_surface_variant);
    v.widgets.noninteractive = egui::style::WidgetVisuals {
        corner_radius: CornerRadius::same(24),
        bg_stroke: Stroke::new(1.0, p.outline_variant),
        ..widget(p.surface, p.on_surface)
    };
    v.widgets.inactive = widget(p.surface_high, p.on_surface);
    v.widgets.hovered = widget(p.surface_highest, p.on_surface);
    v.widgets.active = widget(p.secondary_container, p.on_secondary_container);
    v.widgets.open = widget(p.secondary_container, p.on_secondary_container);
    v.selection.bg_fill = p.primary.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.5, p.primary);
    v.hyperlink_color = p.primary_text;
    v.faint_bg_color = p.surface_low;
    v.extreme_bg_color = p.surface_highest;
    v.text_edit_bg_color = Some(p.surface_high);
    v.code_bg_color = p.surface_container;
    v.warn_fg_color = p.tertiary;
    v.error_fg_color = p.error;
    v.window_corner_radius = CornerRadius::same(28);
    v.window_shadow = Shadow {
        offset: [0, 8],
        blur: 28,
        spread: 0,
        color: p.shadow,
    };
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: p.shadow,
    };
    v.window_fill = p.surface_high;
    v.window_stroke = Stroke::NONE;
    v.menu_corner_radius = CornerRadius::same(16);
    v.panel_fill = p.surface;
    v.text_cursor.stroke = Stroke::new(2.0, p.primary);
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `DESIGN.md` front matter 的 `colors:` 區塊，只收 `#RRGGBB` 的。
    fn design_tokens() -> std::collections::BTreeMap<String, Color32> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../DESIGN.md");
        let text = std::fs::read_to_string(path).expect("讀得到 DESIGN.md");
        let colors = text.split("\ncolors:\n").nth(1).expect("有 colors 區塊");
        colors
            .lines()
            .take_while(|l| l.starts_with("  "))
            .filter_map(|l| {
                let (name, value) = l.trim().split_once(": ")?;
                let hex = value.trim_matches('"').strip_prefix('#')?;
                Some((name.to_string(), rgb(u32::from_str_radix(hex, 16).ok()?)))
            })
            .collect()
    }

    #[test]
    fn palettes_match_design_md() {
        let tokens = design_tokens();
        let checks: Vec<(&str, Color32)> = vec![
            ("primary", LIGHT.primary),
            ("primary-text", LIGHT.primary_text),
            ("on-primary", LIGHT.on_primary),
            ("primary-container", LIGHT.primary_container),
            ("on-primary-container", LIGHT.on_primary_container),
            ("secondary-container", LIGHT.secondary_container),
            ("on-secondary-container", LIGHT.on_secondary_container),
            ("tertiary", LIGHT.tertiary),
            ("tertiary-container", LIGHT.tertiary_container),
            ("surface", LIGHT.surface),
            ("surface-low", LIGHT.surface_low),
            ("surface-container", LIGHT.surface_container),
            ("surface-high", LIGHT.surface_high),
            ("surface-highest", LIGHT.surface_highest),
            ("on-surface", LIGHT.on_surface),
            ("on-surface-variant", LIGHT.on_surface_variant),
            ("outline", LIGHT.outline),
            ("outline-variant", LIGHT.outline_variant),
            ("error", LIGHT.error),
            ("error-container", LIGHT.error_container),
            ("success", LIGHT.success),
            ("checker", LIGHT.checker),
            ("inverse-surface", LIGHT.inverse_surface),
            ("inverse-on-surface", LIGHT.inverse_on_surface),
            ("inverse-primary", LIGHT.inverse_primary),
            ("favorite", LIGHT.favorite),
            ("inverse-primary-dark", DARK.inverse_primary),
            ("on-surface-dark", DARK.inverse_surface),
            ("primary-dark", DARK.primary),
            ("on-primary-dark", DARK.on_primary),
            ("primary-container-dark", DARK.primary_container),
            ("secondary-container-dark", DARK.secondary_container),
            ("tertiary-dark", DARK.tertiary),
            ("tertiary-container-dark", DARK.tertiary_container),
            ("surface-dark", DARK.surface),
            ("surface-low-dark", DARK.surface_low),
            ("surface-container-dark", DARK.surface_container),
            ("surface-high-dark", DARK.surface_high),
            ("surface-highest-dark", DARK.surface_highest),
            ("on-surface-dark", DARK.on_surface),
            ("on-surface-variant-dark", DARK.on_surface_variant),
            ("outline-dark", DARK.outline),
            ("outline-variant-dark", DARK.outline_variant),
            ("error-dark", DARK.error),
            ("error-container-dark", DARK.error_container),
            ("success-dark", DARK.success),
            ("checker-dark", DARK.checker),
        ];
        let wrong: Vec<String> = checks
            .iter()
            .filter(|(name, c)| tokens.get(*name) != Some(c))
            .map(|(name, c)| format!("{name}: theme.rs {c:?} / DESIGN.md {:?}", tokens.get(*name)))
            .collect();
        assert!(
            wrong.is_empty(),
            "theme.rs 跟 DESIGN.md 不一致：\n{}",
            wrong.join("\n")
        );
    }
}
