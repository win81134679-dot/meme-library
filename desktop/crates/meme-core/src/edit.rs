//! 編輯文件：一張底圖加一串操作。正本說明在 `docs\資料形狀.md`〈編輯文件〉。
//!
//! 復原／重做是 [`EditSession`] 在 `ops` 上的游標，不另存快照；另存時存的是游標之前的那段（[`EditSession::doc`]）。
//! 畫法分兩層：`Crop`、`Erase` 依序改底圖的像素，文字是最後疊在上面的圖層（像 IG：裁切不會切到字）。

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::model::MemeId;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("數值不是有限的浮點數")]
    NotFinite,
    #[error("{field} 超出範圍：{value}")]
    OutOfRange { field: &'static str, value: String },
    #[error("文字圖層 {0} 已經存在")]
    DuplicateLayer(LayerId),
    #[error("沒有文字圖層 {0}")]
    UnknownLayer(LayerId),
    #[error("拼圖的版型 {layout:?} 要 {expected} 格，給了 {got} 格")]
    CellCount {
        layout: Layout,
        expected: usize,
        got: usize,
    },
    #[error("拼圖至少要有一格放圖")]
    EmptyCollage,
    #[error("去字的範圍是空的")]
    EmptyMask,
    #[error("顏色要是 #rrggbb 或 #rrggbbaa：{0}")]
    Color(String),
}

fn out_of_range(field: &'static str, value: impl fmt::Display) -> EditError {
    EditError::OutOfRange {
        field,
        value: value.to_string(),
    }
}

/// 有限的 f32（不是 NaN、不是無限大）。排除 NaN 之後 `==` 才是等價關係，所以 `EditDoc` 能是 `Eq`，
/// `MemeFacts`、`Change` 也就保住原本的 `Eq`。JSON 讀進來時就擋下壞值。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default, Serialize, Deserialize)]
#[serde(try_from = "f32", into = "f32")]
pub struct Finite(f32);

impl Eq for Finite {}

impl Finite {
    pub const ZERO: Finite = Finite(0.0);
    pub const ONE: Finite = Finite(1.0);

    pub fn new(v: f32) -> Result<Finite, EditError> {
        if v.is_finite() {
            Ok(Finite(v))
        } else {
            Err(EditError::NotFinite)
        }
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

impl TryFrom<f32> for Finite {
    type Error = EditError;
    fn try_from(v: f32) -> Result<Self, Self::Error> {
        Finite::new(v)
    }
}

impl From<Finite> for f32 {
    fn from(v: Finite) -> f32 {
        v.0
    }
}

fn check(field: &'static str, v: Finite, lo: f32, hi: f32) -> Result<(), EditError> {
    if (lo..=hi).contains(&v.0) {
        Ok(())
    } else {
        Err(out_of_range(field, v.0))
    }
}

/// 畫布上的一點，以畫布寬、高為 1 的比例座標。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: Finite,
    pub y: Finite,
}

impl Point {
    pub fn new(x: f32, y: f32) -> Result<Point, EditError> {
        Ok(Point {
            x: Finite::new(x)?,
            y: Finite::new(y)?,
        })
    }
}

/// 比例座標的方框：`x`、`y` 是左上角，全部以當時畫布的寬、高為 1。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NRect {
    pub x: Finite,
    pub y: Finite,
    pub w: Finite,
    pub h: Finite,
}

impl NRect {
    pub const FULL: NRect = NRect {
        x: Finite::ZERO,
        y: Finite::ZERO,
        w: Finite::ONE,
        h: Finite::ONE,
    };

    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Result<NRect, EditError> {
        Ok(NRect {
            x: Finite::new(x)?,
            y: Finite::new(y)?,
            w: Finite::new(w)?,
            h: Finite::new(h)?,
        })
    }

    fn validate(&self, field: &'static str) -> Result<(), EditError> {
        const EPS: f32 = 1e-4;
        let (x, y, w, h) = (self.x.0, self.y.0, self.w.0, self.h.0);
        let ok =
            x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0 && x + w <= 1.0 + EPS && y + h <= 1.0 + EPS;
        if ok {
            Ok(())
        } else {
            Err(out_of_range(field, format!("{x},{y},{w},{h}")))
        }
    }
}

/// 不透明度在內的顏色。JSON 是 `#rrggbbaa`（讀的時候也收 `#rrggbb`），Kotlin 那邊好解析。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    pub const WHITE: Rgba = Rgba([255, 255, 255, 255]);
    pub const BLACK: Rgba = Rgba([0, 0, 0, 255]);

    pub fn opaque(r: u8, g: u8, b: u8) -> Rgba {
        Rgba([r, g, b, 255])
    }

    /// 0–1，用來決定描邊、底框上的字要黑還是白（Rec.601 亮度）。
    pub fn luma(self) -> f32 {
        let [r, g, b, _] = self.0;
        (0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)) / 255.0
    }

    /// 跟這個顏色對比最強的黑或白。
    pub fn contrast(self) -> Rgba {
        if self.luma() >= 0.6 {
            Rgba::BLACK
        } else {
            Rgba::WHITE
        }
    }
}

impl fmt::Display for Rgba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b, a] = self.0;
        write!(f, "#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

impl FromStr for Rgba {
    type Err = EditError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bad = || EditError::Color(s.to_string());
        let hex = s.strip_prefix('#').ok_or_else(bad)?;
        if !hex.is_ascii() || !(hex.len() == 6 || hex.len() == 8) {
            return Err(bad());
        }
        let byte = |i: usize| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|_| bad());
        let a = if hex.len() == 8 { byte(3)? } else { 255 };
        Ok(Rgba([byte(0)?, byte(1)?, byte(2)?, a]))
    }
}

