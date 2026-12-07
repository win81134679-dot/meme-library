//! 編輯器-05：拼圖。左上選版型、中間拼好的圖（點格子選它，選中的格子有小選單：換一張、調整位置、填滿格子／顯示整張、移除）、
//! 右邊加字／間距／底色、下面從梗圖庫挑圖。拼圖是底圖（`Base::Collage`），不是一筆操作，所以換版型、換格子不進復原。

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use meme_core::edit::{Base, Cell, Collage, Finite, Fit, Layout, Rgba};
use meme_core::model::MemeId;
use meme_core::search::{self, Query};

use super::chrome::{self, Glyph};
use super::logic::{TextDraft, View};
use super::{Editor, Outcome};
use crate::app::App;
use crate::icons::{self, Icon};
use crate::thumbs::Key;
use crate::{theme, widgets};

const GAPS: [u32; 4] = [0, 6, 12, 24];
const BACKGROUNDS: [Rgba; 4] = [
    Rgba::WHITE,
    Rgba::BLACK,
    Rgba([0x1E, 0x20, 0x26, 0xFF]),
    Rgba([0xFF, 0xD6, 0x0A, 0xFF]),
];

/// 版型的輸出尺寸：上下排的直式 4:5、左右排的橫式 5:4、其他正方形。
pub fn collage_size(layout: Layout) -> (u32, u32) {
    match layout {
        Layout::Stack2 | Layout::Stack3 => (1080, 1350),
        Layout::Side2 => (1350, 1080),
        Layout::Grid4 | Layout::BigLeft | Layout::BigTop => (1080, 1080),
    }
}

/// 換版型：圖照原本的順序放進新版型的格子，間距與底色不變。
/// 選了幾張就用哪個版型。
pub fn layout_for_count(n: usize) -> Layout {
    match n {
        0..=2 => Layout::Stack2,
        3 => Layout::Stack3,
        _ => Layout::Grid4,
    }
}

pub fn relayout(c: &Collage, layout: Layout) -> Collage {
    let filled: Vec<&Cell> = c.filled().collect();
    let memes: Vec<MemeId> = filled.iter().map(|cell| cell.meme).collect();
    let mut n = Collage::new(layout, &memes);
    (n.width, n.height) = collage_size(layout);
    n.gap = c.gap;
    n.bg = c.bg;
    for (new, old) in n.cells.iter_mut().flatten().zip(filled) {
        new.fit = old.fit;
    }
    n
}

/// 把一張圖放進拼圖：有選格子就放那格（換掉原本的），沒選就放第一個空格，都滿了就換掉最後一格。回傳放在第幾格。
pub fn place(c: &mut Collage, selected: Option<usize>, meme: MemeId) -> usize {
    let i = selected
        .filter(|i| *i < c.cells.len())
        .or_else(|| c.cells.iter().position(Option::is_none))
        .unwrap_or(c.cells.len() - 1);
    c.cells[i] = Some(Cell::new(meme));
    i
}

/// 格子選單的「填滿／完整」：換成另一種放法，位置與縮放回到預設（完整就是整張置中）。
pub fn toggled_fit(cell: &Cell) -> Cell {
    Cell {
        fit: match cell.fit {
            Fit::Contain => Fit::Cover,
            Fit::Cover => Fit::Contain,
        },
        ..Cell::new(cell.meme)
    }
}

/// 選單上那一列寫的是按下去會變成什麼。
fn fit_toggle(now: Fit) -> (Glyph, &'static str) {
    match now {
        Fit::Contain => (Glyph::Free, "填滿格子"),
        Fit::Cover => (Glyph::Base(Icon::Image), "顯示整張"),
    }
}

/// 拼圖的格子在畫布上的位置（比例座標）。
fn cell_fracs(c: &Collage) -> Vec<[f32; 4]> {
    let (w, h) = (c.width as f32, c.height as f32);
    meme_core::render::cell_rects(c)
        .into_iter()
        .map(|(x, y, cw, ch)| [x as f32 / w, y as f32 / h, cw as f32 / w, ch as f32 / h])
        .collect()
}

impl Editor {
    fn collage(&self) -> Option<Collage> {
        match self.session.base() {
            Base::Collage(c) => Some(c.clone()),
            Base::Single { .. } => None,
        }
    }

