//! 編輯器裡不靠視窗的規則：螢幕與畫布座標換算、文字的拖曳與縮放旋轉、裁切框、要不要問「捨棄修改？」、
//! 每個工具做完要變成哪一筆 `EditOp`。畫面程式只把滑鼠位置丟進來、把結果畫出去。

use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};
use meme_core::edit::{
    Aspect, Crop, EditDoc, EditOp, EditSession, EraseMask, Finite, LayerId, NRect, Point, Speed,
    Stroke, TextLayer,
};
use meme_core::ingest::Added;

/// 文字經過正中間時，離中線幾個螢幕點以內就吸過去。
pub const SNAP_PX: f32 = 8.0;
pub const MIN_TEXT_SIZE: f32 = 0.02;
pub const MAX_TEXT_SIZE: f32 = 0.30;
/// 裁切框最小的邊，以畫布為 1。
pub const MIN_CROP: f32 = 0.05;

/// 畫布在螢幕上的位置：`rect` 是圖顯示的範圍，`px` 是預覽畫布的像素尺寸。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub rect: Rect,
    pub px: [u32; 2],
}

impl View {
    /// 圖等比放進 `stage`，置中。
    pub fn fit(stage: Rect, px: [u32; 2]) -> View {
        let (w, h) = (px[0].max(1) as f32, px[1].max(1) as f32);
        let s = (stage.width() / w).min(stage.height() / h);
        View {
            rect: Rect::from_center_size(stage.center(), vec2(w * s, h * s)),
            px,
        }
    }

    /// 一個畫布像素是幾個螢幕點。
    pub fn scale(&self) -> f32 {
        self.rect.width() / self.px[0].max(1) as f32
    }

    pub fn to_norm(self, p: Pos2) -> [f32; 2] {
        [
            (p.x - self.rect.left()) / self.rect.width(),
            (p.y - self.rect.top()) / self.rect.height(),
        ]
    }

    pub fn to_screen(self, x: f32, y: f32) -> Pos2 {
        pos2(
            self.rect.left() + x * self.rect.width(),
            self.rect.top() + y * self.rect.height(),
        )
    }

    /// 比例座標的方框換成螢幕上的方框。
    pub fn rect_of(&self, r: [f32; 4]) -> Rect {
        Rect::from_min_max(
            self.to_screen(r[0], r[1]),
            self.to_screen(r[0] + r[2], r[1] + r[3]),
        )
    }

    /// 畫布像素座標的方框換成螢幕上的方框。
    pub fn rect_of_px(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        let (pw, ph) = (self.px[0] as f32, self.px[1] as f32);
        self.rect_of([x / pw, y / ph, w / pw, h / ph])
    }
}

/// 一段字在螢幕上的外框：中心、半寬半高、順時針旋轉的弧度。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerBox {
    pub center: Pos2,
    pub half: Vec2,
    pub angle: f32,
}

impl LayerBox {
    /// `laid` 是排版後沒縮放、沒旋轉的字塊大小（畫布像素）；外面多留 `pad` 個螢幕點給控制點。
    pub fn of(view: &View, layer: &TextLayer, laid: [f32; 2], pad: f32) -> LayerBox {
        let s = view.scale() * layer.scale.get();
        LayerBox {
            center: view.to_screen(layer.pos.x.get(), layer.pos.y.get()),
            half: vec2(laid[0] * s / 2.0 + pad, laid[1] * s / 2.0 + pad),
            angle: layer.rotation.get().to_radians(),
        }
    }

    fn rotate(v: Vec2, a: f32) -> Vec2 {
        let (sin, cos) = a.sin_cos();
        vec2(v.x * cos - v.y * sin, v.x * sin + v.y * cos)
    }

    pub fn contains(&self, p: Pos2) -> bool {
        let local = Self::rotate(p - self.center, -self.angle);
        local.x.abs() <= self.half.x && local.y.abs() <= self.half.y
    }

    /// 左上、右上、右下、左下。
    pub fn corners(&self) -> [Pos2; 4] {
        let (hx, hy) = (self.half.x, self.half.y);
        [vec2(-hx, -hy), vec2(hx, -hy), vec2(hx, hy), vec2(-hx, hy)]
            .map(|v| self.center + Self::rotate(v, self.angle))
    }

    /// 左上角的「刪除」圓鈕。
    pub fn delete_handle(&self) -> Pos2 {
        self.corners()[0]
    }

    /// 右下角的「縮放旋轉」圓鈕。
    pub fn transform_handle(&self) -> Pos2 {
        self.corners()[2]
    }
}

/// 字塊座標（左上為原點、沒縮放沒旋轉的畫布像素）上的一點，換成螢幕位置。打字時的游標用。
pub fn local_to_screen(view: &View, layer: &TextLayer, laid: [f32; 2], local: [f32; 2]) -> Pos2 {
    let s = view.scale() * layer.scale.get();
    let v = vec2(local[0] - laid[0] / 2.0, local[1] - laid[1] / 2.0) * s;
    view.to_screen(layer.pos.x.get(), layer.pos.y.get())
        + LayerBox::rotate(v, layer.rotation.get().to_radians())
}