impl Serialize for Rgba {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Rgba {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// 拼圖的六種版型。格子的順序：先上後下、先左後右；「大」的那格是第 0 格。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// 上下 2
    Stack2,
    /// 左右 2
    Side2,
    /// 上下 3
    Stack3,
    /// 2×2
    Grid4,
    /// 左大右二
    BigLeft,
    /// 上大下二
    BigTop,
}

impl Layout {
    pub const ALL: [Layout; 6] = [
        Layout::Stack2,
        Layout::Side2,
        Layout::Stack3,
        Layout::Grid4,
        Layout::BigLeft,
        Layout::BigTop,
    ];

    /// 每格在畫布上的位置（還沒扣間距），`[x0, y0, x1, y1]`，以畫布為 1。
    pub fn slots(self) -> &'static [[f32; 4]] {
        const H: f32 = 0.5;
        const T1: f32 = 1.0 / 3.0;
        const T2: f32 = 2.0 / 3.0;
        match self {
            Layout::Stack2 => &[[0.0, 0.0, 1.0, H], [0.0, H, 1.0, 1.0]],
            Layout::Side2 => &[[0.0, 0.0, H, 1.0], [H, 0.0, 1.0, 1.0]],
            Layout::Stack3 => &[[0.0, 0.0, 1.0, T1], [0.0, T1, 1.0, T2], [0.0, T2, 1.0, 1.0]],
            Layout::Grid4 => &[
                [0.0, 0.0, H, H],
                [H, 0.0, 1.0, H],
                [0.0, H, H, 1.0],
                [H, H, 1.0, 1.0],
            ],
            Layout::BigLeft => &[[0.0, 0.0, H, 1.0], [H, 0.0, 1.0, H], [H, H, 1.0, 1.0]],
            Layout::BigTop => &[[0.0, 0.0, 1.0, H], [0.0, H, H, 1.0], [H, H, 1.0, 1.0]],
        }
    }
}

/// 圖怎麼放進拼圖的格子：`Contain` 整張塞進去（四周露出拼圖底色），`Cover` 蓋滿格子（超出的裁掉）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    Cover,
    Contain,
}

impl Fit {
    /// 加這個欄位以前的文件全是蓋滿畫的，讀到沒有 `fit` 的格子就照舊。
    fn legacy() -> Fit {
        Fit::Cover
    }
}

/// 拼圖的一格。圖先照 `fit` 等比縮放（`Contain` 剛好塞進格子、`Cover` 剛好蓋滿），再乘 `zoom`；
/// `pan` 在 -1 到 1 之間，把格子與圖的寬（高）差分到兩邊：-1 貼齊左（上）緣、0 置中、1 貼齊右（下）緣。
/// `Cover` 時任何合法的值都不會在格子裡露出空白。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub meme: MemeId,
    #[serde(default = "Fit::legacy")]
    pub fit: Fit,
    pub zoom: Finite,
    pub pan: Point,
}

impl Cell {
    /// 新放進格子的圖：整張看得到（梗圖的字幕就是內容）。
    pub fn new(meme: MemeId) -> Cell {
        Cell {
            meme,
            fit: Fit::Contain,
            zoom: Finite::ONE,
            pan: Point::default(),
        }
    }

    fn validate(&self) -> Result<(), EditError> {
        check("cell.zoom", self.zoom, 1.0, 8.0)?;
        check("cell.pan.x", self.pan.x, -1.0, 1.0)?;
        check("cell.pan.y", self.pan.y, -1.0, 1.0)
    }

    /// 原圖一個像素在格子裡是幾個像素。`cell`、`img` 都是 `[寬, 高]`。
    pub fn scale(&self, cell: [f32; 2], img: [f32; 2]) -> f32 {
        let (sx, sy) = (cell[0] / img[0].max(1.0), cell[1] / img[1].max(1.0));
        let fit = match self.fit {
            Fit::Cover => sx.max(sy),
            Fit::Contain => sx.min(sy),
        };
        fit * self.zoom.get()
    }

    /// 縮放後 `size` 大的圖，左上角相對於格子左上角的位置（可能是負的，超出格子的部分要裁掉）。
    pub fn offset(&self, cell: [f32; 2], size: [f32; 2]) -> [f32; 2] {
        [
            (cell[0] - size[0]) * (self.pan.x.get() + 1.0) / 2.0,
            (cell[1] - size[1]) * (self.pan.y.get() + 1.0) / 2.0,
        ]
    }

    /// 圖在格子裡的位置與大小 `[x, y, w, h]`，相對於格子左上角。
    pub fn placement(&self, cell: [f32; 2], img: [f32; 2]) -> [f32; 4] {
        let s = self.scale(cell, img);
        let size = [img[0] * s, img[1] * s];
        let [x, y] = self.offset(cell, size);
        [x, y, size[0], size[1]]
    }

