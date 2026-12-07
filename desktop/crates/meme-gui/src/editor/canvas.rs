//! 主畫面（編輯器-01、03、06、09）與打字畫面（編輯器-02）：畫布、文字的選取拖曳縮放刪除、GIF 影格條、
//! 去字之後的提示、按住空白鍵看原圖。

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Key, Painter, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use meme_core::edit::{
    Align, EditOp, FontId as Face, FrameRange, LayerId, Rgba, TextLayer, TextStyle,
};

use super::chrome::{self, Glyph, Pill};
use super::logic::{self, Gesture, LayerBox, TextDraft, View};
use super::preview::{self, paint_layer};
use super::{Editor, Modal, Outcome, StripDrag, Tool, renderer};
use crate::app::App;
use crate::icons::{self, Icon};
use crate::theme;

pub const COLORS: [[u8; 3]; 9] = [
    [0xFF, 0xFF, 0xFF],
    [0x11, 0x11, 0x11],
    [0xFF, 0xD6, 0x0A],
    [0xFF, 0x3B, 0x30],
    [0xFF, 0x95, 0x00],
    [0x34, 0xC7, 0x59],
    [0x3B, 0x6F, 0xD8],
    [0xAF, 0x52, 0xDE],
    [0xFF, 0x6F, 0xB5],
];

/// 字型膠囊上的字：用該字型本身畫（`meme_core::render`），淺色與深色各一張。
pub struct Chip {
    pub font: Face,
    light: TextureHandle,
    dark: TextureHandle,
    size: egui::Vec2,
}

fn chip_texture(
    ctx: &egui::Context,
    font: Face,
    color: Rgba,
) -> Option<(TextureHandle, egui::Vec2)> {
    let mut l = TextLayer::new(LayerId(0), font.label());
    l.font = font;
    l.style = TextStyle::Plain;
    l.color = color;
    // 手寫體的筆畫細、字面小，用同樣大小畫在膠囊上讀不出來，放大一些。
    let size = if font == Face::Hand { 0.7 } else { 0.42 };
    l.size = meme_core::edit::Finite::new(size).ok()?;
    let p = meme_core::render::draw_layer(renderer().fonts(), &l, 440, 80)?;
    let img = egui::ColorImage::from_rgba_premultiplied(
        [p.pixmap.width() as usize, p.pixmap.height() as usize],
        p.pixmap.data(),
    );
    let size = vec2(p.pixmap.width() as f32, p.pixmap.height() as f32) / 2.0;
    Some((
        ctx.load_texture(
            format!("editor-chip-{font:?}-{color}"),
            img,
            TextureOptions::LINEAR,
        ),
        size,
    ))
}

fn chips(ctx: &egui::Context) -> Vec<Chip> {
    Face::ALL
        .iter()
        .filter_map(|f| {
            let (light, size) = chip_texture(ctx, *f, Rgba::WHITE)?;
            let (dark, _) = chip_texture(ctx, *f, Rgba::opaque(0x11, 0x13, 0x18))?;
            Some(Chip {
                font: *f,
                light,
                dark,
                size,
            })
        })
        .collect()
}

fn layer_visible(l: &TextLayer, frame: usize, animated: bool) -> bool {
    !animated || l.frames.is_none_or(|r| r.contains(frame as u32))
}

impl Editor {
    pub(super) fn current_frame(&self) -> usize {
        if self.preview.animated() {
            self.playback.frame
        } else {
            0
        }
    }

    /// 畫面上的字（由下往上），拖動中的那段換成拖到一半的樣子。
    pub(super) fn shown_layers(&self, frame: usize) -> Vec<TextLayer> {
        let animated = self.preview.animated();
        self.session
            .scene()
            .layers
            .into_iter()
            .map(|l| match &self.live {
                Some(live) if live.id == l.id => live.clone(),
                _ => l.clone(),
            })
            .filter(|l| layer_visible(l, frame, animated))
            .collect()
    }

    /// 每段字的外框（螢幕座標）；順便讓預覽把紋理備好。
    pub(super) fn layer_boxes(
        &mut self,
        ctx: &egui::Context,
        view: &View,
        layers: &[TextLayer],
    ) -> Vec<(LayerId, LayerBox)> {
        layers
            .iter()
            .map(|l| {
                let t = self.preview.layer(ctx, renderer().fonts(), l);
                (l.id, LayerBox::of(view, l, t.laid, 6.0))
            })
            .collect()
    }

    /// 底圖、棋盤格、字。`skip` 那段不畫（打字中另外畫在最上面）。
    pub(super) fn paint_scene(
        &mut self,
        ctx: &egui::Context,
        painter: &Painter,
        view: &View,
        frame: usize,
        skip: Option<LayerId>,
    ) {
        chrome::checker(painter, view.rect);
        preview::paint_texture(
            painter,
            self.preview.frame_tex(frame),
            view.rect,
            Color32::WHITE,
        );
        for l in self.shown_layers(frame) {
            if Some(l.id) == skip {
                continue;
            }
            let t = self.preview.layer(ctx, renderer().fonts(), &l);
            paint_layer(painter, view, t, Color32::WHITE);
        }
    }