/// 拖文字的哪裡。開始時的值都記下來，結果每一格從起點重新算，不會累積誤差。
#[derive(Debug, Clone, PartialEq)]
pub enum Gesture {
    Move {
        id: LayerId,
        start: TextLayer,
        grab: Pos2,
    },
    Transform {
        id: LayerId,
        start: TextLayer,
        center: Pos2,
        from: Vec2,
    },
}

impl Gesture {
    pub fn id(&self) -> LayerId {
        match self {
            Gesture::Move { id, .. } | Gesture::Transform { id, .. } => *id,
        }
    }

    pub fn start(&self) -> &TextLayer {
        match self {
            Gesture::Move { start, .. } | Gesture::Transform { start, .. } => start,
        }
    }
}

/// 拖動時吸到了哪條中線（畫出藍色對齊線）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Snap {
    pub vertical: bool,
    pub horizontal: bool,
}

fn finite(v: f32, lo: f32, hi: f32) -> Finite {
    Finite::new(v.clamp(lo, hi)).unwrap_or(Finite::ZERO)
}

/// 拖文字本身：跟著滑鼠移動，經過畫布中線時吸住。
pub fn drag_move(start: &TextLayer, grab: Pos2, now: Pos2, view: &View) -> (TextLayer, Snap) {
    let d = now - grab;
    let mut x = start.pos.x.get() + d.x / view.rect.width();
    let mut y = start.pos.y.get() + d.y / view.rect.height();
    let mut snap = Snap::default();
    if ((x - 0.5) * view.rect.width()).abs() <= SNAP_PX {
        x = 0.5;
        snap.vertical = true;
    }
    if ((y - 0.5) * view.rect.height()).abs() <= SNAP_PX {
        y = 0.5;
        snap.horizontal = true;
    }
    let mut out = start.clone();
    out.pos = Point {
        x: finite(x, -0.5, 1.5),
        y: finite(y, -0.5, 1.5),
    };
    (out, snap)
}

/// 角度換成 -180..180。
fn wrap_degrees(d: f32) -> f32 {
    let r = (d + 180.0).rem_euclid(360.0) - 180.0;
    if r <= -180.0 { r + 360.0 } else { r }
}

/// 拖右下角圓鈕：離中心的距離比決定縮放、角度差決定旋轉。
pub fn drag_transform(start: &TextLayer, center: Pos2, from: Vec2, now: Pos2) -> TextLayer {
    let to = now - center;
    let mut out = start.clone();
    if from.length() > 1.0 && to.length() > 1.0 {
        let scale = start.scale.get() * to.length() / from.length();
        out.scale = finite(scale, 0.1, 10.0);
        let turn = (to.y.atan2(to.x) - from.y.atan2(from.x)).to_degrees();
        out.rotation = finite(wrap_degrees(start.rotation.get() + turn), -180.0, 180.0);
    }
    out
}

/// 滑鼠滾輪縮放（往上放大）。
pub fn wheel_scale(layer: &TextLayer, scroll_y: f32) -> TextLayer {
    let mut out = layer.clone();
    out.scale = finite(layer.scale.get() * (scroll_y * 0.002).exp(), 0.1, 10.0);
    out
}

/// 拖到底部垃圾桶上了沒。
pub fn over_trash(p: Pos2, trash: Pos2, radius: f32) -> bool {
    p.distance(trash) <= radius
}

/// 一段字的大小（滑桿）：0 在最下面、1 在最上面。
pub fn size_from_slider(t: f32) -> Finite {
    finite(
        MIN_TEXT_SIZE + t.clamp(0.0, 1.0) * (MAX_TEXT_SIZE - MIN_TEXT_SIZE),
        MIN_TEXT_SIZE,
        MAX_TEXT_SIZE,
    )
}

pub fn slider_from_size(size: Finite) -> f32 {
    ((size.get() - MIN_TEXT_SIZE) / (MAX_TEXT_SIZE - MIN_TEXT_SIZE)).clamp(0.0, 1.0)
}

/// 打字中的一段字：新的，或正在改的那段（`editing` 是改之前的樣子）。
#[derive(Debug, Clone, PartialEq)]
pub struct TextDraft {
    pub layer: TextLayer,
    pub editing: Option<TextLayer>,
    /// 下一次點圖是取色（滴管）。
    pub picking: bool,
}

impl TextDraft {
    /// 新的一段字放在 `at`（點到的位置），沒給就放正中間。
    pub fn new(session: &EditSession, at: Option<[f32; 2]>) -> TextDraft {
        let mut layer = TextLayer::new(session.next_layer_id(), "");
        if let Some([x, y]) = at {
            layer.pos = Point {
                x: finite(x, 0.0, 1.0),
                y: finite(y, 0.0, 1.0),
            };
        }
        TextDraft {
            layer,
            editing: None,
            picking: false,
        }
    }

    pub fn edit(layer: TextLayer) -> TextDraft {
        TextDraft {
            editing: Some(layer.clone()),
            layer,
            picking: false,
        }
    }