    /// 在格子裡把圖拖了 `drag`（跟 `cell` 同單位）之後的 `pan`：圖跟著手指走，走到貼齊邊緣為止。
    /// 圖跟格子在那個方向一樣大時拖不動。
    pub fn dragged(&self, cell: [f32; 2], img: [f32; 2], drag: [f32; 2]) -> Point {
        let [_, _, w, h] = self.placement(cell, img);
        let axis = |pan: Finite, d: f32, slack: f32| {
            if slack.abs() < 1.0 {
                return pan;
            }
            Finite::new((pan.get() + 2.0 * d / slack).clamp(-1.0, 1.0)).unwrap_or(pan)
        };
        Point {
            x: axis(self.pan.x, drag[0], cell[0] - w),
            y: axis(self.pan.y, drag[1], cell[1] - h),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collage {
    pub layout: Layout,
    /// 輸出的像素尺寸。
    pub width: u32,
    pub height: u32,
    /// `None` 是空格（只露出底色）。長度一定等於版型的格數。
    pub cells: Vec<Option<Cell>>,
    /// 格與格之間、以及外框的間距，輸出像素。
    pub gap: u32,
    pub bg: Rgba,
}

impl Collage {
    pub const MAX_SIDE: u32 = 4096;

    /// 1080×1080、間距 6、白底，格子照給的順序放，不夠的留空、多的丟掉。
    pub fn new(layout: Layout, memes: &[MemeId]) -> Collage {
        let n = layout.slots().len();
        Collage {
            layout,
            width: 1080,
            height: 1080,
            cells: (0..n)
                .map(|i| memes.get(i).map(|m| Cell::new(*m)))
                .collect(),
            gap: 6,
            bg: Rgba::WHITE,
        }
    }

    fn validate(&self) -> Result<(), EditError> {
        let expected = self.layout.slots().len();
        if self.cells.len() != expected {
            return Err(EditError::CellCount {
                layout: self.layout,
                expected,
                got: self.cells.len(),
            });
        }
        for (field, side) in [
            ("collage.width", self.width),
            ("collage.height", self.height),
        ] {
            if !(64..=Collage::MAX_SIDE).contains(&side) {
                return Err(out_of_range(field, side));
            }
        }
        if self.gap > self.width.min(self.height) / 8 {
            return Err(out_of_range("collage.gap", self.gap));
        }
        if self.cells.iter().all(Option::is_none) {
            return Err(EditError::EmptyCollage);
        }
        self.cells.iter().flatten().try_for_each(Cell::validate)
    }

    pub fn filled(&self) -> impl Iterator<Item = &Cell> {
        self.cells.iter().flatten()
    }
}

/// 編輯從什麼開始：一張圖，或幾張圖排成的拼圖。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Base {
    Single { meme: MemeId },
    Collage(Collage),
}

impl Base {
    /// 另存時 `Derived.from` 填的那張：單張就是它；拼圖是第一個有圖的格子。
    pub fn primary(&self) -> MemeId {
        match self {
            Base::Single { meme } => *meme,
            Base::Collage(c) => c
                .filled()
                .next()
                .map(|c| c.meme)
                .expect("驗證過至少一格有圖"),
        }
    }

    /// 畫的時候要讀的每一張圖。
    pub fn memes(&self) -> Vec<MemeId> {
        match self {
            Base::Single { meme } => vec![*meme],
            Base::Collage(c) => c.filled().map(|c| c.meme).collect(),
        }
    }

    fn validate(&self) -> Result<(), EditError> {
        match self {
            Base::Single { .. } => Ok(()),
            Base::Collage(c) => c.validate(),
        }
    }
}

/// 裁切畫面的比例鈕。只是讓下次打開時鈕停在同一顆；畫的時候只看 `Crop.rect`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Aspect {
    #[default]
    #[serde(rename = "original")]
    Original,
    #[serde(rename = "free")]
    Free,
    #[serde(rename = "1:1")]
    Square,
    #[serde(rename = "4:5")]
    Portrait4x5,
    #[serde(rename = "9:16")]
    Story9x16,
    #[serde(rename = "16:9")]
    Wide16x9,
    #[serde(rename = "4:3")]
    Photo4x3,
}

impl Aspect {
    /// 寬:高；原圖與自由沒有固定比例。
    pub fn ratio(self) -> Option<(u32, u32)> {
        match self {
            Aspect::Original | Aspect::Free => None,
            Aspect::Square => Some((1, 1)),
            Aspect::Portrait4x5 => Some((4, 5)),
            Aspect::Story9x16 => Some((9, 16)),
            Aspect::Wide16x9 => Some((16, 9)),
            Aspect::Photo4x3 => Some((4, 3)),
        }
    }
}

/// 裁切畫面按一次「完成」＝一筆。套用順序：左右翻 → 上下翻 → 順時針轉 `quarter_turns` 個 90° →
/// 微調 `angle` 度（自動放大到不露出空白角，畫布尺寸不變）→ 切出 `rect`（以前面那步的畫布為 1）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crop {
    pub flip_h: bool,
    pub flip_v: bool,
    pub quarter_turns: u8,
    pub angle: Finite,
    pub rect: NRect,
    #[serde(default)]
    pub aspect: Aspect,
}

impl Crop {
    /// 什麼都不改的裁切，方便只轉 90° 或只翻面時從它改。
    pub fn identity() -> Crop {
        Crop {
            flip_h: false,
            flip_v: false,
            quarter_turns: 0,
            angle: Finite::ZERO,
            rect: NRect::FULL,
            aspect: Aspect::Original,
        }
    }

    fn validate(&self) -> Result<(), EditError> {
        if self.quarter_turns > 3 {
            return Err(out_of_range("crop.quarter_turns", self.quarter_turns));
        }
        check("crop.angle", self.angle, -45.0, 45.0)?;
        self.rect.validate("crop.rect")
    }
}

