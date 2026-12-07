//! 畫面上的預覽：底圖每一格套過裁切、去字之後的紋理，加上每段字各自一張紋理。
//! 字跟底圖分開，拖字時只重畫那一段字；底圖只在裁切、去字改了才重算。畫法全部走 `meme_core::render`，
//! 跟另存是同一支，只是先縮到 [`PREVIEW_EDGE`] 以內（字的大小以畫布短邊為 1，縮小後比例不變）。

use std::collections::HashMap;

use eframe::egui::{self, Color32, ColorImage, Painter, Rect, TextureHandle, TextureOptions, pos2};
use image::RgbaImage;
use image::imageops::{self, FilterType};
use meme_core::edit::{EditOp, LayerId, RasterOp, TextLayer};
use meme_core::gif_edit::Animation;
use meme_core::render::{self, FontBook};

use super::logic::View;

/// 預覽畫布的長邊上限（像素）。
pub const PREVIEW_EDGE: u32 = 1600;

pub fn color_image(img: &RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
}

fn shrink(img: RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w.max(h) <= PREVIEW_EDGE {
        return img;
    }
    let s = PREVIEW_EDGE as f32 / w.max(h) as f32;
    let (nw, nh) = (
        ((w as f32 * s).round() as u32).max(1),
        ((h as f32 * s).round() as u32).max(1),
    );
    imageops::resize(&img, nw, nh, FilterType::Triangle)
}