    /// 按「完成」要記下哪一筆：新字有內容才加；改字時刪光就是刪掉這段，沒改就什麼都不記。
    pub fn finish(&self) -> Option<EditOp> {
        let empty = self.layer.text.trim().is_empty();
        match &self.editing {
            None if empty => None,
            None => Some(EditOp::AddText(self.layer.clone())),
            Some(old) if empty => Some(EditOp::RemoveText { id: old.id }),
            Some(old) if *old == self.layer => None,
            Some(_) => Some(EditOp::UpdateText(self.layer.clone())),
        }
    }
}

/// 拖完、改完一段已經在畫面上的字：有變才記一筆。
pub fn update_op(before: &TextLayer, after: &TextLayer) -> Option<EditOp> {
    (before != after).then(|| EditOp::UpdateText(after.clone()))
}

/// 「複製一份」：同樣的字，往右下偏一點，放在最上層。
pub fn duplicate_op(session: &EditSession, layer: &TextLayer) -> EditOp {
    let mut copy = layer.clone();
    copy.id = session.next_layer_id();
    copy.pos = Point {
        x: finite(layer.pos.x.get() + 0.04, -0.5, 1.5),
        y: finite(layer.pos.y.get() + 0.04, -0.5, 1.5),
    };
    EditOp::AddText(copy)
}

/// 比例座標的方框 `[x, y, w, h]`。
pub type Frac = [f32; 4];

pub fn frac_of(r: NRect) -> Frac {
    [r.x.get(), r.y.get(), r.w.get(), r.h.get()]
}

pub fn nrect_of(r: Frac) -> NRect {
    let x = r[0].clamp(0.0, 1.0);
    let y = r[1].clamp(0.0, 1.0);
    NRect {
        x: finite(x, 0.0, 1.0),
        y: finite(y, 0.0, 1.0),
        w: finite(r[2].min(1.0 - x), MIN_CROP.min(1.0 - x), 1.0),
        h: finite(r[3].min(1.0 - y), MIN_CROP.min(1.0 - y), 1.0),
    }
}

/// 在 `img` 像素大小的畫布裡，放一個比例 `ratio`（寬:高）、能放到最大且置中的框；沒有比例就是整張。
pub fn fit_aspect(img: [u32; 2], ratio: Option<(u32, u32)>) -> Frac {
    let Some((rw, rh)) = ratio else {
        return [0.0, 0.0, 1.0, 1.0];
    };
    let (iw, ih) = (img[0].max(1) as f32, img[1].max(1) as f32);
    let want = rw as f32 / rh as f32;
    let (w, h) = if iw / ih > want {
        (ih * want / iw, 1.0)
    } else {
        (1.0, iw / want / ih)
    };
    [(1.0 - w) / 2.0, (1.0 - h) / 2.0, w, h]
}

/// 裁切框的哪裡被拖。角：0 左上、1 右上、2 右下、3 左下。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropGrip {
    Corner(u8),
    Left,
    Right,
    Top,
    Bottom,
    Inside,
}

/// 拖裁切框：`d` 是比例座標的位移。有比例時角固定在對角、照比例長大；整個框不出畫布、邊不小於 [`MIN_CROP`]。
pub fn drag_crop(
    start: Frac,
    grip: CropGrip,
    d: [f32; 2],
    img: [u32; 2],
    ratio: Option<(u32, u32)>,
) -> Frac {
    let [x, y, w, h] = start;
    let (x1, y1) = (x + w, y + h);
    if grip == CropGrip::Inside {
        let nx = (x + d[0]).clamp(0.0, 1.0 - w);
        let ny = (y + d[1]).clamp(0.0, 1.0 - h);
        return [nx, ny, w, h];
    }
    // 拖到的那條邊（或角的兩條邊）移動，其他不動。
    let (mut l, mut t, mut r, mut b) = (x, y, x1, y1);
    let moves = |g: CropGrip| -> (bool, bool, bool, bool) {
        match g {
            CropGrip::Corner(0) => (true, true, false, false),
            CropGrip::Corner(1) => (false, true, true, false),
            CropGrip::Corner(2) => (false, false, true, true),
            CropGrip::Corner(_) => (true, false, false, true),
            CropGrip::Left => (true, false, false, false),
            CropGrip::Right => (false, false, true, false),
            CropGrip::Top => (false, true, false, false),
            CropGrip::Bottom => (false, false, false, true),
            CropGrip::Inside => (false, false, false, false),
        }
    };
    let (ml, mt, mr, mb) = moves(grip);
    if ml {
        l = (x + d[0]).clamp(0.0, r - MIN_CROP);
    }
    if mr {
        r = (x1 + d[0]).clamp(l + MIN_CROP, 1.0);
    }
    if mt {
        t = (y + d[1]).clamp(0.0, b - MIN_CROP);
    }
    if mb {
        b = (y1 + d[1]).clamp(t + MIN_CROP, 1.0);
    }
    let Some((rw, rh)) = ratio else {
        return [l, t, r - l, b - t];
    };
    // 比例鎖住：以寬為準算高（只拖上下邊時以高為準），超出畫布就兩邊一起縮回來。
    let (iw, ih) = (img[0].max(1) as f32, img[1].max(1) as f32);
    let k = (rw as f32 / rh as f32) * ih / iw; // 比例座標下的 寬/高
    let only_vertical = !ml && !mr;
    let (mut nw, mut nh) = if only_vertical {
        ((b - t) * k, b - t)
    } else {
        (r - l, (r - l) / k)
    };
    let anchor_x = if ml { x1 } else { x };
    let anchor_y = if mt { y1 } else { y };
    let room_x = if ml { anchor_x } else { 1.0 - anchor_x };
    let room_y = if mt { anchor_y } else { 1.0 - anchor_y };
    let fit = (room_x / nw).min(room_y / nh).min(1.0);
    nw *= fit;
    nh *= fit;
    if nw < MIN_CROP || nh < MIN_CROP {
        return start;
    }
    let nl = if ml { anchor_x - nw } else { anchor_x };
    let nt = if mt { anchor_y - nh } else { anchor_y };
    [nl, nt, nw, nh]
}