    /// 按住空白鍵（打字中不算）時畫原圖。回傳有沒有在看原圖。
    pub(super) fn peek(&mut self, ui: &mut Ui, stage: Rect, full: Rect) -> bool {
        let held = self.peek_forced
            || (!ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_down(Key::Space)));
        if !held {
            return false;
        }
        let view = View::fit(stage, self.preview.original_size);
        let painter = ui.painter();
        chrome::checker(painter, view.rect);
        preview::paint_texture(painter, &self.preview.original, view.rect, Color32::WHITE);
        let badge = Rect::from_min_size(view.rect.min + vec2(12.0, 12.0), vec2(48.0, 26.0));
        painter.rect_filled(
            badge,
            CornerRadius::same(13),
            Color32::from_rgba_premultiplied(40, 20, 24, 200),
        );
        painter.text(
            badge.center(),
            Align2::CENTER_CENTER,
            "原圖",
            FontId::new(theme::LABEL, theme::bold()),
            Color32::WHITE,
        );
        let font = FontId::proportional(theme::LABEL_LARGE);
        let g = painter.layout_no_wrap(
            "正在看原圖，放開回到編輯".into(),
            font,
            chrome::SURFACE_DARK,
        );
        let r = Align2::LEFT_BOTTOM.anchor_size(
            pos2(full.left() + 24.0, full.bottom() - 22.0),
            g.size() + vec2(32.0, 18.0),
        );
        painter.rect_filled(r, CornerRadius::same(20), Color32::WHITE);
        painter.galley(r.min + vec2(16.0, 9.0), g, Color32::WHITE);
        true
    }

    /// 左上關閉、上方中間復原／重做。
    pub(super) fn top_bar(&mut self, app: &mut App, ui: &mut Ui, full: Rect) -> Outcome {
        let close = Rect::from_min_size(full.min + vec2(24.0, 22.0), vec2(44.0, 44.0));
        let mut out = Outcome::Stay;
        if chrome::round(
            ui,
            close,
            Glyph::Base(Icon::Close),
            "關閉（Esc）",
            false,
            true,
        )
        .clicked()
        {
            out = self.request_close(super::Exit::Editor);
        }
        let c = full.center().x;
        let undo = Rect::from_min_size(pos2(c - 44.0, full.top() + 24.0), vec2(40.0, 40.0));
        let redo = Rect::from_min_size(pos2(c + 4.0, full.top() + 24.0), vec2(40.0, 40.0));
        let can_undo = self.session.can_undo();
        let can_redo = self.session.can_redo();
        if chrome::round(ui, undo, Glyph::Undo, "復原（Ctrl+Z）", false, can_undo).clicked() {
            self.undo(app);
        }
        if chrome::round(ui, redo, Glyph::Redo, "重做（Ctrl+Y）", false, can_redo).clicked() {
            self.redo(app);
        }
        out
    }

    /// 右下固定的「複製」「另存新圖」。
    pub(super) fn bottom_actions(&mut self, app: &mut App, ui: &mut Ui, full: Rect) {
        let at = pos2(full.right() - 24.0, full.bottom() - 22.0);
        if let Modal::Saving(job) = &self.modal {
            chrome::saving_pill(ui, (at, Align2::RIGHT_BOTTOM), job.step());
            return;
        }
        let save = chrome::pill(
            ui,
            (at, Align2::RIGHT_BOTTOM),
            Pill::Primary,
            None,
            "另存新圖",
            Some(Glyph::Base(Icon::ChevronRight)),
            true,
        );
        let save_rect = save.rect;
        if save.on_hover_text("Ctrl+S").clicked() {
            self.modal = Modal::Save(self.save_form(app));
        }
        let copy = chrome::pill(
            ui,
            (pos2(save_rect.left() - 12.0, at.y), Align2::RIGHT_BOTTOM),
            Pill::Tool,
            Some(Glyph::Base(Icon::Copy)),
            "複製",
            None,
            true,
        );
        if copy.on_hover_text("不存，直接放進剪貼簿").clicked() {
            self.copy(app);
        }
    }

    /// 文字的選取、拖曳、縮放旋轉、刪除與小選單。回傳點在畫布空白處的位置（比例座標）。
    pub(super) fn layer_interaction(
        &mut self,
        app: &mut App,
        ui: &mut Ui,
        view: &View,
        canvas: &egui::Response,
        full: Rect,
    ) -> Option<[f32; 2]> {
        let ctx = ui.ctx().clone();
        let frame = self.current_frame();
        let layers = self.shown_layers(frame);
        let boxes = self.layer_boxes(&ctx, view, &layers);
        let hit = |p: Pos2| {
            boxes
                .iter()
                .rev()
                .find(|(_, b)| b.contains(p))
                .map(|(id, _)| *id)
        };
        let layer_of = |id: LayerId| layers.iter().find(|l| l.id == id).cloned();

        let mut clicked_empty = None;
        let trash = pos2(full.center().x, full.bottom() - 58.0);

        // 選中那段的兩個圓鈕：比畫布晚註冊，壓在上面。
        let selected_box = self
            .selected
            .and_then(|id| boxes.iter().find(|(i, _)| *i == id).map(|(_, b)| *b));
        if let (Some(id), Some(b)) = (self.selected, selected_box) {
            let del = ui
                .interact(
                    Rect::from_center_size(b.delete_handle(), vec2(26.0, 26.0)),
                    egui::Id::unique("del-handle"),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("刪除這段字（Delete）");
            if del.clicked() {
                self.push(app, EditOp::RemoveText { id });
                return None;
            }
            let tr = ui
                .interact(
                    Rect::from_center_size(b.transform_handle(), vec2(26.0, 26.0)),
                    egui::Id::unique("transform-handle"),
                    Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text("拖這裡縮放與旋轉");
            if tr.drag_started()
                && let (Some(p), Some(l)) = (chrome::press_origin(&tr), layer_of(id))
            {
                self.gesture = Some(Gesture::Transform {
                    id,
                    center: b.center,
                    from: p - b.center,
                    start: l.clone(),
                });
                self.live = Some(l);
            }
            if tr.dragged()
                && let (
                    Some(p),
                    Some(Gesture::Transform {
                        start,
                        center,
                        from,
                        ..
                    }),
                ) = (tr.interact_pointer_pos(), &self.gesture)
            {
                self.live = Some(logic::drag_transform(start, *center, *from, p));
            }
            if tr.drag_stopped() {
                self.end_gesture(app);
            }
        }

        if canvas.drag_started()
            && let Some(p) = chrome::press_origin(canvas)
            && let Some(id) = hit(p)
            && let Some(l) = layer_of(id)
        {
            self.selected = Some(id);
            self.note = None;
            self.gesture = Some(Gesture::Move {
                id,
                grab: p,
                start: l.clone(),
            });
            self.live = Some(l);
        }
        if canvas.dragged()
            && let (Some(p), Some(Gesture::Move { start, grab, .. })) =
                (canvas.interact_pointer_pos(), &self.gesture)
        {
            let (l, snap) = logic::drag_move(start, *grab, p, view);
            self.live = Some(l);
            self.snap = snap;
            self.over_trash = logic::over_trash(p, trash, 40.0);
        }
        if canvas.drag_stopped() && matches!(self.gesture, Some(Gesture::Move { .. })) {
            self.end_gesture(app);
        }

        if canvas.clicked()
            && let Some(p) = canvas.interact_pointer_pos()
        {
            match hit(p) {
                Some(id) if self.selected == Some(id) => {
                    if let Some(l) = layer_of(id) {
                        self.start_text(TextDraft::edit(l));
                    }
                }
                Some(id) => {
                    self.selected = Some(id);
                    self.note = None;
                }
                None if self.selected.is_some() => self.selected = None,
                None => clicked_empty = Some(view.to_norm(p)),
            }
        }
        if canvas.double_clicked()
            && let Some(p) = canvas.interact_pointer_pos()
            && let Some(l) = hit(p).and_then(layer_of)
        {
            self.start_text(TextDraft::edit(l));
        }
        if canvas.secondary_clicked()
            && let Some(p) = canvas.interact_pointer_pos()
        {
            self.selected = hit(p);
        }

        // 滾輪縮放：滑鼠下的那段（沒有就選中的那段），停 0.4 秒才記成一步。
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        let hover = ui.input(|i| i.pointer.hover_pos());
        if scroll != 0.0
            && self.gesture.is_none()
            && let Some(id) = hover
                .filter(|p| view.rect.contains(*p))
                .and_then(hit)
                .or(self.selected)
            && let Some(l) = layer_of(id)
        {
            if self.wheel_start.as_ref().is_none_or(|(s, _)| s.id != id) {
                self.commit_wheel(app);
                self.wheel_start = Some((l.clone(), Instant::now()));
            }
            self.live = Some(logic::wheel_scale(&l, scroll));
            if let Some((_, at)) = &mut self.wheel_start {
                *at = Instant::now();
            }
            self.selected = Some(id);
        }
        if let Some((_, at)) = &self.wheel_start {
            if at.elapsed() > Duration::from_millis(400) {
                self.commit_wheel(app);
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }

        clicked_empty
    }

    fn commit_wheel(&mut self, app: &mut App) {
        if let (Some((start, _)), Some(live)) = (self.wheel_start.take(), self.live.take())
            && let Some(op) = logic::update_op(&start, &live)
        {
            self.push(app, op);
        }
    }

    fn end_gesture(&mut self, app: &mut App) {
        let (Some(g), Some(live)) = (self.gesture.take(), self.live.take()) else {
            return;
        };
        let trashed = matches!(g, Gesture::Move { .. }) && self.over_trash;
        self.snap = logic::Snap::default();
        self.over_trash = false;
        if trashed {
            self.push(app, EditOp::RemoveText { id: g.id() });
        } else if let Some(op) = logic::update_op(g.start(), &live) {
            self.push(app, op);
        }
    }

    pub(super) fn start_text(&mut self, draft: TextDraft) {
        self.selected = None;
        self.note = None;
        self.focus_text = true;
        self.tool = Tool::Text(draft);
    }

    /// 選取框、控制點、對齊線、垃圾桶、小選單。
    pub(super) fn layer_overlays(&mut self, app: &mut App, ui: &mut Ui, view: &View, full: Rect) {
        let ctx = ui.ctx().clone();
        let painter = ui.painter().clone();
        let blue = chrome::PRIMARY;
        if self.snap.vertical {
            let x = view.rect.center().x;
            painter.line_segment(
                [pos2(x, view.rect.top()), pos2(x, view.rect.bottom())],
                Stroke::new(2.0, blue),
            );
        }
        if self.snap.horizontal {
            let y = view.rect.center().y;
            painter.line_segment(
                [pos2(view.rect.left(), y), pos2(view.rect.right(), y)],
                Stroke::new(2.0, blue),
            );
        }
        let frame = self.current_frame();
        let layers = self.shown_layers(frame);
        let Some(sel) = self
            .selected
            .and_then(|id| layers.iter().find(|l| l.id == id).cloned())
        else {
            return;
        };
        let laid = self.preview.layer(&ctx, renderer().fonts(), &sel).laid;
        let b = LayerBox::of(view, &sel, laid, 6.0);
        let c = b.corners();
        painter.add(Shape::closed_line(
            c.to_vec(),
            Stroke::new(1.5, Color32::WHITE),
        ));
        handle(&painter, b.delete_handle(), Glyph::Base(Icon::Close));
        handle(&painter, b.transform_handle(), Glyph::Base(Icon::Refresh));

        if self.gesture.is_some() {
            if matches!(self.gesture, Some(Gesture::Move { .. })) {
                let trash = pos2(full.center().x, full.bottom() - 58.0);
                let hot = self.over_trash;
                let r = if hot { 38.0 } else { 30.0 };
                painter.text(
                    trash - vec2(0.0, 52.0),
                    Align2::CENTER_CENTER,
                    "拖到這裡刪除",
                    FontId::proportional(theme::LABEL_LARGE),
                    Color32::from_white_alpha(220),
                );
                painter.circle(
                    trash,
                    r,
                    if hot {
                        chrome::DANGER
                    } else {
                        Color32::from_rgb(0x1E, 0x20, 0x26)
                    },
                    Stroke::new(
                        2.0,
                        if hot {
                            chrome::DANGER
                        } else {
                            Color32::from_white_alpha(160)
                        },
                    ),
                );
                icons::paint(
                    &painter,
                    icons::square(trash, if hot { 26.0 } else { 22.0 }),
                    Icon::Trash,
                    Color32::WHITE,
                );
            }
            return;
        }
        let right = c.iter().map(|p| p.x).fold(f32::MIN, f32::max);
        let top = c.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        let bottom = c.iter().map(|p| p.y).fold(f32::MIN, f32::max);
        let at = pos2(
            (right + 22.0).min(full.right() - 400.0),
            ((top + bottom) / 2.0 - 24.0).clamp(full.top() + 80.0, full.bottom() - 150.0),
        );
        let items = [
            (Glyph::Base(Icon::Edit), "改字"),
            (Glyph::Base(Icon::Copy), "複製一份"),
            (Glyph::Layers, "移到最上層"),
        ];
        match chrome::float_menu(ui, at, &items) {
            Some(0) => self.start_text(TextDraft::edit(sel)),
            Some(1) => {
                let op = logic::duplicate_op(&self.session, &sel);
                if let EditOp::AddText(l) = &op {
                    self.selected = Some(l.id);
                }
                self.push(app, op);
            }
            Some(2) => self.push(app, EditOp::RaiseText { id: sel.id }),
            _ => {}
        }
    }

    /// 編輯器-01／03／06／09：主畫面。
    pub(super) fn idle_screen(&mut self, app: &mut App, ui: &mut Ui, full: Rect) -> Outcome {
        let ctx = ui.ctx().clone();
        let gif = self.preview.animated();
        self.tick_playback(&ctx);
        let bottom = if gif { 150.0 } else { 124.0 };
        let stage =
            Rect::from_min_max(full.min + vec2(200.0, 86.0), full.max - vec2(200.0, bottom));
        if self.gesture.is_none() && self.peek(ui, stage, full) {
            return Outcome::Stay;
        }
        let view = View::fit(stage, self.preview.size);
        let canvas = ui.interact(
            view.rect,
            egui::Id::unique("canvas"),
            Sense::click_and_drag(),
        );
        let mut out = self.top_bar(app, ui, full);
        if let Some(p) = self.layer_interaction(app, ui, &view, &canvas, full)
            && !matches!(self.tool, Tool::Text(_))
        {
            self.start_text(TextDraft::new(&self.session, Some(p)));
        }
        let frame = self.current_frame();
        let painter = ui.painter().clone();
        self.paint_scene(&ctx, &painter, &view, frame, None);
        self.layer_overlays(app, ui, &view, full);
        self.tool_column(app, ui, full);
        if gif {
            self.frame_strip(app, ui, full);
        } else {
            chrome::space_hint(
                &painter,
                pos2(full.left() + 24.0, full.bottom() - 22.0),
                if self.note.is_some() {
                    "比較"
                } else {
                    "看原圖"
                },
            );
        }
        self.erase_note_bar(app, ui, &view);
        self.bottom_actions(app, ui, full);
        if let Some(o) = self.idle_keys(app, ui) {
            out = o;
        }
        out
    }

    /// 主畫面的鍵盤：Ctrl+Z／Ctrl+Y 復原重做、Delete 刪選中的字、Ctrl+S 直接另存、Ctrl+C 複製、Esc 取消選取或關閉。
    pub(super) fn idle_keys(&mut self, app: &mut App, ui: &mut Ui) -> Option<Outcome> {
        if ui.ctx().egui_wants_keyboard_input() || !matches!(self.modal, Modal::None) {
            return None;
        }
        let (undo, redo, del, save, copy, esc) = ui.input_mut(|i| {
            let redo = i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::Z)
                || i.consume_key(egui::Modifiers::COMMAND, Key::Y);
            (
                i.consume_key(egui::Modifiers::COMMAND, Key::Z),
                redo,
                i.key_pressed(Key::Delete),
                i.consume_key(egui::Modifiers::COMMAND, Key::S),
                i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
                i.key_pressed(Key::Escape),
            )
        });
        if undo {
            self.undo(app);
        }
        if redo {
            self.redo(app);
        }
        if del && let Some(id) = self.selected {
            self.push(app, EditOp::RemoveText { id });
        }
        if copy {
            self.copy(app);
        }
        if save {
            let form = self.save_form(app);
            return Some(self.save(app, &form));
        }
        if esc {
            if self.selected.take().is_some() || self.cell.take().is_some() {
                return None;
            }
            return Some(self.request_close(super::Exit::Editor));
        }
        None
    }

    /// 右邊一排工具（單張圖）。GIF 多一個速度、拼圖與去字停用並寫原因。
    fn tool_column(&mut self, app: &mut App, ui: &mut Ui, full: Rect) {
        let gif = self.preview.animated();
        let x = full.right() - 24.0 - 22.0;
        let mut y = full.top() + 150.0;
        let step = 56.0;
        let slot = |y: f32| Rect::from_center_size(pos2(x, y), vec2(44.0, 44.0));
        let painter = ui.painter().clone();
        let label_at = |y: f32| pos2(x - 22.0 - 10.0, y);

        chrome::side_label(&painter, label_at(y), "加字", true);
        if chrome::round_text(ui, slot(y), "Aa", "加字", false).clicked() {
            self.start_text(TextDraft::new(&self.session, None));
        }
        y += step;
        chrome::side_label(&painter, label_at(y), "裁切", true);
        if chrome::round(ui, slot(y), Glyph::Crop, "裁切與旋轉", false, true).clicked() {
            self.open_crop();
        }
        y += step;
        if gif {
            let speed = self.session.scene().speed;
            chrome::side_label(
                &painter,
                label_at(y),
                &format!("速度 {}", logic::speed_label(speed)),
                true,
            );
            if chrome::round(
                ui,
                slot(y),
                Glyph::Speed,
                "播放速度（0.5×、1×、1.5×、2×）",
                false,
                true,
            )
            .clicked()
            {
                self.push(
                    app,
                    EditOp::Speed {
                        speed: logic::next_speed(speed),
                    },
                );
            }
            y += step;
        }
        chrome::side_label(
            &painter,
            label_at(y),
            if gif {
                "拼圖（靜態圖才有）"
            } else {
                "拼圖"
            },
            !gif,
        );
        if chrome::round(ui, slot(y), Glyph::Collage, "拼圖", false, !gif).clicked() {
            self.start_collage(app);
        }
        y += step;
        chrome::side_label(
            &painter,
            label_at(y),
            if gif {
                "去掉原本的字（靜態圖才有）"
            } else {
                "去掉原本的字"
            },
            !gif,
        );
        if chrome::round(ui, slot(y), Glyph::Wand, "去掉原本的字", false, !gif).clicked() {
            self.open_erase();
        }
    }

    fn tick_playback(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().min(0.5);
        self.last_tick = now;
        if !self.preview.animated() {
            return;
        }
        let speed = self.session.scene().speed;
        let delays: Vec<u16> = self
            .preview
            .delays
            .iter()
            .map(|d| speed.apply(*d))
            .collect();
        let wait = self.playback.advance(dt, &delays);
        if wait.is_finite() {
            ctx.request_repaint_after(Duration::from_secs_f32(wait.max(0.005)));
        }
    }

    /// 編輯器-06：播放鈕、影格條（選中那段字的影格範圍是白框，拖兩端調整）、播放線、秒數。
    fn frame_strip(&mut self, app: &mut App, ui: &mut Ui, full: Rect) {
        let painter = ui.painter().clone();
        let n = self.preview.frames.len();
        let strip = Rect::from_min_max(
            pos2(full.left() + 90.0, full.bottom() - 74.0),
            pos2(full.right() - 480.0, full.bottom() - 22.0),
        );
        let play =
            Rect::from_center_size(pos2(full.left() + 46.0, strip.center().y), vec2(44.0, 44.0));
        let g = if self.playback.playing {
            Glyph::Pause
        } else {
            Glyph::Play
        };
        if chrome::round(
            ui,
            play,
            g,
            if self.playback.playing {
                "暫停"
            } else {
                "播放"
            },
            false,
            true,
        )
        .clicked()
        {
            self.playback.playing = !self.playback.playing;
            self.last_tick = Instant::now();
        }
        let x_of = |f: f32| strip.left() + strip.width() * f / n as f32;
        let frame_at = |x: f32| {
            (((x - strip.left()) / strip.width() * n as f32)
                .floor()
                .max(0.0) as usize)
                .min(n - 1)
        };

        let slots = n.min(12);
        let sw = strip.width() / slots as f32;
        painter.rect_filled(
            strip,
            CornerRadius::same(8),
            Color32::from_rgb(0x1E, 0x20, 0x26),
        );
        for k in 0..slots {
            let r = Rect::from_min_size(
                pos2(strip.left() + sw * k as f32, strip.top()),
                vec2(sw, strip.height()),
            );
            let tex = self.preview.frame_tex(k * n / slots);
            let [tw, th] = tex.size();
            let (ta, sa) = (tw as f32 / th.max(1) as f32, r.width() / r.height());
            let uv = if ta > sa {
                let u = sa / ta;
                Rect::from_min_max(pos2((1.0 - u) / 2.0, 0.0), pos2((1.0 + u) / 2.0, 1.0))
            } else {
                let v = ta / sa;
                Rect::from_min_max(pos2(0.0, (1.0 - v) / 2.0), pos2(1.0, (1.0 + v) / 2.0))
            };
            painter.image(tex.id(), r.shrink(0.5), uv, Color32::WHITE);
        }

        let layers = self.session.layers();
        let sel = self
            .selected
            .and_then(|id| layers.get(&id).cloned())
            .map(|l| match &self.live {
                Some(live) if live.id == l.id => live.clone(),
                _ => l,
            });
        let resp = ui.interact(
            strip.expand(6.0),
            egui::Id::unique("strip"),
            Sense::click_and_drag(),
        );
        let range = sel.as_ref().map(|l| {
            l.frames
                .map_or((0, n as u32), |r| (r.start, r.end.min(n as u32)))
        });
        if let Some((a, b)) = range {
            let (xa, xb) = (x_of(a as f32), x_of(b as f32));
            let shade = Color32::from_black_alpha(140);
            painter.rect_filled(
                Rect::from_min_max(strip.min, pos2(xa, strip.bottom())),
                CornerRadius::ZERO,
                shade,
            );
            painter.rect_filled(
                Rect::from_min_max(pos2(xb, strip.top()), strip.max),
                CornerRadius::ZERO,
                shade,
            );
            let frame_rect =
                Rect::from_min_max(pos2(xa, strip.top() - 2.0), pos2(xb, strip.bottom() + 2.0));
            painter.rect_stroke(
                frame_rect,
                CornerRadius::same(8),
                Stroke::new(3.0, Color32::WHITE),
                StrokeKind::Inside,
            );
            for x in [xa + 10.0, xb - 10.0] {
                painter.rect_filled(
                    Rect::from_center_size(pos2(x, strip.center().y), vec2(4.0, 22.0)),
                    CornerRadius::same(2),
                    chrome::SURFACE_DARK,
                );
            }
        }
        let head = x_of(self.playback.frame as f32 + 0.5);
        painter.line_segment(
            [
                pos2(head, strip.top() - 2.0),
                pos2(head, strip.bottom() + 2.0),
            ],
            Stroke::new(2.5, chrome::PRIMARY),
        );

        if resp.drag_started()
            && let Some(p) = chrome::press_origin(&resp)
        {
            self.strip_drag = Some(match (range, &sel) {
                (Some((a, _)), Some(l)) if (p.x - x_of(a as f32)).abs() <= 14.0 => {
                    StripDrag::Start(l.clone())
                }
                (Some((_, b)), Some(l)) if (p.x - x_of(b as f32)).abs() <= 14.0 => {
                    StripDrag::End(l.clone())
                }
                _ => StripDrag::Seek,
            });
        }
        if (resp.dragged() || resp.clicked())
            && let Some(p) = resp.interact_pointer_pos()
        {
            let f = frame_at(p.x);
            match &self.strip_drag {
                Some(StripDrag::Start(l)) => {
                    let end = l.frames.map_or(n as u32, |r| r.end.min(n as u32));
                    self.live = Some(with_frames(l, (f as u32).min(end - 1), end, n));
                }
                Some(StripDrag::End(l)) => {
                    let start = l.frames.map_or(0, |r| r.start);
                    let end = ((p.x - strip.left()) / strip.width() * n as f32).round() as u32;
                    self.live = Some(with_frames(l, start, end.clamp(start + 1, n as u32), n));
                }
                _ => self.playback.seek(f),
            }
        }
        if resp.drag_stopped() {
            if let Some(StripDrag::Start(l) | StripDrag::End(l)) = self.strip_drag.take()
                && let Some(live) = self.live.take()
                && let Some(op) = logic::update_op(&l, &live)
            {
                self.push(app, op);
            }
            self.strip_drag = None;
        }

        let speed = self.session.scene().speed;
        let delays: Vec<u16> = self
            .preview
            .delays
            .iter()
            .map(|d| speed.apply(*d))
            .collect();
        let (now, total) = logic::timeline(&delays, self.playback.frame);
        painter.text(
            pos2(strip.right() + 18.0, strip.center().y),
            Align2::LEFT_CENTER,
            // abs：第一格算出來是 -0.0，照印會顯示「-0.0」。
            format!("{:.1} / {total:.1} 秒", now.abs()),
            FontId::proportional(theme::LABEL_LARGE),
            Color32::from_white_alpha(220),
        );
        let caption = pos2(full.left() + 46.0 - 22.0, strip.top() - 24.0);
        let font = FontId::proportional(theme::LABEL_LARGE);
        match (sel, range) {
            (Some(l), Some((a, b))) => {
                let text = format!(
                    "選中的文字「{}」出現在第 {}–{} 格",
                    short(&l.text),
                    a + 1,
                    b
                );
                let g = painter.layout_no_wrap(text, font.clone(), Color32::from_white_alpha(230));
                let w = g.size().x;
                painter.galley(
                    pos2(caption.x, caption.y - g.size().y / 2.0),
                    g,
                    Color32::WHITE,
                );
                let tag = painter.layout_no_wrap(
                    "拖白框兩端調整".into(),
                    FontId::proportional(theme::LABEL),
                    Color32::WHITE,
                );
                let r = Rect::from_min_size(
                    pos2(caption.x + w + 12.0, caption.y - 13.0),
                    tag.size() + vec2(16.0, 8.0),
                );
                painter.rect_stroke(
                    r,
                    CornerRadius::same(8),
                    Stroke::new(1.0, Color32::from_white_alpha(140)),
                    StrokeKind::Inside,
                );
                painter.galley(r.min + vec2(8.0, 4.0), tag, Color32::WHITE);
            }
            _ => {
                painter.text(
                    caption,
                    Align2::LEFT_CENTER,
                    "點一段字，可以調它出現在哪幾格",
                    font,
                    chrome::MUTED,
                );
            }
        }
    }

    /// 去字之後的提示條（編輯器-09）。
    fn erase_note_bar(&mut self, app: &mut App, ui: &mut Ui, view: &View) {
        let Some(note) = self.note.clone() else {
            return;
        };
        let at = pos2(view.rect.center().x, view.rect.bottom() + 52.0);
        let center = note.bounds.map(|b| [b[0] + b[2] / 2.0, b[1] + b[3] / 2.0]);
        if note.clean {
            if chrome::hint_bar(ui, at, &note.done, &["在這裡打新的字"], false) == Some(0) {
                self.note = None;
                self.start_text(TextDraft::new(&self.session, center));
            }
        } else {
            match chrome::hint_bar(
                ui,
                at,
                "這塊背景太複雜，補得不乾淨",
                &["改用底框文字蓋住", "復原"],
                true,
            ) {
                Some(0) => {
                    self.note = None;
                    let mut d = TextDraft::new(&self.session, center);
                    d.layer.style = TextStyle::Box;
                    self.start_text(d);
                }
                Some(1) => {
                    self.note = None;
                    self.undo(app);
                }
                _ => {}
            }
        }
    }

    /// 編輯器-02：打字。字打在圖上，其餘變暗；上方樣式、對齊、陰影，左邊大小，下面字型與顏色。
    pub(super) fn text_screen(&mut self, app: &mut App, ui: &mut Ui, full: Rect) -> Outcome {
        let ctx = ui.ctx().clone();
        let Tool::Text(mut draft) = std::mem::replace(&mut self.tool, Tool::Idle) else {
            return Outcome::Stay;
        };
        if self.chips.is_none() {
            self.chips = Some(chips(&ctx));
        }
        let stage = Rect::from_min_max(full.min + vec2(200.0, 86.0), full.max - vec2(200.0, 200.0));
        let view = View::fit(stage, self.preview.size);
        let painter = ui.painter().clone();
        let frame = self.current_frame();
        let bg = ui.interact(full, egui::Id::unique("text-bg"), Sense::click());
        let canvas = ui.interact(view.rect, egui::Id::unique("text-canvas"), Sense::click());
        self.paint_scene(
            &ctx,
            &painter,
            &view,
            frame,
            draft.editing.as_ref().map(|l| l.id),
        );
        painter.rect_filled(view.rect, CornerRadius::ZERO, chrome::DIM);
        let t = self.preview.layer(&ctx, renderer().fonts(), &draft.layer);
        let (laid, caret) = (t.laid, t.caret);
        paint_layer(&painter, &view, t, Color32::WHITE);

        // 隱形的輸入框疊在字上：負責打字與輸入法，字本身由 render 畫。
        let b = LayerBox::of(&view, &draft.layer, laid, 0.0);
        let bounds = Rect::from_points(&b.corners()).expand(8.0);
        let edit_rect =
            Rect::from_center_size(bounds.center(), bounds.size().max(vec2(160.0, 48.0)));
        let resp = ui
            .scope(|ui| {
                let v = ui.visuals_mut();
                v.text_cursor.stroke = Stroke::NONE;
                v.selection.bg_fill = Color32::from_white_alpha(40);
                ui.put(
                    edit_rect,
                    egui::TextEdit::multiline(&mut draft.layer.text)
                        .frame(egui::Frame::NONE)
                        .text_color(Color32::TRANSPARENT)
                        .id(egui::Id::unique("text-input"))
                        .desired_rows(1),
                )
            })
            .inner;
        if std::mem::take(&mut self.focus_text) {
            resp.request_focus();
        }
        let blink = self.headless || (ui.input(|i| i.time) * 2.0) as i64 % 2 == 0;
        if blink && !draft.picking {
            let top = logic::local_to_screen(&view, &draft.layer, laid, [caret[0], caret[1]]);
            let bottom = logic::local_to_screen(&view, &draft.layer, laid, [caret[0], caret[2]]);
            painter.line_segment([top, bottom], Stroke::new(3.0, chrome::PRIMARY));
        }
        ctx.request_repaint_after(Duration::from_millis(500));

        let mut finish = false;
        let mut cancel = false;
        if draft.picking {
            if canvas.clicked()
                && let Some(p) = canvas.interact_pointer_pos()
                && let Some([r, g, b, _]) = self.preview.sample(view.to_norm(p))
            {
                draft.layer.color = Rgba::opaque(r, g, b);
                draft.picking = false;
                self.focus_text = true;
            }
        } else if (canvas.clicked()
            && !edit_rect.contains(canvas.interact_pointer_pos().unwrap_or_default()))
            || bg.clicked()
        {
            finish = true;
        }

        // 上方：樣式、對齊、陰影；右上「完成」。
        let c = full.center().x;
        let y = full.top() + 24.0;
        let style = Rect::from_min_size(pos2(c - 66.0, y), vec2(40.0, 40.0));
        if style_button(ui, style, draft.layer.style).clicked() {
            draft.layer.style = draft.layer.style.next();
            self.focus_text = true;
        }
        let align_g = match draft.layer.align {
            Align::Left => Glyph::AlignLeft,
            Align::Center => Glyph::AlignCenter,
            Align::Right => Glyph::AlignRight,
        };
        if chrome::round(
            ui,
            Rect::from_min_size(pos2(c - 20.0, y), vec2(40.0, 40.0)),
            align_g,
            "對齊",
            false,
            true,
        )
        .clicked()
        {
            draft.layer.align = match draft.layer.align {
                Align::Center => Align::Left,
                Align::Left => Align::Right,
                Align::Right => Align::Center,
            };
            self.focus_text = true;
        }
        if chrome::round(
            ui,
            Rect::from_min_size(pos2(c + 26.0, y), vec2(40.0, 40.0)),
            Glyph::Shadow,
            "陰影",
            draft.layer.shadow,
            true,
        )
        .clicked()
        {
            draft.layer.shadow = !draft.layer.shadow;
            self.focus_text = true;
        }
        if chrome::pill(
            ui,
            (pos2(full.right() - 24.0, y - 2.0), Align2::RIGHT_TOP),
            Pill::White,
            None,
            "完成",
            None,
            true,
        )
        .clicked()
        {
            finish = true;
        }

        self.size_slider(ui, &mut draft, full);
        self.font_row(ui, &mut draft, full);
        color_row(ui, &mut draft, full, &mut self.focus_text);

        let (esc, done_key) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::Escape),
                i.consume_key(egui::Modifiers::COMMAND, Key::Enter),
            )
        });
        if esc {
            if draft.picking {
                draft.picking = false;
            } else {
                cancel = true;
            }
        }
        if done_key {
            finish = true;
        }
        if cancel {
            self.selected = draft.editing.as_ref().map(|l| l.id);
            return Outcome::Stay;
        }
        if finish {
            let op = draft.finish();
            let keep = match &op {
                Some(EditOp::RemoveText { .. }) => None,
                Some(_) => Some(draft.layer.id),
                None => draft.editing.as_ref().map(|l| l.id),
            };
            if let Some(op) = op {
                self.push(app, op);
            }
            self.selected = keep;
            return Outcome::Stay;
        }
        self.tool = Tool::Text(draft);
        Outcome::Stay
    }

    /// 左邊直向的大小滑桿（上大下小），旁邊標字高的像素（存出來的原尺寸）。
    fn size_slider(&self, ui: &mut Ui, draft: &mut TextDraft, full: Rect) {
        let x = full.left() + 72.0;
        let (y0, y1) = (full.top() + 150.0, full.bottom() - 190.0);
        let track = Rect::from_min_max(pos2(x - 16.0, y0 - 10.0), pos2(x + 16.0, y1 + 10.0));
        let resp = ui
            .interact(
                track,
                egui::Id::unique("size-slider"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
        if (resp.dragged() || resp.clicked())
            && let Some(p) = resp.interact_pointer_pos()
        {
            draft.layer.size = logic::size_from_slider((y1 - p.y) / (y1 - y0));
        }
        let painter = ui.painter();
        painter.add(Shape::convex_polygon(
            vec![
                pos2(x - 6.0, y0),
                pos2(x + 6.0, y0),
                pos2(x + 1.0, y1),
                pos2(x - 1.0, y1),
            ],
            Color32::from_white_alpha(90),
            Stroke::NONE,
        ));
        let t = logic::slider_from_size(draft.layer.size);
        let ky = y1 - t * (y1 - y0);
        painter.circle_filled(pos2(x, ky), 12.0, Color32::WHITE);
        let short = self.preview.size[0].min(self.preview.size[1]) as f32 * self.preview.to_full;
        let px = (draft.layer.size.get() * short).round();
        let g = painter.layout_no_wrap(
            format!("{px}"),
            FontId::proportional(theme::LABEL_LARGE),
            Color32::WHITE,
        );
        let r = Rect::from_min_size(
            pos2(x + 22.0, ky - g.size().y / 2.0 - 5.0),
            g.size() + vec2(14.0, 10.0),
        );
        painter.rect_filled(r, CornerRadius::same(8), chrome::LABEL_BG);
        painter.galley(r.min + vec2(7.0, 5.0), g, Color32::WHITE);
    }

    /// 字型膠囊一排，每顆用自己的字型寫名字。
    fn font_row(&mut self, ui: &mut Ui, draft: &mut TextDraft, full: Rect) {
        let Some(chips) = &self.chips else { return };
        let gap = 10.0;
        let widths: Vec<f32> = chips.iter().map(|c| c.size.x + 36.0).collect();
        let total = widths.iter().sum::<f32>() + gap * (widths.len().saturating_sub(1)) as f32;
        let mut x = full.center().x - total / 2.0;
        let y = full.bottom() - 120.0;
        let mut pick = None;
        for (c, w) in chips.iter().zip(&widths) {
            let rect = Rect::from_min_size(pos2(x, y - 18.0), vec2(*w, 36.0));
            let on = draft.layer.font == c.font;
            let enabled = renderer().fonts().available(c.font);
            let tex = if on { c.dark.clone() } else { c.light.clone() };
            let size = c.size;
            // 手寫體（辰宇落雁 Thin）筆畫只有一兩個像素，放大了還是糊成一團；膠囊上錯開半像素多疊幾次，筆畫變粗才讀得出「手寫」。
            let offsets: &[(f32, f32)] = if c.font == Face::Hand {
                &[(0.0, 0.0), (0.6, 0.0), (-0.6, 0.0), (0.0, 0.6), (0.0, -0.6)]
            } else {
                &[(0.0, 0.0)]
            };
            let resp = chrome::option_pill(
                ui,
                rect,
                ("font", c.font.label()),
                on,
                enabled,
                |p, r, _| {
                    for &(dx, dy) in offsets {
                        preview::paint_texture(
                            p,
                            &tex,
                            Rect::from_center_size(r.center() + vec2(dx, dy), size),
                            Color32::WHITE,
                        );
                    }
                },
            );
            let resp = if enabled {
                resp
            } else {
                resp.on_hover_text("這台電腦沒有這套字型")
            };
            if resp.clicked() {
                pick = Some(c.font);
            }
            x += w + gap;
        }
        if let Some(f) = pick {
            draft.layer.font = f;
            self.focus_text = true;
        }
    }
}

fn with_frames(l: &TextLayer, start: u32, end: u32, n: usize) -> TextLayer {
    let mut out = l.clone();
    out.frames = (start > 0 || (end as usize) < n).then_some(FrameRange { start, end });
    out
}

fn short(s: &str) -> String {
    let one = s.replace('\n', " ");
    let mut out: String = one.chars().take(10).collect();
    if one.chars().count() > 10 {
        out.push('…');
    }
    out
}

fn handle(painter: &Painter, at: Pos2, g: Glyph) {
    painter.circle_filled(at + vec2(0.0, 1.0), 12.0, Color32::from_black_alpha(70));
    painter.circle_filled(at, 11.0, Color32::WHITE);
    chrome::glyph(painter, icons::square(at, 14.0), g, chrome::SURFACE_DARK);
}

/// 樣式鈕：「A」畫成目前的樣式（描邊、底框、純字）。
fn style_button(ui: &mut Ui, rect: Rect, style: TextStyle) -> egui::Response {
    let resp = ui
        .interact(rect, egui::Id::unique("style-button"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("文字樣式：描邊 → 底框 → 純字");
    let painter = ui.painter();
    painter.circle_filled(rect.center(), 20.0, Color32::WHITE);
    let font = FontId::new(20.0, theme::bold());
    match style {
        TextStyle::Outline => {
            for d in [
                vec2(-1.2, 0.0),
                vec2(1.2, 0.0),
                vec2(0.0, -1.2),
                vec2(0.0, 1.2),
            ] {
                painter.text(
                    rect.center() + d,
                    Align2::CENTER_CENTER,
                    "A",
                    font.clone(),
                    chrome::SURFACE_DARK,
                );
            }
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "A",
                font,
                Color32::WHITE,
            );
        }
        TextStyle::Box => {
            painter.rect_filled(
                Rect::from_center_size(rect.center(), vec2(24.0, 24.0)),
                CornerRadius::same(6),
                chrome::SURFACE_DARK,
            );
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "A",
                font,
                Color32::WHITE,
            );
        }
        TextStyle::Plain => {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "A",
                font,
                chrome::SURFACE_DARK,
            );
        }
    }
    resp
}