    /// 從單張圖進拼圖：這張放第一格，選第二格等著挑圖。
    pub(super) fn start_collage(&mut self, app: &mut App) {
        let first = self.session.base().primary();
        let mut c = Collage::new(Layout::Stack2, &[first]);
        (c.width, c.height) = collage_size(Layout::Stack2);
        self.selected = None;
        self.note = None;
        self.set_base(app, Base::Collage(c));
        self.cell = Some(1);
    }

    /// 圖牆多選的「拼成一張」：照選的順序放，2 張上下排、3 張上下 3 格、4 張以上 2×2（多的不放）。
    pub(super) fn collage_of(&mut self, app: &mut App, ids: &[MemeId]) {
        let layout = layout_for_count(ids.len());
        let mut c = Collage::new(layout, ids);
        (c.width, c.height) = collage_size(layout);
        self.selected = None;
        self.note = None;
        self.set_base(app, Base::Collage(c));
    }

    fn picker_ids(&mut self, app: &App) -> Vec<MemeId> {
        let q = self.picker_query.trim().to_string();
        if q.is_empty() {
            return app.all.iter().take(80).map(|it| it.id()).collect();
        }
        if let Some((key, ids)) = &self.picker_cache
            && *key == q
        {
            return ids.clone();
        }
        let ids: Vec<MemeId> = search::search(&app.store, &Query::parse(&q), 80)
            .map(|hits| hits.into_iter().map(|h| h.id).collect())
            .unwrap_or_default();
        self.picker_cache = Some((q, ids.clone()));
        ids
    }

    pub(super) fn collage_screen(&mut self, app: &mut App, ui: &mut Ui, full: Rect) -> Outcome {
        let ctx = ui.ctx().clone();
        let Some(c) = self.collage() else {
            return Outcome::Stay;
        };
        let band_top = full.bottom() - 176.0;
        let stage = Rect::from_min_max(
            full.min + vec2(220.0, 86.0),
            pos2(full.right() - 220.0, band_top - 18.0),
        );
        if self.gesture.is_none() && self.peek(ui, stage, full) {
            return Outcome::Stay;
        }
        let view = View::fit(stage, self.preview.size);
        let canvas = ui.interact(
            view.rect,
            egui::Id::unique("collage-canvas"),
            Sense::click_and_drag(),
        );
        let mut out = self.top_bar(app, ui, full);
        let cells = cell_fracs(&c);
        if let Some(p) = self.layer_interaction(app, ui, &view, &canvas, full) {
            let hit = cells.iter().position(|r| {
                p[0] >= r[0] && p[0] <= r[0] + r[2] && p[1] >= r[1] && p[1] <= r[1] + r[3]
            });
            if hit != self.cell {
                self.cell_adjust = false;
            }
            self.cell = hit;
        }
        self.adjust_cell(app, ui, &c, &cells, &view, &canvas);

        let painter = ui.painter().clone();
        self.paint_scene(&ctx, &painter, &view, 0, None);
        for (i, (cell, r)) in c.cells.iter().zip(&cells).enumerate() {
            let rect = view.rect_of(*r);
            if cell.is_none() {
                painter.rect_filled(
                    rect,
                    CornerRadius::same(6),
                    Color32::from_rgb(0xE9, 0xEB, 0xF1),
                );
                widgets::dashed_rect(
                    &painter,
                    rect.shrink(4.0),
                    6.0,
                    Stroke::new(2.0, Color32::from_rgb(0x9A, 0x9D, 0xA6)),
                );
                let center = rect.center() - vec2(0.0, 14.0);
                painter.circle_filled(center, 22.0, chrome::PRIMARY);
                icons::paint(
                    &painter,
                    icons::square(center, 22.0),
                    Icon::Plus,
                    Color32::WHITE,
                );
                painter.text(
                    center + vec2(0.0, 40.0),
                    Align2::CENTER_CENTER,
                    "從下面挑一張",
                    FontId::proportional(theme::LABEL_LARGE),
                    Color32::from_rgb(0x44, 0x47, 0x4F),
                );
            }
            if self.cell == Some(i) {
                painter.rect_stroke(
                    rect,
                    CornerRadius::same(6),
                    Stroke::new(3.0, chrome::PRIMARY),
                    StrokeKind::Outside,
                );
            }
        }
        self.layer_overlays(app, ui, &view, full);
        self.cell_menu(app, ui, &c, &cells, &view);
        self.layout_panel(app, ui, &c, full);
        self.collage_tools(app, ui, &c, full);
        self.picker(app, ui, &c, full, band_top);
        self.bottom_actions(app, ui, full);
        if let Some(o) = self.idle_keys(app, ui) {
            out = o;
        }
        out
    }