fn raster_ops(ops: &[RasterOp<'_>]) -> Vec<EditOp> {
    ops.iter()
        .map(|r| match r {
            RasterOp::Crop(c) => EditOp::Crop((*c).clone()),
            RasterOp::Erase(m) => EditOp::Erase((*m).clone()),
        })
        .collect()
}

/// 一段字畫好的樣子：紋理與它在畫布上的像素範圍，加上排版後的字塊大小（算外框與游標用）。
pub struct LayerTex {
    layer: TextLayer,
    size: [u32; 2],
    pub tex: Option<(TextureHandle, Rect)>,
    /// 沒縮放、沒旋轉的字塊寬高（畫布像素）。
    pub laid: [f32; 2],
    /// 最後一行的右緣與上下（字塊座標），游標畫在這裡。
    pub caret: [f32; 3],
}

pub struct Preview {
    small: Animation,
    raster: Option<Vec<EditOp>>,
    pub frames: Vec<TextureHandle>,
    pub delays: Vec<u16>,
    /// 第一格套過裁切、去字的樣子（取色、裁切畫面、去字結果的判斷用）。
    pub still: RgbaImage,
    pub size: [u32; 2],
    /// 原圖（沒有任何修改）第一格，按住空白鍵時顯示。
    pub original: TextureHandle,
    pub original_size: [u32; 2],
    /// 預覽一個像素等於原尺寸幾個像素。
    pub to_full: f32,
    layers: HashMap<LayerId, LayerTex>,
}

impl Preview {
    pub fn new(ctx: &egui::Context, base: &Animation) -> Preview {
        let full = base.frames[0]
            .image
            .width()
            .max(base.frames[0].image.height());
        let small = Animation {
            frames: base
                .frames
                .iter()
                .map(|f| meme_core::gif_edit::Frame {
                    image: shrink(f.image.clone()),
                    delay_cs: f.delay_cs,
                })
                .collect(),
            repeat: base.repeat,
        };
        let first = &small.frames[0].image;
        let to_full = full as f32 / first.width().max(first.height()).max(1) as f32;
        let original = ctx.load_texture(
            "editor-original",
            color_image(first),
            TextureOptions::LINEAR,
        );
        let original_size = [first.width(), first.height()];
        Preview {
            delays: small.frames.iter().map(|f| f.delay_cs).collect(),
            still: first.clone(),
            size: original_size,
            small,
            raster: None,
            frames: Vec::new(),
            original,
            original_size,
            to_full,
            layers: HashMap::new(),
        }
    }

    pub fn animated(&self) -> bool {
        self.small.frames.len() > 1
    }

    /// 裁切、去字跟上一次不同才重算每一格。
    pub fn sync(&mut self, ctx: &egui::Context, ops: &[RasterOp<'_>]) {
        let key = raster_ops(ops);
        if self.raster.as_ref() == Some(&key) {
            return;
        }
        let mut frames = Vec::with_capacity(self.small.frames.len());
        let mut still = None;
        for (i, f) in self.small.frames.iter().enumerate() {
            let img =
                render::apply_raster(f.image.clone(), ops).unwrap_or_else(|_| f.image.clone());
            let tex = match self.frames.get(i) {
                Some(t) => {
                    let mut t = t.clone();
                    t.set(color_image(&img), TextureOptions::LINEAR);
                    t
                }
                None => ctx.load_texture(
                    format!("editor-frame-{i}"),
                    color_image(&img),
                    TextureOptions::LINEAR,
                ),
            };
            frames.push(tex);
            if i == 0 {
                still = Some(img);
            }
        }
        let still = still.expect("至少一格");
        let size = [still.width(), still.height()];
        if size != self.size {
            self.layers.clear();
        }
        self.size = size;
        self.still = still;
        self.frames = frames;
        self.raster = Some(key);
    }

    /// 這段字的紋理；字或畫布大小變了才重畫。
    pub fn layer(&mut self, ctx: &egui::Context, fonts: &FontBook, layer: &TextLayer) -> &LayerTex {
        let size = self.size;
        let stale = self
            .layers
            .get(&layer.id)
            .is_none_or(|t| t.layer != *layer || t.size != size);
        if stale {
            let laid = render::lay_out(fonts, layer, size[0], size[1]);
            let lh = 1.25 * laid.px;
            let caret = laid.lines.last().map_or([laid.width / 2.0, 0.0, lh], |r| {
                [r.right(), r.top(), r.bottom()]
            });
            let drawn = render::draw_layer(fonts, layer, size[0], size[1]).map(|p| {
                let img = ColorImage::from_rgba_premultiplied(
                    [p.pixmap.width() as usize, p.pixmap.height() as usize],
                    p.pixmap.data(),
                );
                let rect = Rect::from_min_size(
                    pos2(p.x as f32, p.y as f32),
                    egui::vec2(p.pixmap.width() as f32, p.pixmap.height() as f32),
                );
                let tex = ctx.load_texture(
                    format!("editor-layer-{}", layer.id),
                    img,
                    TextureOptions::LINEAR,
                );
                (tex, rect)
            });
            self.layers.insert(
                layer.id,
                LayerTex {
                    layer: layer.clone(),
                    size,
                    tex: drawn,
                    laid: [laid.width, laid.height.max(lh)],
                    caret,
                },
            );
        }
        &self.layers[&layer.id]
    }

    /// 只留畫面上還有的字。
    pub fn retain(&mut self, keep: &[LayerId]) {
        self.layers.retain(|id, _| keep.contains(id));
    }

    pub fn frame_tex(&self, frame: usize) -> &TextureHandle {
        &self.frames[frame.min(self.frames.len() - 1)]
    }

    /// 某個畫布像素的顏色（滴管）。
    pub fn sample(&self, p: [f32; 2]) -> Option<[u8; 4]> {
        let x = (p[0] * self.size[0] as f32).floor();
        let y = (p[1] * self.size[1] as f32).floor();
        if x < 0.0 || y < 0.0 {
            return None;
        }
        let (x, y) = (x as u32, y as u32);
        (x < self.still.width() && y < self.still.height()).then(|| self.still.get_pixel(x, y).0)
    }
}

pub fn paint_texture(painter: &Painter, tex: &TextureHandle, rect: Rect, tint: Color32) {
    painter.image(
        tex.id(),
        rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        tint,
    );
}

/// 畫一段字的紋理到畫布上。
pub fn paint_layer(painter: &Painter, view: &View, t: &LayerTex, tint: Color32) {
    if let Some((tex, r)) = &t.tex {
        paint_texture(
            painter,
            tex,
            view.rect_of_px(r.left(), r.top(), r.width(), r.height()),
            tint,
        );
    }
}