/// 裁切畫面的暫存：按「完成」才變成一筆 `Crop`。`img` 是轉過 90° 之後的畫布像素大小。
#[derive(Debug, Clone, PartialEq)]
pub struct CropDraft {
    pub crop: Crop,
    pub img: [u32; 2],
    /// 打開裁切時（還沒轉）的畫布大小。
    pub base: [u32; 2],
}

impl CropDraft {
    pub fn new(base: [u32; 2]) -> CropDraft {
        CropDraft {
            crop: Crop::identity(),
            img: base,
            base,
        }
    }

    pub fn rect(&self) -> Frac {
        frac_of(self.crop.rect)
    }

    pub fn set_rect(&mut self, r: Frac) {
        self.crop.rect = nrect_of(r);
    }

    pub fn set_aspect(&mut self, aspect: Aspect) {
        self.crop.aspect = aspect;
        self.set_rect(fit_aspect(self.img, aspect.ratio()));
    }

    /// 往左轉 90°（逆時針）：等於順時針轉三次。畫布長寬互換，框照比例重放。
    pub fn rotate_left(&mut self) {
        self.crop.quarter_turns = (self.crop.quarter_turns + 3) % 4;
        self.img = if self.crop.quarter_turns % 2 == 1 {
            [self.base[1], self.base[0]]
        } else {
            self.base
        };
        let aspect = self.crop.aspect;
        self.set_aspect(aspect);
    }

    pub fn flip_h(&mut self) {
        self.crop.flip_h = !self.crop.flip_h;
    }

    pub fn flip_v(&mut self) {
        self.crop.flip_v = !self.crop.flip_v;
    }

    pub fn set_angle(&mut self, degrees: f32) {
        self.crop.angle = finite(degrees, -45.0, 45.0);
    }

    pub fn reset(&mut self) {
        *self = CropDraft::new(self.base);
    }

    pub fn drag(&mut self, start: Frac, grip: CropGrip, d: [f32; 2]) {
        let r = drag_crop(start, grip, d, self.img, self.crop.aspect.ratio());
        self.set_rect(r);
    }

    /// 什麼都沒改就不記。
    pub fn finish(&self) -> Option<EditOp> {
        let mut plain = self.crop.clone();
        plain.aspect = Aspect::Original;
        (plain != Crop::identity()).then(|| EditOp::Crop(self.crop.clone()))
    }
}

/// 去字畫面：自動找到的字框（選了沒）與筆刷畫的筆畫。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EraseDraft {
    pub brush: bool,
    pub boxes: Vec<(Frac, bool)>,
    pub strokes: Vec<Stroke>,
    /// 筆刷半徑，以畫布短邊為 1。
    pub radius: f32,
}

impl EraseDraft {
    pub fn new(boxes: Vec<Frac>) -> EraseDraft {
        EraseDraft {
            brush: boxes.is_empty(),
            boxes: boxes.into_iter().map(|b| (b, false)).collect(),
            strokes: Vec::new(),
            radius: 0.03,
        }
    }

    /// 點到哪個框就切換它；回傳有沒有點到。
    pub fn toggle_at(&mut self, p: [f32; 2]) -> bool {
        let hit = self.boxes.iter_mut().rev().find(|(r, _)| {
            p[0] >= r[0] && p[0] <= r[0] + r[2] && p[1] >= r[1] && p[1] <= r[1] + r[3]
        });
        match hit {
            Some((_, on)) => {
                *on = !*on;
                true
            }
            None => false,
        }
    }

    pub fn selected(&self) -> usize {
        self.boxes.iter().filter(|(_, on)| *on).count()
    }

    pub fn begin_stroke(&mut self, p: [f32; 2]) {
        self.strokes.push(Stroke {
            radius: finite(self.radius, 0.001, 0.5),
            points: vec![point(p)],
        });
    }

    pub fn extend_stroke(&mut self, p: [f32; 2]) {
        if let Some(s) = self.strokes.last_mut() {
            s.points.push(point(p));
        }
    }

    /// 選了的框加上筆畫；兩樣都沒有就沒東西可去。
    pub fn mask(&self) -> Option<EraseMask> {
        let rects: Vec<NRect> = self
            .boxes
            .iter()
            .filter(|(_, on)| *on)
            .map(|(r, _)| nrect_of(*r))
            .collect();
        let strokes: Vec<Stroke> = self
            .strokes
            .iter()
            .filter(|s| !s.points.is_empty())
            .cloned()
            .collect();
        (!rects.is_empty() || !strokes.is_empty()).then_some(EraseMask { rects, strokes })
    }