    /// 「調整位置」：在選中的格子裡拖動換露出的部分、滾輪縮放；放開（滾輪停一下）才重拼。
    fn adjust_cell(
        &mut self,
        app: &mut App,
        ui: &mut Ui,
        c: &Collage,
        cells: &[[f32; 4]],
        view: &View,
        canvas: &egui::Response,
    ) {
        let (Some(i), true) = (self.cell, self.cell_adjust) else {
            return;
        };
        let Some(Some(cell)) = c.cells.get(i).cloned() else {
            return;
        };
        let rect = view.rect_of(cells[i]);
        if ui
            .input(|inp| inp.pointer.hover_pos())
            .is_some_and(|p| rect.contains(p))
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
        }
        let img = app.item(cell.meme).map_or([1.0, 1.0], |it| {
            [it.facts.width.max(1) as f32, it.facts.height.max(1) as f32]
        });
        if canvas.drag_started()
            && self.gesture.is_none()
            && let Some(p) = chrome::press_origin(canvas)
            && rect.contains(p)
        {
            self.cell_drag = Some((cell.clone(), p));
        }
        if canvas.drag_stopped()
            && let Some((start, from)) = self.cell_drag.take()
            && let Some(p) = canvas.interact_pointer_pos()
        {
            let d = p - from;
            let mut n = c.clone();
            n.cells[i] = Some(Cell {
                pan: start.dragged([rect.width(), rect.height()], img, [d.x, d.y]),
                ..start
            });
            self.set_base(app, Base::Collage(n));
        }
        let scroll = ui.input(|inp| inp.smooth_scroll_delta.y);
        if scroll != 0.0
            && ui
                .input(|inp| inp.pointer.hover_pos())
                .is_some_and(|p| rect.contains(p))
        {
            let z = self.cell_zoom.map_or(cell.zoom.get(), |(z, _)| z);
            self.cell_zoom = Some(((z * (scroll * 0.002).exp()).clamp(1.0, 8.0), Instant::now()));
        }
        if let Some((z, at)) = self.cell_zoom {
            if at.elapsed() > Duration::from_millis(300) {
                self.cell_zoom = None;
                let mut n = c.clone();
                n.cells[i] = Some(Cell {
                    zoom: Finite::new(z).unwrap_or(Finite::ONE),
                    ..cell
                });
                self.set_base(app, Base::Collage(n));
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(60));
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    format!("{z:.1}×"),
                    FontId::new(theme::TITLE, theme::bold()),
                    Color32::WHITE,
                );
            }
        }
    }

    /// 選中格子的小選單：換一張、調整位置、填滿格子／顯示整張、移除。
    fn cell_menu(
        &mut self,
        app: &mut App,
        ui: &mut Ui,
        c: &Collage,
        cells: &[[f32; 4]],
        view: &View,
    ) {
        let Some(i) = self.cell else { return };
        let Some(Some(cell)) = c.cells.get(i) else {
            return;
        };
        if self.gesture.is_some() {
            return;
        }
        let rect = view.rect_of(cells[i]);
        let at = pos2(view.rect.right() + 14.0, rect.center().y - 24.0);
        let adjust = if self.cell_adjust {
            "調整好了"
        } else {
            "調整位置"
        };
        let (fit_glyph, fit_label) = fit_toggle(cell.fit);
        let items = [
            (Glyph::Swap, "換一張"),
            (Glyph::Move, adjust),
            (fit_glyph, fit_label),
            (Glyph::Base(Icon::Trash), "移除"),
        ];
        match chrome::float_menu(ui, at, &items) {
            Some(0) => {
                self.cell_adjust = false;
                app.notify("在下面點一張，換掉選中的格子");
            }
            Some(1) => self.cell_adjust = !self.cell_adjust,
            Some(2) => {
                let mut n = c.clone();
                n.cells[i] = Some(toggled_fit(cell));
                self.set_base(app, Base::Collage(n));
            }
            Some(3) => {
                if c.filled().count() <= 1 {
                    app.notify("拼圖至少要留一張");
                    return;
                }
                let mut n = c.clone();
                n.cells[i] = None;
                self.cell_adjust = false;
                self.set_base(app, Base::Collage(n));
            }
            _ => {}
        }
    }

    /// 左上的六種版型。
    fn layout_panel(&mut self, app: &mut App, ui: &mut Ui, c: &Collage, full: Rect) {
        let panel = Rect::from_min_size(full.min + vec2(24.0, 96.0), vec2(136.0, 196.0));
        let painter = ui.painter().clone();
        painter.rect_filled(
            panel,
            CornerRadius::same(20),
            Color32::from_rgb(0x1A, 0x1C, 0x21),
        );
        for (k, layout) in Layout::ALL.iter().enumerate() {
            let (col, row) = (k % 2, k / 2);
            let r = Rect::from_min_size(
                panel.min + vec2(10.0 + col as f32 * 62.0, 10.0 + row as f32 * 60.0),
                vec2(54.0, 54.0),
            );
            let on = c.layout == *layout;
            let resp = ui
                .interact(r, egui::Id::unique(("layout", k)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(layout_name(*layout));
            let bg = if resp.hovered() {
                Color32::from_white_alpha(18)
            } else {
                Color32::TRANSPARENT
            };
            painter.rect_filled(r, CornerRadius::same(10), bg);
            painter.rect_stroke(
                r,
                CornerRadius::same(10),
                Stroke::new(
                    if on { 2.5 } else { 1.0 },
                    if on {
                        Color32::WHITE
                    } else {
                        Color32::from_white_alpha(60)
                    },
                ),
                StrokeKind::Inside,
            );
            let inner = r.shrink(10.0);
            for [x0, y0, x1, y1] in layout.slots() {
                let s = Rect::from_min_max(
                    pos2(
                        inner.left() + inner.width() * x0,
                        inner.top() + inner.height() * y0,
                    ),
                    pos2(
                        inner.left() + inner.width() * x1,
                        inner.top() + inner.height() * y1,
                    ),
                )
                .shrink(1.5);
                painter.rect_filled(
                    s,
                    CornerRadius::same(2),
                    if on {
                        Color32::WHITE
                    } else {
                        Color32::from_white_alpha(120)
                    },
                );
            }
            if resp.clicked() && !on {
                self.cell = None;
                self.cell_adjust = false;
                self.set_base(app, Base::Collage(relayout(c, *layout)));
            }
        }
    }

    /// 右邊：加字、間距、底色。
    fn collage_tools(&mut self, app: &mut App, ui: &mut Ui, c: &Collage, full: Rect) {
        let x = full.right() - 24.0 - 22.0;
        let y0 = full.top() + 150.0;
        let slot = |y: f32| Rect::from_center_size(pos2(x, y), vec2(44.0, 44.0));
        let painter = ui.painter().clone();
        let label_at = |y: f32| pos2(x - 32.0, y);
        chrome::side_label(&painter, label_at(y0), "加字", true);
        if chrome::round_text(ui, slot(y0), "Aa", "在整張拼圖上加字", false).clicked() {
            self.start_text(TextDraft::new(&self.session, None));
        }
        let y1 = y0 + 56.0;
        chrome::side_label(&painter, label_at(y1), &format!("間距 {}", c.gap), true);
        if chrome::round(ui, slot(y1), Glyph::Gap, "間距：0、6、12、24", false, true).clicked()
        {
            let next = GAPS[(GAPS.iter().position(|g| *g == c.gap).unwrap_or(0) + 1) % GAPS.len()];
            let mut n = c.clone();
            n.gap = next;
            self.set_base(app, Base::Collage(n));
        }
        let y2 = y1 + 56.0;
        chrome::side_label(&painter, label_at(y2), "底色", true);
        let r = slot(y2);
        let resp = ui
            .interact(r, egui::Id::unique("collage-bg"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("換底色");
        painter.circle_filled(
            r.center(),
            22.0,
            if resp.hovered() {
                Color32::from_white_alpha(40)
            } else {
                chrome::TOOL
            },
        );
        let [rr, gg, bb, _] = c.bg.0;
        painter.circle(
            r.center(),
            12.0,
            Color32::from_rgb(rr, gg, bb),
            Stroke::new(1.5, Color32::from_white_alpha(140)),
        );
        if resp.clicked() {
            let k = BACKGROUNDS.iter().position(|b| *b == c.bg).unwrap_or(0);
            let mut n = c.clone();
            n.bg = BACKGROUNDS[(k + 1) % BACKGROUNDS.len()];
            self.set_base(app, Base::Collage(n));
        }
    }

    /// 下面的「從梗圖庫挑」。點一張放進選中的格子（沒選就放第一個空格）。
    fn picker(&mut self, app: &mut App, ui: &mut Ui, c: &Collage, full: Rect, top: f32) {
        let painter = ui.painter().clone();
        let band = Rect::from_min_max(pos2(full.left(), top), full.max);
        painter.rect_filled(
            band,
            CornerRadius::ZERO,
            Color32::from_rgb(0x13, 0x15, 0x19),
        );
        painter.line_segment(
            [band.left_top(), band.right_top()],
            Stroke::new(1.0, Color32::from_white_alpha(24)),
        );
        let row_y = top + 30.0;
        painter.text(
            pos2(full.left() + 24.0, row_y),
            Align2::LEFT_CENTER,
            "從梗圖庫挑",
            FontId::new(theme::TITLE, theme::bold()),
            Color32::WHITE,
        );
        let field = Rect::from_min_size(pos2(full.left() + 130.0, row_y - 18.0), vec2(300.0, 36.0));
        painter.rect_filled(field, CornerRadius::same(18), chrome::TOOL);
        icons::paint(
            &painter,
            icons::square(pos2(field.left() + 20.0, field.center().y), 18.0),
            Icon::Search,
            chrome::MUTED,
        );
        let edit = egui::TextEdit::singleline(&mut self.picker_query)
            .frame(egui::Frame::NONE)
            .hint_text(
                egui::RichText::new("搜尋圖裡的字").color(Color32::from_rgb(0xC4, 0xC6, 0xD0)),
            )
            .text_color(Color32::WHITE)
            .font(FontId::proportional(theme::BODY));
        ui.put(
            Rect::from_min_max(
                pos2(field.left() + 36.0, field.top() + 8.0),
                pos2(field.right() - 12.0, field.bottom() - 6.0),
            ),
            edit,
        );
        let filled: Vec<Option<MemeId>> =
            c.cells.iter().map(|x| x.as_ref().map(|c| c.meme)).collect();
        let hint = match self.cell {
            Some(i) if c.cells.get(i).is_some_and(Option::is_some) => {
                format!("點一下換掉第 {} 格", i + 1)
            }
            Some(i) => format!("點一下放進第 {} 格", i + 1),
            None => "點一下放進第一個空格".to_string(),
        };
        painter.text(
            pos2(field.right() + 24.0, row_y),
            Align2::LEFT_CENTER,
            hint,
            FontId::proportional(theme::LABEL_LARGE),
            chrome::MUTED,
        );

        let ids = self.picker_ids(app);
        let strip = Rect::from_min_max(
            pos2(full.left() + 24.0, top + 60.0),
            pos2(full.right() - 440.0, full.bottom() - 14.0),
        );
        let tile = vec2(96.0, strip.height());
        let mut chosen = None;
        let mut want = Vec::new();
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(strip));
        egui::ScrollArea::horizontal()
            .id_salt("collage-picker")
            .show(&mut child, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for id in &ids {
                        let (r, resp) = ui.allocate_exact_size(tile, Sense::click());
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let p = ui.painter();
                        p.rect_filled(
                            r,
                            CornerRadius::same(10),
                            Color32::from_rgb(0x24, 0x27, 0x2C),
                        );
                        if let Some(item) = app.item(*id) {
                            want.push(app.thumb_request(item, false));
                            if let Some(tex) = app.thumbs.get(Key {
                                id: *id,
                                big: false,
                            }) {
                                let [tw, th] = tex.size();
                                let (ta, sa) =
                                    (tw as f32 / th.max(1) as f32, r.width() / r.height());
                                let uv = if ta > sa {
                                    let u = sa / ta;
                                    Rect::from_min_max(
                                        pos2((1.0 - u) / 2.0, 0.0),
                                        pos2((1.0 + u) / 2.0, 1.0),
                                    )
                                } else {
                                    let v = ta / sa;
                                    Rect::from_min_max(
                                        pos2(0.0, (1.0 - v) / 2.0),
                                        pos2(1.0, (1.0 + v) / 2.0),
                                    )
                                };
                                egui::Image::from_texture((tex.id(), tex.size_vec2()))
                                    .uv(uv)
                                    .corner_radius(CornerRadius::same(10))
                                    .paint_at(ui, r);
                            }
                        }
                        let p = ui.painter();
                        if let Some(k) = filled.iter().position(|m| *m == Some(*id)) {
                            p.rect_filled(
                                r,
                                CornerRadius::same(10),
                                Color32::from_black_alpha(110),
                            );
                            let b = r.right_top() + vec2(-16.0, 16.0);
                            p.circle_filled(b, 12.0, chrome::PRIMARY);
                            p.text(
                                b,
                                Align2::CENTER_CENTER,
                                format!("{}", k + 1),
                                FontId::new(theme::LABEL, theme::bold()),
                                Color32::WHITE,
                            );
                        }
                        if resp.hovered() {
                            p.rect_stroke(
                                r,
                                CornerRadius::same(10),
                                Stroke::new(2.0, Color32::WHITE),
                                StrokeKind::Inside,
                            );
                        }
                        if resp.clicked() {
                            chosen = Some(*id);
                        }
                    }
                });
            });
        app.thumbs.want(want);
        if let Some(id) = chosen {
            let mut n = c.clone();
            let at = place(&mut n, self.cell, id);
            self.set_base(app, Base::Collage(n.clone()));
            self.cell = n.cells.iter().position(Option::is_none).or(Some(at));
            self.cell_adjust = false;
        }
    }
}