/// 字型。存的是用途名，不是檔名：Android 用自己的對應，Windows 對到 `assets\fonts\` 與系統的微軟正黑體。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontId {
    /// 粗體描邊（Noto Sans TC Black）
    Black,
    /// 正黑（系統的微軟正黑體粗體，不打包）
    Jhenghei,
    /// 明體（Noto Serif TC Bold）
    Serif,
    /// 楷書（LXGW WenKai TC Medium）
    Kai,
    /// 圓體（jf open 粉圓）
    Round,
    /// 手寫（辰宇落雁體）
    Hand,
    /// 打字機（Courier Prime，中文退到明體）
    Typewriter,
}

impl FontId {
    pub const ALL: [FontId; 7] = [
        FontId::Black,
        FontId::Jhenghei,
        FontId::Serif,
        FontId::Kai,
        FontId::Round,
        FontId::Hand,
        FontId::Typewriter,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FontId::Black => "粗體描邊",
            FontId::Jhenghei => "正黑",
            FontId::Serif => "明體",
            FontId::Kai => "楷書",
            FontId::Round => "圓體",
            FontId::Hand => "手寫",
            FontId::Typewriter => "打字機",
        }
    }
}

/// 描邊 → 底框 → 純字，編輯器上點一下換下一種。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextStyle {
    /// 字是 `color`，外面一圈跟它對比最強的黑或白。
    Outline,
    /// 每一行底下一塊 `color` 的圓角框，字是對比色。
    Box,
    /// 只有字。
    Plain,
}

impl TextStyle {
    pub fn next(self) -> TextStyle {
        match self {
            TextStyle::Outline => TextStyle::Box,
            TextStyle::Box => TextStyle::Plain,
            TextStyle::Plain => TextStyle::Outline,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct LayerId(pub u32);

impl fmt::Display for LayerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// GIF 的影格範圍，從 0 起算、含 `start` 不含 `end`。超出實際格數的部分不畫。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FrameRange {
    pub start: u32,
    pub end: u32,
}

impl FrameRange {
    pub fn contains(self, frame: u32) -> bool {
        (self.start..self.end).contains(&frame)
    }
}

/// 一段字。`pos` 是字塊中心在畫布上的比例座標；`size` 是字的 em 高，以畫布短邊為 1；
/// `scale`、`rotation`（度，順時針）是拖右下角圓鈕的結果，跟 `size` 分開存，滑桿與手勢才不會互相蓋掉。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextLayer {
    pub id: LayerId,
    pub text: String,
    pub font: FontId,
    pub size: Finite,
    pub color: Rgba,
    pub style: TextStyle,
    #[serde(default)]
    pub shadow: bool,
    pub align: Align,
    pub pos: Point,
    pub scale: Finite,
    pub rotation: Finite,
    /// 只在這些影格出現；`None` 是整段都有。靜態圖忽略。
    #[serde(default)]
    pub frames: Option<FrameRange>,
}

impl TextLayer {
    /// 畫布正中央、白字黑邊、粗體描邊字型、短邊的 8%。
    pub fn new(id: LayerId, text: impl Into<String>) -> TextLayer {
        TextLayer {
            id,
            text: text.into(),
            font: FontId::Black,
            size: Finite(0.08),
            color: Rgba::WHITE,
            style: TextStyle::Outline,
            shadow: false,
            align: Align::Center,
            pos: Point {
                x: Finite(0.5),
                y: Finite(0.5),
            },
            scale: Finite::ONE,
            rotation: Finite::ZERO,
            frames: None,
        }
    }

    fn validate(&self) -> Result<(), EditError> {
        check("text.size", self.size, 0.005, 1.0)?;
        check("text.scale", self.scale, 0.1, 10.0)?;
        check("text.rotation", self.rotation, -360.0, 360.0)?;
        check("text.pos.x", self.pos.x, -0.5, 1.5)?;
        check("text.pos.y", self.pos.y, -0.5, 1.5)?;
        if let Some(r) = self.frames
            && r.start >= r.end
        {
            return Err(out_of_range(
                "text.frames",
                format!("{}..{}", r.start, r.end),
            ));
        }
        Ok(())
    }
}

/// 筆刷的一筆：半徑以畫布短邊為 1，點是比例座標。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stroke {
    pub radius: Finite,
    pub points: Vec<Point>,
}

/// 要去掉的範圍：框選的方框與筆刷，座標是套用那一刻的畫布。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EraseMask {
    #[serde(default)]
    pub rects: Vec<NRect>,
    #[serde(default)]
    pub strokes: Vec<Stroke>,
}

impl EraseMask {
    fn validate(&self) -> Result<(), EditError> {
        if self.rects.is_empty() && self.strokes.iter().all(|s| s.points.is_empty()) {
            return Err(EditError::EmptyMask);
        }
        for r in &self.rects {
            r.validate("erase.rect")?;
        }
        for s in &self.strokes {
            check("erase.stroke.radius", s.radius, 0.001, 0.5)?;
            for p in &s.points {
                check("erase.stroke.x", p.x, -0.5, 1.5)?;
                check("erase.stroke.y", p.y, -0.5, 1.5)?;
            }
        }
        Ok(())
    }
}

/// GIF 的播放速度，只改每格的延遲。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Speed {
    #[serde(rename = "0.5x")]
    Half,
    #[default]
    #[serde(rename = "1x")]
    Normal,
    #[serde(rename = "1.5x")]
    OneAndHalf,
    #[serde(rename = "2x")]
    Double,
}