    /// 去掉的範圍的外框，「在這裡打新的字」放在它的中心。
    pub fn bounds(&self) -> Option<Frac> {
        let mut pts: Vec<[f32; 2]> = Vec::new();
        for (r, on) in &self.boxes {
            if *on {
                pts.push([r[0], r[1]]);
                pts.push([r[0] + r[2], r[1] + r[3]]);
            }
        }
        for s in &self.strokes {
            pts.extend(s.points.iter().map(|p| [p.x.get(), p.y.get()]));
        }
        let first = pts.first()?;
        let mut b = [first[0], first[1], first[0], first[1]];
        for p in &pts {
            b = [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ];
        }
        Some([b[0], b[1], b[2] - b[0], b[3] - b[1]])
    }
}

fn point(p: [f32; 2]) -> Point {
    Point {
        x: finite(p[0], -0.5, 1.5),
        y: finite(p[1], -0.5, 1.5),
    }
}

/// OCR 的字框（原圖像素）換成比例座標，四邊各多留字高的 25%（OCR 框的是字身，梗圖字的描邊、陰影在框外）。
pub fn ocr_box(x: f32, y: f32, w: f32, h: f32, img: [u32; 2]) -> Frac {
    let (iw, ih) = (img[0].max(1) as f32, img[1].max(1) as f32);
    let pad = 0.25 * h;
    let l = ((x - pad) / iw).max(0.0);
    let t = ((y - pad) / ih).max(0.0);
    let r = ((x + w + pad) / iw).min(1.0);
    let b = ((y + h + pad) / ih).min(1.0);
    [l, t, (r - l).max(0.001), (b - t).max(0.001)]
}

/// 速度鈕：1× → 1.5× → 2× → 0.5× → 1×。
pub fn next_speed(s: Speed) -> Speed {
    match s {
        Speed::Normal => Speed::OneAndHalf,
        Speed::OneAndHalf => Speed::Double,
        Speed::Double => Speed::Half,
        Speed::Half => Speed::Normal,
    }
}

pub fn speed_label(s: Speed) -> &'static str {
    match s {
        Speed::Half => "0.5×",
        Speed::Normal => "1×",
        Speed::OneAndHalf => "1.5×",
        Speed::Double => "2×",
    }
}

/// GIF 預覽的播放頭。延遲是百分之一秒，跟瀏覽器一樣把 0、1 當成 10。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Playback {
    pub frame: usize,
    pub playing: bool,
    /// 目前這格已經播了幾秒。
    pub into: f32,
}

impl Default for Playback {
    fn default() -> Playback {
        Playback {
            frame: 0,
            playing: true,
            into: 0.0,
        }
    }
}

pub fn shown_delay(delay_cs: u16) -> f32 {
    let cs = if delay_cs < 2 { 10 } else { delay_cs };
    f32::from(cs) / 100.0
}

impl Playback {
    /// 往前播 `dt` 秒。`delays` 已經套過速度。回傳下一次要重畫的秒數。
    pub fn advance(&mut self, dt: f32, delays: &[u16]) -> f32 {
        if delays.len() < 2 {
            self.frame = 0;
            return f32::INFINITY;
        }
        self.frame = self.frame.min(delays.len() - 1);
        if !self.playing {
            return f32::INFINITY;
        }
        self.into += dt;
        loop {
            let d = shown_delay(delays[self.frame]);
            if self.into < d {
                return d - self.into;
            }
            self.into -= d;
            self.frame = (self.frame + 1) % delays.len();
        }
    }

    /// 跳到第 `frame` 格並停下（拖播放線）。
    pub fn seek(&mut self, frame: usize) {
        self.frame = frame;
        self.into = 0.0;
        self.playing = false;
    }
}

/// 整段的秒數與目前在第幾秒。
pub fn timeline(delays: &[u16], frame: usize) -> (f32, f32) {
    let total = delays.iter().map(|d| shown_delay(*d)).sum();
    let now = delays.iter().take(frame).map(|d| shown_delay(*d)).sum();
    (now, total)
}

/// 「要捨棄這次的修改嗎？」的那句說明；跟打開時一樣就回 `None`（直接關，不問）。
pub fn discard_prompt(session: &EditSession, opened: &EditDoc) -> Option<String> {
    let now = session.doc();
    if now == *opened {
        return None;
    }
    let s = session.summary();
    let mut parts = Vec::new();
    if opened.base() != now.base() {
        parts.push("排了拼圖".to_string());
    }
    if s.texts > 0 {
        parts.push(format!("加了 {} 段字", s.texts));
    }
    if s.erases > 0 {
        parts.push(format!("去掉 {} 處原本的字", s.erases));
    }
    if s.crops > 0 {
        parts.push("裁切過".to_string());
    }
    if s.speed_changed {
        parts.push("改了速度".to_string());
    }
    if parts.is_empty() {
        parts.push("改過".to_string());
    }
    Some(format!(
        "{}，還沒另存。原圖本來就不會被改。",
        parts.join("、")
    ))
}