fn layout_name(l: Layout) -> &'static str {
    match l {
        Layout::Stack2 => "上下 2 張",
        Layout::Side2 => "左右 2 張",
        Layout::Stack3 => "上下 3 張",
        Layout::Grid4 => "2×2",
        Layout::BigLeft => "左大右二",
        Layout::BigTop => "上大下二",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meme(n: u128) -> MemeId {
        MemeId::from_parts(1_765_000_000_000, n)
    }

    #[test]
    fn relayout_keeps_the_order_gap_and_background() {
        let mut c = Collage::new(Layout::Stack2, &[meme(1), meme(2)]);
        c.gap = 12;
        c.bg = Rgba::BLACK;
        let n = relayout(&c, Layout::Stack3);
        let order: Vec<MemeId> = n.filled().map(|x| x.meme).collect();
        assert_eq!(order, [meme(1), meme(2)]);
        assert_eq!(n.cells.len(), 3, "多出來的格子是空的");
        assert_eq!((n.gap, n.bg), (12, Rgba::BLACK));
        assert_eq!((n.width, n.height), (1080, 1350), "上下排是直式");
        let back = relayout(&n, Layout::Side2);
        assert_eq!(back.cells.len(), 2);
        assert_eq!((back.width, back.height), (1350, 1080));
        assert!(
            meme_core::edit::EditSession::new(Base::Collage(back)).is_ok(),
            "EditDoc 收得下"
        );
    }

    #[test]
    fn pictures_go_in_whole_and_the_menu_switches_between_fill_and_whole() {
        let mut c = Collage::new(Layout::Stack2, &[meme(1)]);
        let at = place(&mut c, None, meme(2));
        let placed = c.cells[at].clone().unwrap();
        assert_eq!(placed.fit, Fit::Contain, "從圖庫放進格子預設整張看得到");
        let mut moved = placed.clone();
        moved.zoom = Finite::new(3.0).unwrap();
        let filled = toggled_fit(&moved);
        assert_eq!(filled.fit, Fit::Cover);
        assert_eq!(
            (filled.meme, filled.zoom),
            (meme(2), Finite::ONE),
            "換放法時縮放回到 1"
        );
        assert_eq!(toggled_fit(&filled).fit, Fit::Contain);
    }

    #[test]
    fn relayout_keeps_each_cells_fit() {
        let mut c = Collage::new(Layout::Stack2, &[meme(1), meme(2)]);
        c.cells[1] = Some(toggled_fit(c.cells[1].as_ref().unwrap()));
        let n = relayout(&c, Layout::Grid4);
        let fits: Vec<Fit> = n.filled().map(|x| x.fit).collect();
        assert_eq!(fits, [Fit::Contain, Fit::Cover]);
    }

    #[test]
    fn placing_fills_the_selected_cell_then_the_first_empty_one() {
        let mut c = Collage::new(Layout::Stack3, &[meme(1)]);
        assert_eq!(place(&mut c, None, meme(2)), 1, "沒選就放第一個空格");
        assert_eq!(place(&mut c, Some(0), meme(3)), 0, "選了就換掉那格");
        assert_eq!(c.cells[0].as_ref().unwrap().meme, meme(3));
        assert_eq!(place(&mut c, None, meme(4)), 2);
        assert_eq!(place(&mut c, None, meme(5)), 2, "都滿了就換最後一格");
        assert_eq!(
            place(&mut c, Some(9), meme(6)),
            2,
            "選的格子不存在時當作沒選"
        );
    }
}