impl Speed {
    /// 倍率的分子、分母。
    pub fn ratio(self) -> (u32, u32) {
        match self {
            Speed::Half => (1, 2),
            Speed::Normal => (1, 1),
            Speed::OneAndHalf => (3, 2),
            Speed::Double => (2, 1),
        }
    }

    /// 新的延遲（百分之一秒）。0、1 在瀏覽器裡都被當成「用預設的 10」，所以原樣保留；
    /// 其餘四捨五入後至少 2，因為 2 以下會被瀏覽器拉回 10，加速反而變慢。
    pub fn apply(self, delay_cs: u16) -> u16 {
        if delay_cs < 2 {
            return delay_cs;
        }
        let (num, den) = self.ratio();
        let scaled = (u32::from(delay_cs) * den * 2 + num) / (num * 2);
        u16::try_from(scaled.max(2)).unwrap_or(u16::MAX)
    }
}

/// 一筆編輯操作。文字是有 id 的圖層，改字、移動、縮放都是 `UpdateText` 整層換掉。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EditOp {
    Crop(Crop),
    AddText(TextLayer),
    UpdateText(TextLayer),
    RemoveText {
        id: LayerId,
    },
    /// 移到最上層。
    RaiseText {
        id: LayerId,
    },
    Erase(EraseMask),
    /// 只對 GIF 有作用；最後一筆為準。
    Speed {
        speed: Speed,
    },
}

/// 改底圖像素的操作，依序套用。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterOp<'a> {
    Crop(&'a Crop),
    Erase(&'a EraseMask),
}

/// 一串操作攤平之後的結果：要依序套用的像素操作、由下往上的文字圖層、速度。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scene<'a> {
    pub raster: Vec<RasterOp<'a>>,
    pub layers: Vec<&'a TextLayer>,
    pub speed: Speed,
}

impl<'a> Scene<'a> {
    /// 攤平並檢查每一筆：數值範圍、圖層 id 存在與否。
    pub fn fold(ops: &'a [EditOp]) -> Result<Scene<'a>, EditError> {
        let mut scene = Scene::default();
        for op in ops {
            scene.push(op)?;
        }
        Ok(scene)
    }

    fn position(&self, id: LayerId) -> Result<usize, EditError> {
        self.layers
            .iter()
            .position(|l| l.id == id)
            .ok_or(EditError::UnknownLayer(id))
    }

    fn push(&mut self, op: &'a EditOp) -> Result<(), EditError> {
        match op {
            EditOp::Crop(c) => {
                c.validate()?;
                self.raster.push(RasterOp::Crop(c));
            }
            EditOp::Erase(m) => {
                m.validate()?;
                self.raster.push(RasterOp::Erase(m));
            }
            EditOp::AddText(l) => {
                l.validate()?;
                if self.layers.iter().any(|x| x.id == l.id) {
                    return Err(EditError::DuplicateLayer(l.id));
                }
                self.layers.push(l);
            }
            EditOp::UpdateText(l) => {
                l.validate()?;
                let i = self.position(l.id)?;
                self.layers[i] = l;
            }
            EditOp::RemoveText { id } => {
                let i = self.position(*id)?;
                self.layers.remove(i);
            }
            EditOp::RaiseText { id } => {
                let i = self.position(*id)?;
                let l = self.layers.remove(i);
                self.layers.push(l);
            }
            EditOp::Speed { speed } => self.speed = *speed,
        }
        Ok(())
    }
}

/// 編輯文件。欄位不公開：只能經 [`EditDoc::new`] 或 JSON 建立，兩條路都會檢查，之後的程式就信任它。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawEditDoc")]
pub struct EditDoc {
    base: Base,
    ops: Vec<EditOp>,
}

#[derive(Deserialize)]
struct RawEditDoc {
    base: Base,
    ops: Vec<EditOp>,
}

impl TryFrom<RawEditDoc> for EditDoc {
    type Error = EditError;
    fn try_from(raw: RawEditDoc) -> Result<Self, Self::Error> {
        EditDoc::new(raw.base, raw.ops)
    }
}

impl EditDoc {
    pub fn new(base: Base, ops: Vec<EditOp>) -> Result<EditDoc, EditError> {
        base.validate()?;
        Scene::fold(&ops)?;
        Ok(EditDoc { base, ops })
    }

    pub fn single(meme: MemeId) -> EditDoc {
        EditDoc {
            base: Base::Single { meme },
            ops: Vec::new(),
        }
    }

    pub fn base(&self) -> &Base {
        &self.base
    }

    pub fn ops(&self) -> &[EditOp] {
        &self.ops
    }

    pub fn scene(&self) -> Scene<'_> {
        Scene::fold(&self.ops).expect("建立時檢查過")
    }
}

/// 「要捨棄這次的修改嗎？」那句話要的數字。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EditSummary {
    pub texts: usize,
    pub erases: usize,
    pub crops: usize,
    pub speed_changed: bool,
}

impl EditSummary {
    pub fn is_empty(&self) -> bool {
        *self == EditSummary::default()
    }
}

/// 編輯中的狀態：全部的操作加一個游標。`ops[..cursor]` 是畫面上看到的；游標之後是可以重做的。
/// 新的一筆會丟掉可以重做的那段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditSession {
    base: Base,
    ops: Vec<EditOp>,
    cursor: usize,
}

impl EditSession {
    pub fn new(base: Base) -> Result<EditSession, EditError> {
        base.validate()?;
        Ok(EditSession {
            base,
            ops: Vec::new(),
            cursor: 0,
        })
    }