/// 另存之後給 snackbar 的話。
pub fn saved_message(added: &Added, copied: bool) -> String {
    let tail = if copied {
        "，也複製好了，到聊天視窗按 Ctrl+V 貼上"
    } else {
        ""
    };
    match added {
        Added::New(_) => format!("另存成新的一張了{tail}"),
        Added::Duplicate(_) => format!("庫裡已經有一模一樣的圖，幫你選到它{tail}"),
        Added::NearDuplicate { .. } => {
            format!("另存好了；庫裡有一張很像的，可以在圖牆比對{tail}")
        }
    }
}

/// 另存畫面預設的備註：寫明從哪張改的。
pub fn default_note(title: &str) -> String {
    format!("從「{title}」改的")
}

#[cfg(test)]
mod tests {
    use meme_core::edit::{Base, Collage, Layout, TextStyle};
    use meme_core::model::MemeId;

    use super::*;

    fn meme(n: u128) -> MemeId {
        MemeId::from_parts(1_765_000_000_000, n)
    }

    fn view() -> View {
        View {
            rect: Rect::from_min_size(pos2(100.0, 50.0), vec2(800.0, 400.0)),
            px: [1600, 800],
        }
    }

    fn layer() -> TextLayer {
        TextLayer::new(LayerId(0), "下班")
    }