/// 顏色圓點一排，最後一顆是滴管（下一次點圖取色）。
fn color_row(ui: &mut Ui, draft: &mut TextDraft, full: Rect, focus: &mut bool) {
    let n = COLORS.len() + 1;
    let step = 46.0;
    let x0 = full.center().x - step * (n as f32 - 1.0) / 2.0;
    let y = full.bottom() - 48.0;
    for (i, [r, g, b]) in COLORS.iter().enumerate() {
        let c = pos2(x0 + step * i as f32, y);
        let resp = ui
            .interact(
                Rect::from_center_size(c, vec2(40.0, 40.0)),
                egui::Id::unique(("color", i)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let on = draft.layer.color == Rgba::opaque(*r, *g, *b);
        let painter = ui.painter();
        if on {
            painter.circle_stroke(c, 19.0, Stroke::new(2.5, Color32::WHITE));
        }
        painter.circle(
            c,
            if on { 15.0 } else { 14.0 },
            Color32::from_rgb(*r, *g, *b),
            Stroke::new(2.0, Color32::WHITE),
        );
        if resp.clicked() {
            draft.layer.color = Rgba::opaque(*r, *g, *b);
            draft.picking = false;
            *focus = true;
        }
    }
    let c = pos2(x0 + step * (n - 1) as f32, y);
    let resp = ui
        .interact(
            Rect::from_center_size(c, vec2(40.0, 40.0)),
            egui::Id::unique("dropper"),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("從圖上取色");
    let painter = ui.painter();
    painter.circle(
        c,
        14.0,
        if draft.picking {
            Color32::WHITE
        } else {
            Color32::from_rgb(0x1E, 0x20, 0x26)
        },
        Stroke::new(2.0, Color32::WHITE),
    );
    chrome::glyph(
        painter,
        icons::square(c, 18.0),
        Glyph::Drop,
        if draft.picking {
            chrome::SURFACE_DARK
        } else {
            Color32::WHITE
        },
    );
    if resp.clicked() {
        draft.picking = !draft.picking;
    }
}