    /// 把另存過的版本再打開來改：每一筆都在，可以一路復原回底圖。
    pub fn resume(doc: EditDoc) -> EditSession {
        let cursor = doc.ops.len();
        EditSession {
            base: doc.base,
            ops: doc.ops,
            cursor,
        }
    }

    pub fn base(&self) -> &Base {
        &self.base
    }

    /// 畫面上看到的那幾筆。
    pub fn ops(&self) -> &[EditOp] {
        &self.ops[..self.cursor]
    }

    pub fn scene(&self) -> Scene<'_> {
        Scene::fold(self.ops()).expect("每一筆進來時都檢查過")
    }

    /// 另存用：游標之前的那段。
    pub fn doc(&self) -> EditDoc {
        EditDoc {
            base: self.base.clone(),
            ops: self.ops().to_vec(),
        }
    }

    /// 檢查過才收；不合法的一筆不會改到任何狀態。
    pub fn push(&mut self, op: EditOp) -> Result<(), EditError> {
        let mut scene = self.scene();
        scene.push(&op)?;
        drop(scene);
        self.ops.truncate(self.cursor);
        self.ops.push(op);
        self.cursor += 1;
        Ok(())
    }

    /// 換掉底圖（例如拼圖換版型、換格子）。底圖不是一筆操作，所以不進復原；之前的操作照留。
    pub fn set_base(&mut self, base: Base) -> Result<(), EditError> {
        base.validate()?;
        self.base = base;
        Ok(())
    }

    pub fn undo(&mut self) -> bool {
        let ok = self.cursor > 0;
        if ok {
            self.cursor -= 1;
        }
        ok
    }

    pub fn redo(&mut self) -> bool {
        let ok = self.cursor < self.ops.len();
        if ok {
            self.cursor += 1;
        }
        ok
    }

    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_redo(&self) -> bool {
        self.cursor < self.ops.len()
    }

    /// 下一個新圖層用的 id：比出現過的都大（含可以重做的那段，重做回來才不會撞）。
    pub fn next_layer_id(&self) -> LayerId {
        let max = self
            .ops
            .iter()
            .filter_map(|op| match op {
                EditOp::AddText(l) => Some(l.id.0),
                _ => None,
            })
            .max();
        LayerId(max.map_or(0, |m| m + 1))
    }

    /// 現在畫面上的文字圖層，以 id 查。
    pub fn layers(&self) -> BTreeMap<LayerId, TextLayer> {
        self.scene()
            .layers
            .into_iter()
            .map(|l| (l.id, l.clone()))
            .collect()
    }

    /// 跟底圖比改了什麼（關閉時問要不要捨棄）。
    pub fn summary(&self) -> EditSummary {
        let scene = self.scene();
        let mut s = EditSummary {
            texts: scene.layers.len(),
            speed_changed: scene.speed != Speed::Normal,
            ..EditSummary::default()
        };
        for r in &scene.raster {
            match r {
                RasterOp::Crop(_) => s.crops += 1,
                RasterOp::Erase(_) => s.erases += 1,
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meme(n: u128) -> MemeId {
        MemeId::from_parts(1_765_000_000_000, n)
    }

    fn text(id: u32, s: &str) -> EditOp {
        EditOp::AddText(TextLayer::new(LayerId(id), s))
    }

    #[test]
    fn edit_doc_survives_a_json_round_trip() {
        let mut layer = TextLayer::new(LayerId(0), "準時下班");
        layer.frames = Some(FrameRange { start: 24, end: 48 });
        layer.color = Rgba::opaque(0xFF, 0xD6, 0x0A);
        let ops = vec![
            EditOp::Crop(Crop {
                quarter_turns: 1,
                flip_h: true,
                angle: Finite::new(-12.5).unwrap(),
                rect: NRect::new(0.1, 0.2, 0.5, 0.5).unwrap(),
                aspect: Aspect::Square,
                ..Crop::identity()
            }),
            EditOp::AddText(layer.clone()),
            EditOp::UpdateText(TextLayer {
                style: TextStyle::Box,
                ..layer
            }),
            EditOp::Erase(EraseMask {
                rects: vec![NRect::new(0.0, 0.0, 0.3, 0.1).unwrap()],
                strokes: vec![Stroke {
                    radius: Finite::new(0.02).unwrap(),
                    points: vec![Point::new(0.5, 0.5).unwrap(), Point::new(0.6, 0.5).unwrap()],
                }],
            }),
            EditOp::RaiseText { id: LayerId(0) },
            EditOp::Speed {
                speed: Speed::Double,
            },
            EditOp::RemoveText { id: LayerId(0) },
        ];
        let docs = [
            EditDoc::new(Base::Single { meme: meme(1) }, ops).unwrap(),
            EditDoc::new(
                Base::Collage(Collage::new(Layout::BigLeft, &[meme(1), meme(2)])),
                vec![text(3, "我： 好喔")],
            )
            .unwrap(),
        ];
        for doc in docs {
            let json = serde_json::to_string(&doc).unwrap();
            let back: EditDoc = serde_json::from_str(&json).unwrap();
            assert_eq!(back, doc, "{json}");
        }
    }

    #[test]
    fn json_with_bad_values_is_rejected_at_the_boundary() {
        let ok = r##"{"base":{"type":"single","meme":"01KC0000000000000000000007"},"ops":[]}"##;
        assert!(serde_json::from_str::<EditDoc>(ok).is_ok());
        let cases = [
            r##"{"type":"update_text","id":5,"text":"x","font":"black","size":0.1,"color":"#ffffff","style":"plain","align":"center","pos":{"x":0.5,"y":0.5},"scale":1,"rotation":0}"##,
            r##"{"type":"remove_text","id":1}"##,
            r##"{"type":"crop","flip_h":false,"flip_v":false,"quarter_turns":4,"angle":0,"rect":{"x":0,"y":0,"w":1,"h":1}}"##,
            r##"{"type":"crop","flip_h":false,"flip_v":false,"quarter_turns":0,"angle":0,"rect":{"x":0.5,"y":0,"w":0.6,"h":1}}"##,
            r##"{"type":"erase"}"##,
            r##"{"type":"add_text","id":1,"text":"x","font":"black","size":0.1,"color":"white","style":"plain","align":"center","pos":{"x":0.5,"y":0.5},"scale":1,"rotation":0}"##,
        ];
        for op in cases {
            let json = ok.replace("\"ops\":[]", &format!("\"ops\":[{op}]"));
            assert!(
                serde_json::from_str::<EditDoc>(&json).is_err(),
                "應該被擋下：{op}"
            );
        }
        let bad_collage = r##"{"base":{"type":"collage","layout":"grid4","width":1080,"height":1080,"cells":[null,null,null],"gap":6,"bg":"#ffffff"},"ops":[]}"##;
        assert!(
            serde_json::from_str::<EditDoc>(bad_collage).is_err(),
            "格數不符"
        );
    }

    #[test]
    fn undo_and_redo_move_a_cursor_and_a_new_op_drops_the_redo_tail() {
        let mut s = EditSession::new(Base::Single { meme: meme(1) }).unwrap();
        assert!(!s.can_undo());
        s.push(text(0, "一")).unwrap();
        s.push(EditOp::Crop(Crop {
            quarter_turns: 1,
            ..Crop::identity()
        }))
        .unwrap();
        assert_eq!(s.summary().crops, 1);
        assert!(s.undo());
        assert_eq!(s.ops().len(), 1);
        assert_eq!(s.doc().ops().len(), 1, "另存只存游標之前的");
        assert!(s.redo());
        assert!(!s.redo());
        assert!(s.undo() && s.undo() && !s.undo());
        assert!(s.summary().is_empty(), "復原到底就是沒改過");
        s.push(text(s.next_layer_id().0, "二")).unwrap();
        assert!(!s.can_redo(), "新的一筆丟掉可以重做的那段");
        assert_eq!(s.ops().len(), 1);
    }

    #[test]
    fn an_invalid_op_leaves_the_session_unchanged() {
        let mut s = EditSession::new(Base::Single { meme: meme(1) }).unwrap();
        s.push(text(0, "一")).unwrap();
        let before = s.clone();
        assert_eq!(
            s.push(text(0, "撞號")),
            Err(EditError::DuplicateLayer(LayerId(0)))
        );
        assert_eq!(
            s.push(EditOp::RaiseText { id: LayerId(9) }),
            Err(EditError::UnknownLayer(LayerId(9)))
        );
        assert_eq!(s, before);
    }

    #[test]
    fn layer_ids_do_not_collide_with_the_redo_tail() {
        let mut s = EditSession::new(Base::Single { meme: meme(1) }).unwrap();
        s.push(text(0, "一")).unwrap();
        s.push(text(1, "二")).unwrap();
        s.undo();
        assert_eq!(s.next_layer_id(), LayerId(2));
    }

    #[test]
    fn layers_fold_in_z_order() {
        let mut s = EditSession::new(Base::Single { meme: meme(1) }).unwrap();
        s.push(text(0, "下")).unwrap();
        s.push(text(1, "上")).unwrap();
        s.push(EditOp::RaiseText { id: LayerId(0) }).unwrap();
        let order: Vec<&str> = s.scene().layers.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(order, ["上", "下"]);
        let mut moved = TextLayer::new(LayerId(1), "改過");
        moved.pos = Point::new(0.2, 0.8).unwrap();
        s.push(EditOp::UpdateText(moved.clone())).unwrap();
        assert_eq!(s.layers()[&LayerId(1)], moved);
        s.push(EditOp::RemoveText { id: LayerId(0) }).unwrap();
        assert_eq!(s.summary().texts, 1);
    }

    #[test]
    fn speed_only_scales_delays_and_respects_browser_minimums() {
        assert_eq!(Speed::Double.apply(8), 4);
        assert_eq!(Speed::Double.apply(10), 5);
        assert_eq!(Speed::Half.apply(10), 20);
        assert_eq!(Speed::OneAndHalf.apply(10), 7);
        assert_eq!(Speed::Normal.apply(7), 7);
        assert_eq!(Speed::Double.apply(3), 2, "低於 2 會被瀏覽器當 10");
        assert_eq!(Speed::Double.apply(0), 0, "0 是「用預設」，不動");
    }

    #[test]
    fn collage_primary_is_the_first_filled_cell() {
        let mut c = Collage::new(Layout::Stack3, &[meme(1), meme(2), meme(3)]);
        c.cells[0] = None;
        let base = Base::Collage(c);
        assert_eq!(base.primary(), meme(2));
        assert_eq!(base.memes(), vec![meme(2), meme(3)]);
    }

    #[test]
    fn doc_examples_parse() {
        let doc = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../docs/資料形狀.md"
        ))
        .expect("讀得到 docs/資料形狀.md");
        let blocks: Vec<&str> = doc
            .split("```jsonc\n")
            .skip(1)
            .map(|b| b.split("```").next().unwrap())
            .collect();
        assert_eq!(blocks.len(), 3, "文件裡的範例數變了就更新這裡");
        for b in &blocks {
            let d: EditDoc =
                serde_json::from_str(b).unwrap_or_else(|e| panic!("文件範例解析失敗：{e}\n{b}"));
            let back: EditDoc = serde_json::from_value(serde_json::to_value(&d).unwrap()).unwrap();
            assert_eq!(back, d);
        }
        let full: serde_json::Value = serde_json::from_str(blocks[0]).unwrap();
        let d: EditDoc = serde_json::from_value(full.clone()).unwrap();
        // 經過字串才是線上真的長相：to_value 會把 f32 的 0.3 擴成 0.30000001192…
        let written: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(
            written, full,
            "第一個範例每個欄位都寫了，桌面寫出來要一字不差（手機的 EditDocTest 也比這份）"
        );
        let Base::Collage(c) = d.base() else {
            panic!("第一個範例是拼圖")
        };
        let fits: Vec<Fit> = c.filled().map(|x| x.fit).collect();
        assert_eq!(fits, [Fit::Contain, Fit::Cover]);
    }

    #[test]
    fn a_cell_written_before_fit_existed_reads_as_cover_and_writes_fit_back() {
        let old = r##"{"base":{"type":"collage","layout":"side2","width":1350,"height":1080,"gap":12,"bg":"#000000ff",
            "cells":[{"meme":"01KC0000000000000000000007","zoom":1.0,"pan":{"x":0.0,"y":0.0}},null]},"ops":[]}"##;
        let d: EditDoc = serde_json::from_str(old).unwrap();
        let Base::Collage(c) = d.base() else {
            panic!("是拼圖")
        };
        assert_eq!(c.filled().next().unwrap().fit, Fit::Cover);
        let written = serde_json::to_value(&d).unwrap();
        assert_eq!(written["base"]["cells"][0]["fit"], "cover");
        assert!(
            serde_json::from_str::<EditDoc>(
                &old.replace("\"zoom\"", "\"fit\":\"stretch\",\"zoom\"")
            )
            .is_err(),
            "不認得的 fit 整份拒收"
        );
    }

    #[test]
    fn new_cells_show_the_whole_picture() {
        let c = Collage::new(Layout::Stack3, &[MemeId::from_parts(1, 1)]);
        assert_eq!(c.filled().next().unwrap().fit, Fit::Contain);
    }

    #[test]
    fn contain_fits_inside_and_cover_fills_with_pan_splitting_the_slack() {
        let cell = [200.0, 100.0];
        let wide = [400.0, 100.0];
        let contain = Cell::new(MemeId::from_parts(1, 1));
        assert_eq!(
            contain.placement(cell, wide),
            [0.0, 25.0, 200.0, 50.0],
            "整張塞進去、上下置中"
        );
        let cover = Cell {
            fit: Fit::Cover,
            ..contain.clone()
        };
        assert_eq!(
            cover.placement(cell, wide),
            [-100.0, 0.0, 400.0, 100.0],
            "蓋滿、左右各裁一半"
        );
        let top_left = Cell {
            pan: Point::new(-1.0, -1.0).unwrap(),
            ..contain.clone()
        };
        assert_eq!(top_left.placement(cell, wide), [0.0, 0.0, 200.0, 50.0]);
        let zoomed = Cell {
            zoom: Finite::new(2.0).unwrap(),
            pan: Point::new(1.0, 0.0).unwrap(),
            ..contain.clone()
        };
        assert_eq!(
            zoomed.placement(cell, wide),
            [-200.0, 0.0, 400.0, 100.0],
            "放大後 pan 1 露出右邊"
        );
    }

    #[test]
    fn dragging_moves_the_picture_with_the_finger_until_an_edge() {
        let cell = [200.0, 100.0];
        let wide = [400.0, 100.0];
        let contain = Cell::new(MemeId::from_parts(1, 1));
        let p = contain.dragged(cell, wide, [0.0, 25.0]);
        assert_eq!(
            (p.x.get(), p.y.get()),
            (0.0, 1.0),
            "往下拖 25（上下的空隙是 50）就貼齊下緣"
        );
        let moved = Cell {
            pan: p,
            ..contain.clone()
        };
        assert_eq!(moved.placement(cell, wide)[1], 50.0);
        assert_eq!(
            contain.dragged(cell, wide, [0.0, 999.0]).y.get(),
            1.0,
            "拖過頭停在邊緣"
        );
        assert_eq!(
            contain.dragged(cell, wide, [30.0, 0.0]).x.get(),
            0.0,
            "圖跟格子一樣寬時左右拖不動"
        );
        let cover = Cell {
            fit: Fit::Cover,
            ..contain
        };
        let p = cover.dragged(cell, wide, [100.0, 0.0]);
        assert_eq!(p.x.get(), -1.0, "蓋滿時往右拖 100 露出圖的左緣");
    }

    #[test]
    fn colors_parse_both_forms() {
        assert_eq!(
            "#ffd60a".parse::<Rgba>().unwrap(),
            Rgba([255, 214, 10, 255])
        );
        assert_eq!("#00000080".parse::<Rgba>().unwrap(), Rgba([0, 0, 0, 128]));
        assert!("ffd60a".parse::<Rgba>().is_err());
        assert_eq!(Rgba::WHITE.contrast(), Rgba::BLACK);
        assert_eq!(Rgba::opaque(0x3B, 0x6F, 0xD8).contrast(), Rgba::WHITE);
    }
}