    #[test]
    fn view_maps_screen_and_canvas_both_ways() {
        let stage = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 1000.0));
        let v = View::fit(stage, [1600, 800]);
        assert_eq!(
            v.rect,
            Rect::from_min_max(pos2(0.0, 250.0), pos2(1000.0, 750.0))
        );
        assert_eq!(v.scale(), 1000.0 / 1600.0);
        let p = v.to_screen(0.25, 0.5);
        assert_eq!(p, pos2(250.0, 500.0));
        assert_eq!(v.to_norm(p), [0.25, 0.5]);
    }

    #[test]
    fn dragging_text_follows_the_mouse_and_snaps_to_the_middle() {
        let v = view();
        let mut start = layer();
        start.pos = Point::new(0.2, 0.2).unwrap();
        let grab = v.to_screen(0.2, 0.2);
        let (moved, snap) = drag_move(&start, grab, grab + vec2(80.0, 40.0), &v);
        assert_eq!(moved.pos, Point::new(0.3, 0.3).unwrap());
        assert_eq!(snap, Snap::default());

        let near_middle = v.to_screen(0.5, 0.5) + vec2(5.0, -7.0);
        let (snapped, snap) = drag_move(&start, grab, near_middle, &v);
        assert_eq!(
            snapped.pos,
            Point::new(0.5, 0.5).unwrap(),
            "8 點以內吸到中線"
        );
        assert!(snap.vertical && snap.horizontal);
        let (free, snap) = drag_move(&start, grab, v.to_screen(0.5, 0.5) + vec2(12.0, 0.0), &v);
        assert!(!snap.vertical, "超過 8 點就不吸");
        assert!((free.pos.x.get() - (0.5 + 12.0 / 800.0)).abs() < 1e-5);

        let (far, _) = drag_move(&start, grab, grab + vec2(5000.0, 5000.0), &v);
        assert_eq!(
            far.pos,
            Point::new(1.5, 1.5).unwrap(),
            "拖到畫布外很遠也只到 EditDoc 收得下的邊界"
        );
    }

    #[test]
    fn the_corner_handle_scales_and_rotates_together() {
        let start = layer();
        let center = pos2(0.0, 0.0);
        let out = drag_transform(&start, center, vec2(100.0, 0.0), pos2(0.0, 200.0));
        assert!((out.scale.get() - 2.0).abs() < 1e-5, "距離兩倍就放大兩倍");
        assert!(
            (out.rotation.get() - 90.0).abs() < 1e-3,
            "往下轉四分之一圈是順時針 90°"
        );
        let back = drag_transform(&out, center, vec2(0.0, 200.0), pos2(-100.0, 0.0));
        assert!((back.scale.get() - 1.0).abs() < 1e-5);
        assert!((back.rotation.get() - 180.0).abs() < 1e-3);
        let tiny = drag_transform(&start, center, vec2(100.0, 0.0), pos2(1.5, 0.0));
        assert_eq!(tiny.scale.get(), 0.1, "縮到最小就停");
        assert!(
            meme_core::edit::EditDoc::new(
                Base::Single { meme: meme(1) },
                vec![EditOp::AddText(back)]
            )
            .is_ok()
        );
    }

    #[test]
    fn the_wheel_scales_and_the_box_hit_test_follows_rotation() {
        let bigger = wheel_scale(&layer(), 120.0);
        assert!(bigger.scale.get() > 1.0);
        assert!(wheel_scale(&layer(), -120.0).scale.get() < 1.0);

        let v = view();
        let mut l = layer();
        l.pos = Point::new(0.5, 0.5).unwrap();
        l.rotation = Finite::new(90.0).unwrap();
        let b = LayerBox::of(&v, &l, [400.0, 100.0], 0.0);
        let c = v.to_screen(0.5, 0.5);
        assert!(b.contains(c + vec2(0.0, 100.0)), "轉 90° 之後長邊是直的");
        assert!(!b.contains(c + vec2(100.0, 0.0)));
        let br = b.transform_handle();
        assert!(
            (br - (c + vec2(-25.0, 100.0))).length() < 1e-3,
            "右下角跟著轉"
        );
        let caret = local_to_screen(&v, &l, [400.0, 100.0], [400.0, 100.0]);
        assert!(
            (caret - br).length() < 1e-3,
            "字塊右下角跟外框右下角是同一點"
        );
    }

    #[test]
    fn typing_finishes_into_the_right_op() {
        let mut session = EditSession::new(Base::Single { meme: meme(1) }).unwrap();
        let mut d = TextDraft::new(&session, Some([0.3, 0.8]));
        assert_eq!(d.finish(), None, "沒打字就按完成：什麼都不加");
        d.layer.text = "我已經下班了".into();
        let Some(EditOp::AddText(added)) = d.finish() else {
            panic!("新的一段字");
        };
        assert_eq!(
            added.pos,
            Point::new(0.3, 0.8).unwrap(),
            "字放在點下去的地方"
        );
        session.push(EditOp::AddText(added.clone())).unwrap();

        let mut e = TextDraft::edit(added.clone());
        assert_eq!(e.finish(), None, "打開來沒改：不記");
        e.layer.style = TextStyle::Box;
        assert_eq!(e.finish(), Some(EditOp::UpdateText(e.layer.clone())));
        e.layer.text = "  ".into();
        assert_eq!(
            e.finish(),
            Some(EditOp::RemoveText { id: added.id }),
            "刪光就是刪掉"
        );

        let next = TextDraft::new(&session, None);
        assert_ne!(next.layer.id, added.id, "新字的 id 不撞");
        assert!(session.push(duplicate_op(&session, &added)).is_ok());
        assert_eq!(session.layers().len(), 2);
    }

    #[test]
    fn aspect_presets_fit_the_biggest_centered_box() {
        assert_eq!(fit_aspect([1600, 900], None), [0.0, 0.0, 1.0, 1.0]);
        let sq = fit_aspect([1600, 900], Some((1, 1)));
        assert!(
            (sq[2] * 1600.0 - 900.0).abs() < 0.5 && sq[3] == 1.0,
            "橫圖的 1:1 是高滿版"
        );
        assert!((sq[0] - (1.0 - sq[2]) / 2.0).abs() < 1e-6, "置中");
        let story = fit_aspect([1000, 1000], Some((9, 16)));
        assert!((story[2] * 1000.0 / (story[3] * 1000.0) - 9.0 / 16.0).abs() < 1e-4);
    }

    #[test]
    fn crop_corners_keep_the_ratio_and_stay_inside() {
        let img = [1000, 1000];
        let start = [0.25, 0.25, 0.5, 0.5];
        let free = drag_crop(start, CropGrip::Corner(2), [0.1, 0.3], img, None);
        let want = [0.25, 0.25, 0.6, 0.75];
        assert!(
            free.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6),
            "自由比例：右緣跟著拖，下緣撞到畫布就停：{free:?}"
        );
        let sq = drag_crop(start, CropGrip::Corner(2), [0.1, 0.3], img, Some((1, 1)));
        assert!((sq[2] - sq[3]).abs() < 1e-6, "1:1 鎖住：寬高一樣");
        assert_eq!([sq[0], sq[1]], [0.25, 0.25], "左上角不動");
        let huge = drag_crop(start, CropGrip::Corner(2), [2.0, 2.0], img, Some((1, 1)));
        assert!(
            huge[0] + huge[2] <= 1.0 + 1e-6 && huge[1] + huge[3] <= 1.0 + 1e-6,
            "不出畫布"
        );
        let tl = drag_crop(start, CropGrip::Corner(0), [-0.1, -0.1], img, Some((1, 1)));
        assert!(
            (tl[0] + tl[2] - 0.75).abs() < 1e-6 && (tl[1] + tl[3] - 0.75).abs() < 1e-6,
            "拖左上角時右下角不動"
        );
        let moved = drag_crop(start, CropGrip::Inside, [0.9, -0.9], img, None);
        assert_eq!(moved, [0.5, 0.0, 0.5, 0.5], "整個框拖動時撞到邊就停");
        let thin = drag_crop(start, CropGrip::Right, [-0.9, 0.0], img, None);
        assert!((thin[2] - MIN_CROP).abs() < 1e-6, "邊不會小於最小值");
    }

    #[test]
    fn crop_draft_rotates_and_only_records_real_changes() {
        let mut d = CropDraft::new([1600, 900]);
        assert_eq!(d.finish(), None, "沒改就不記");
        d.set_aspect(Aspect::Original);
        assert_eq!(d.finish(), None, "只按了「原圖」也不算改");
        d.set_aspect(Aspect::Portrait4x5);
        d.rotate_left();
        assert_eq!(d.img, [900, 1600], "轉 90° 長寬互換");
        assert_eq!(d.crop.quarter_turns, 3, "往左轉一次＝順時針三次");
        let r = d.rect();
        assert!(
            (r[2] * 900.0 / (r[3] * 1600.0) - 0.8).abs() < 1e-3,
            "比例照舊"
        );
        let Some(EditOp::Crop(c)) = d.finish() else {
            panic!("轉過就要記")
        };
        let mut session = EditSession::new(Base::Single { meme: meme(1) }).unwrap();
        session.push(EditOp::Crop(c)).expect("EditDoc 收得下");
        d.reset();
        assert_eq!(d.finish(), None);
    }

    #[test]
    fn erase_draft_toggles_boxes_and_builds_a_mask() {
        let mut d = EraseDraft::new(vec![[0.1, 0.1, 0.5, 0.1], [0.2, 0.8, 0.4, 0.1]]);
        assert!(!d.brush, "找到字就先用自動找字");
        assert_eq!(d.mask(), None, "什麼都沒選");
        assert!(d.toggle_at([0.3, 0.15]));
        assert!(!d.toggle_at([0.9, 0.5]), "點空白不算");
        assert_eq!(d.selected(), 1);
        d.begin_stroke([0.1, 0.5]);
        d.extend_stroke([0.2, 0.5]);
        let m = d.mask().unwrap();
        assert_eq!((m.rects.len(), m.strokes.len()), (1, 1));
        assert_eq!(m.strokes[0].points.len(), 2);
        let b = d.bounds().unwrap();
        assert!((b[0] - 0.1).abs() < 1e-6 && (b[3] - 0.4).abs() < 1e-6);
        assert!(EraseDraft::new(vec![]).brush, "沒找到字就直接用筆刷");
        let mut session = EditSession::new(Base::Single { meme: meme(1) }).unwrap();
        session.push(EditOp::Erase(m)).expect("EditDoc 收得下");
    }

    #[test]
    fn ocr_boxes_are_padded_and_clamped() {
        let b = ocr_box(10.0, 20.0, 100.0, 40.0, [200, 100]);
        assert!(
            b[0].abs() < 1e-6 && (b[1] - 0.1).abs() < 1e-6,
            "四邊多留字高的 25%：{b:?}"
        );
        let edge = ocr_box(0.0, 0.0, 200.0, 100.0, [200, 100]);
        assert_eq!(edge, [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn playback_steps_by_each_frames_delay() {
        let delays = [10, 20, 1];
        let mut p = Playback::default();
        p.advance(0.05, &delays);
        assert_eq!(p.frame, 0);
        p.advance(0.06, &delays);
        assert_eq!(p.frame, 1, "第一格 0.1 秒");
        p.advance(0.2, &delays);
        assert_eq!(p.frame, 2);
        p.advance(0.1, &delays);
        assert_eq!(p.frame, 0, "延遲 1 照瀏覽器當成 0.1 秒，播完回頭");
        p.seek(2);
        p.advance(5.0, &delays);
        assert_eq!(p.frame, 2, "拖播放線之後停住");
        assert_eq!(timeline(&delays, 2), (0.3, 0.4));
        let mut still = Playback::default();
        assert_eq!(still.advance(1.0, &[0]), f32::INFINITY, "靜態圖不重畫");
        assert_eq!(next_speed(Speed::Normal), Speed::OneAndHalf);
        assert_eq!(next_speed(Speed::Half), Speed::Normal);
    }

    #[test]
    fn discard_asks_only_when_something_changed() {
        let base = Base::Single { meme: meme(1) };
        let mut session = EditSession::new(base.clone()).unwrap();
        let opened = session.doc();
        assert_eq!(discard_prompt(&session, &opened), None, "沒改過：直接關");
        session.push(EditOp::AddText(layer())).unwrap();
        session
            .push(EditOp::Erase(EraseMask {
                rects: vec![NRect::new(0.0, 0.0, 0.5, 0.2).unwrap()],
                strokes: vec![],
            }))
            .unwrap();
        assert_eq!(
            discard_prompt(&session, &opened).as_deref(),
            Some("加了 1 段字、去掉 1 處原本的字，還沒另存。原圖本來就不會被改。")
        );
        session.undo();
        session.undo();
        assert_eq!(discard_prompt(&session, &opened), None, "復原到底等於沒改");

        session
            .set_base(Base::Collage(Collage::new(
                Layout::Stack2,
                &[meme(1), meme(2)],
            )))
            .unwrap();
        assert_eq!(
            discard_prompt(&session, &opened).as_deref(),
            Some("排了拼圖，還沒另存。原圖本來就不會被改。")
        );

        let resumed =
            EditSession::resume(EditDoc::new(base, vec![EditOp::AddText(layer())]).unwrap());
        assert_eq!(
            discard_prompt(&resumed, &resumed.doc()),
            None,
            "重開改過的版本、沒再改：不問"
        );
    }

    #[test]
    fn saved_messages_differ_per_outcome() {
        let new = saved_message(&Added::New(meme(1)), false);
        let dup = saved_message(&Added::Duplicate(meme(1)), false);
        let near = saved_message(
            &Added::NearDuplicate {
                id: meme(1),
                existing: meme(2),
                distance: 3,
            },
            true,
        );
        assert!(new.contains("新的一張") && dup.contains("一模一樣") && near.contains("很像"));
        assert!(near.contains("Ctrl+V") && !new.contains("Ctrl+V"));
        assert_eq!(size_from_slider(0.0).get(), MIN_TEXT_SIZE);
        assert!((slider_from_size(size_from_slider(0.4)) - 0.4).abs() < 1e-5);
    }
}
