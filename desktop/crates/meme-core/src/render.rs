//! 把編輯文件畫成點陣圖。桌面預覽與另存走同一支，「看到的」就是「存出來的」。
//!
//! 順序：讀底圖（單張或拼圖；GIF 解出每一格）→ 每一格依序套 `Crop`、`Erase` → 疊上文字圖層（每層只畫一次，
//! 每格貼上去）。全部是 CPU 上的確定性運算，同一份文件畫兩次位元相同。

mod inpaint;
mod text;

use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;

use gif::Repeat;
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::imageops::{self, FilterType};
use image::{ImageEncoder, RgbaImage};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, PremultipliedColorU8, Transform};

pub use inpaint::{InpaintReport, inpaint, rasterize};
pub use text::{FontBook, LayerPixmap, draw_layer, lay_out};

use crate::edit::{Base, Collage, Crop, EditDoc, EraseMask, Fit, RasterOp, Scene, TextLayer};
use crate::gif_edit::{self, Animation, Frame};
use crate::ingest::{self, Added, IngestError};
use crate::model::{Derived, MediaKind, MemeId, Source};
use crate::store::{Store, StoreError};

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("讀不到這張圖：{0}")]
    MissingBlob(MemeId),
    #[error("圖檔解不開：{0}")]
    Decode(String),
    #[error("畫布太大：{width}×{height}")]
    TooLarge { width: u32, height: u32 },
    #[error(transparent)]
    Image(#[from] image::ImageError),
    #[error(transparent)]
    GifDecode(#[from] gif::DecodingError),
    #[error(transparent)]
    GifEncode(#[from] gif::EncodingError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Ingest(#[from] IngestError),
}

/// 一格的像素上限（約 3300 萬，8K 以內），超過就拒絕，免得一張惡意的圖把記憶體吃光。
const MAX_PIXELS: u64 = 33_000_000;
/// 整段動圖全部影格的像素上限。
const MAX_ANIMATION_PIXELS: u64 = 400_000_000;

/// 照 id 拿原圖的位元組。庫（[`Store`]）與測試用的 `HashMap` 都實作它。
pub trait BlobSource {
    fn load(&self, id: MemeId) -> Result<Vec<u8>, RenderError>;
}

impl BlobSource for HashMap<MemeId, Vec<u8>> {
    fn load(&self, id: MemeId) -> Result<Vec<u8>, RenderError> {
        self.get(&id).cloned().ok_or(RenderError::MissingBlob(id))
    }
}

impl BlobSource for Store {
    fn load(&self, id: MemeId) -> Result<Vec<u8>, RenderError> {
        let meme = self.meme(id)?.ok_or(RenderError::MissingBlob(id))?;
        let path = self.blob_path(&meme.facts.sha256, meme.facts.kind);
        std::fs::read(path).map_err(|_| RenderError::MissingBlob(id))
    }
}

fn check_size(w: u32, h: u32) -> Result<(), RenderError> {
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        Err(RenderError::TooLarge {
            width: w,
            height: h,
        })
    } else {
        Ok(())
    }
}

/// 解成一段動畫；不是 GIF 的就是只有一格、延遲 0 的動畫。
pub fn decode(bytes: &[u8]) -> Result<Animation, RenderError> {
    if gif_edit::is_gif(bytes) {
        let anim = gif_edit::decode(bytes)?;
        let (w, h) = anim.frames[0].image.dimensions();
        check_size(w, h)?;
        if anim.frames.len() as u64 * u64::from(w) * u64::from(h) > MAX_ANIMATION_PIXELS {
            return Err(RenderError::TooLarge {
                width: w,
                height: h,
            });
        }
        return Ok(anim);
    }
    let img = image::load_from_memory(bytes)?;
    check_size(img.width(), img.height())?;
    Ok(Animation {
        frames: vec![Frame {
            image: img.to_rgba8(),
            delay_cs: 0,
        }],
        repeat: Repeat::Infinite,
    })
}

/// 畫好的結果。只有一格的是靜態圖。
#[derive(Debug, Clone, PartialEq)]
pub struct Rendered {
    pub frames: Vec<Frame>,
    pub repeat: Repeat,
}

impl Rendered {
    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1
    }

    pub fn first(&self) -> &RgbaImage {
        &self.frames[0].image
    }
}

/// 畫編輯文件的入口。字型用到才讀，所以同一個 `Renderer` 留著重用。
#[derive(Debug)]
pub struct Renderer {
    fonts: FontBook,
}

impl Renderer {
    pub fn new(fonts: FontBook) -> Renderer {
        Renderer { fonts }
    }

    /// repo 或安裝資料夾裡的 `assets\fonts\`。
    pub fn with_fonts_dir(dir: impl AsRef<Path>) -> Renderer {
        Renderer::new(FontBook::new(dir.as_ref()))
    }

    pub fn fonts(&self) -> &FontBook {
        &self.fonts
    }

    /// 靜態的一張：動圖取第一格（只在其他格出現的字不會畫上去）。
    pub fn render(&self, doc: &EditDoc, src: &dyn BlobSource) -> Result<RgbaImage, RenderError> {
        let base = self.load_base(doc.base(), src)?;
        self.render_frame(&base, &doc.scene(), 0)
    }

    /// 畫某一格（編輯器拖影格條時用）。`index` 超出格數時畫最後一格。
    pub fn render_frame(
        &self,
        base: &Animation,
        scene: &Scene<'_>,
        index: usize,
    ) -> Result<RgbaImage, RenderError> {
        let index = index.min(base.frames.len() - 1);
        let img = apply_raster(base.frames[index].image.clone(), &scene.raster)?;
        let (w, h) = img.dimensions();
        let animated = base.frames.len() > 1;
        let drawn: Vec<_> = scene
            .layers
            .iter()
            .filter(|l| shows(l, index, animated))
            .filter_map(|l| draw_layer(&self.fonts, l, w, h))
            .collect();
        Ok(composite(img, drawn.iter()))
    }

    /// 每一格都畫，延遲照 `Speed` 換算。
    pub fn render_all(&self, doc: &EditDoc, src: &dyn BlobSource) -> Result<Rendered, RenderError> {
        let base = self.load_base(doc.base(), src)?;
        self.render_scene(base, &doc.scene())
    }

    /// 讀底圖。編輯器打開時讀一次留著，之後每次改動用 [`Renderer::render_scene`] 重畫。
    pub fn load_base(&self, base: &Base, src: &dyn BlobSource) -> Result<Animation, RenderError> {
        match base {
            Base::Single { meme } => decode(&src.load(*meme)?),
            Base::Collage(c) => Ok(Animation {
                frames: vec![Frame {
                    image: collage(c, src)?,
                    delay_cs: 0,
                }],
                repeat: Repeat::Infinite,
            }),
        }
    }

    pub fn render_scene(
        &self,
        base: Animation,
        scene: &Scene<'_>,
    ) -> Result<Rendered, RenderError> {
        let mut frames = Vec::with_capacity(base.frames.len());
        let mut layers: Option<Vec<(&TextLayer, Option<LayerPixmap>)>> = None;
        let animated = base.frames.len() > 1;
        for (i, f) in base.frames.into_iter().enumerate() {
            let img = apply_raster(f.image, &scene.raster)?;
            let (w, h) = img.dimensions();
            let drawn = layers.get_or_insert_with(|| {
                scene
                    .layers
                    .iter()
                    .map(|l| (*l, draw_layer(&self.fonts, l, w, h)))
                    .collect()
            });
            let visible = drawn
                .iter()
                .filter(|(l, _)| shows(l, i, animated))
                .filter_map(|(_, p)| p.as_ref());
            frames.push(Frame {
                image: composite(img, visible),
                delay_cs: scene.speed.apply(f.delay_cs),
            });
        }
        Ok(Rendered {
            frames,
            repeat: base.repeat,
        })
    }
}

/// 靜態圖不管影格範圍，每段字都畫。
fn shows(layer: &TextLayer, frame: usize, animated: bool) -> bool {
    !animated
        || layer
            .frames
            .is_none_or(|r| r.contains(u32::try_from(frame).unwrap_or(u32::MAX)))
}

/// 依序套用改像素的操作。
pub fn apply_raster(mut img: RgbaImage, ops: &[RasterOp<'_>]) -> Result<RgbaImage, RenderError> {
    for op in ops {
        img = match op {
            RasterOp::Crop(c) => crop(&img, c)?,
            RasterOp::Erase(m) => {
                erase(&mut img, m);
                img
            }
        };
    }
    Ok(img)
}

/// 去掉遮罩範圍的字，回報補得乾不乾淨（編輯器用它決定要不要提示「背景太複雜」）。
pub fn erase(img: &mut RgbaImage, mask: &EraseMask) -> InpaintReport {
    let unknown = rasterize(mask, img.width(), img.height());
    inpaint(img, &unknown)
}

/// 翻面、轉 90° 是像素搬家（不重新取樣，轉四次會回到原圖）；有微調角度才重新取樣（雙三次）。
pub fn crop(img: &RgbaImage, c: &Crop) -> Result<RgbaImage, RenderError> {
    let mut o = img.clone();
    if c.flip_h {
        imageops::flip_horizontal_in_place(&mut o);
    }
    if c.flip_v {
        imageops::flip_vertical_in_place(&mut o);
    }
    o = match c.quarter_turns {
        1 => imageops::rotate90(&o),
        2 => imageops::rotate180(&o),
        3 => imageops::rotate270(&o),
        _ => o,
    };
    let (w, h) = (o.width() as f32, o.height() as f32);
    let r = c.rect;
    let x0 = (r.x.get() * w).round();
    let y0 = (r.y.get() * h).round();
    let x1 = ((r.x.get() + r.w.get()) * w).round().min(w);
    let y1 = ((r.y.get() + r.h.get()) * h).round().min(h);
    let (cw, ch) = (((x1 - x0) as u32).max(1), ((y1 - y0) as u32).max(1));
    let (x0, y0) = (
        (x0 as u32).min(o.width() - 1),
        (y0 as u32).min(o.height() - 1),
    );
    let (cw, ch) = (cw.min(o.width() - x0), ch.min(o.height() - y0));

    let angle = c.angle.get();
    if angle == 0.0 {
        return Ok(imageops::crop_imm(&o, x0, y0, cw, ch).to_image());
    }
    let theta = angle.to_radians();
    let (sin, cos) = (theta.sin().abs(), theta.cos().abs());
    let cover = ((w * cos + h * sin) / w).max((w * sin + h * cos) / h);
    let src = to_pixmap(&o);
    let mut dst = Pixmap::new(cw, ch).ok_or(RenderError::TooLarge {
        width: cw,
        height: ch,
    })?;
    let ts = Transform::from_translate(-(x0 as f32), -(y0 as f32))
        .pre_translate(w / 2.0, h / 2.0)
        .pre_rotate(angle)
        .pre_scale(cover, cover)
        .pre_translate(-w / 2.0, -h / 2.0);
    let paint = PixmapPaint {
        quality: FilterQuality::Bicubic,
        ..PixmapPaint::default()
    };
    dst.draw_pixmap(0, 0, src.as_ref(), &paint, ts, None);
    Ok(from_pixmap(&dst))
}

/// 每格的像素範圍 `(x, y, w, h)`。外框與格間都是 `gap`。
pub fn cell_rects(c: &Collage) -> Vec<(u32, u32, u32, u32)> {
    let edge = |f: f32, side: u32| -> u32 {
        let gap = c.gap as f32;
        (gap + f * (side as f32 - gap)).round() as u32
    };
    c.layout
        .slots()
        .iter()
        .map(|[fx0, fy0, fx1, fy1]| {
            let (x0, y0) = (edge(*fx0, c.width), edge(*fy0, c.height));
            let (x1, y1) = (
                edge(*fx1, c.width).saturating_sub(c.gap),
                edge(*fy1, c.height).saturating_sub(c.gap),
            );
            (
                x0,
                y0,
                x1.saturating_sub(x0).max(1),
                y1.saturating_sub(y0).max(1),
            )
        })
        .collect()
}

/// 拼圖：每格的圖照 `fit` 等比縮放（再乘 `zoom`），用 `pan` 決定放在格子的哪裡；超出格子的裁掉，
/// 塞不滿的地方露出底色。動圖取第一格。
fn collage(c: &Collage, src: &dyn BlobSource) -> Result<RgbaImage, RenderError> {
    let mut canvas = RgbaImage::from_pixel(c.width, c.height, image::Rgba(c.bg.0));
    for (cell, (x, y, cw, ch)) in c.cells.iter().zip(cell_rects(c)) {
        let Some(cell) = cell else {
            continue;
        };
        let img = decode(&src.load(cell.meme)?)?.frames.swap_remove(0).image;
        let (iw, ih) = (img.width() as f32, img.height() as f32);
        let area = [cw as f32, ch as f32];
        let s = cell.scale(area, [iw, ih]);
        let (sw, sh) = (
            ((iw * s).round() as u32).max(1),
            ((ih * s).round() as u32).max(1),
        );
        // 蓋滿時捨入可能少一個像素，夾到格子大小才不會在邊上露出一條底色。
        let (sw, sh) = match cell.fit {
            Fit::Cover => (sw.max(cw), sh.max(ch)),
            Fit::Contain => (sw, sh),
        };
        let [ox, oy] = cell.offset(area, [sw as f32, sh as f32]);
        let (ox, oy) = (ox.round() as i64, oy.round() as i64);
        let (sx, sy) = ((-ox).max(0) as u32, (-oy).max(0) as u32);
        let (dx, dy) = (ox.max(0) as u32, oy.max(0) as u32);
        let w = sw.saturating_sub(sx).min(cw.saturating_sub(dx));
        let h = sh.saturating_sub(sy).min(ch.saturating_sub(dy));
        if w == 0 || h == 0 {
            continue;
        }
        let scaled = imageops::resize(&img, sw, sh, FilterType::Triangle);
        let part = imageops::crop_imm(&scaled, sx, sy, w, h);
        imageops::overlay(
            &mut canvas,
            &part.to_image(),
            i64::from(x + dx),
            i64::from(y + dy),
        );
    }
    Ok(canvas)
}

fn composite<'a>(img: RgbaImage, layers: impl Iterator<Item = &'a LayerPixmap>) -> RgbaImage {
    let mut layers = layers.peekable();
    if layers.peek().is_none() {
        return img;
    }
    let mut pm = to_pixmap(&img);
    for l in layers {
        pm.draw_pixmap(
            l.x,
            l.y,
            l.pixmap.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    from_pixmap(&pm)
}

fn to_pixmap(img: &RgbaImage) -> Pixmap {
    let mut pm = Pixmap::new(img.width(), img.height()).expect("尺寸檢查過");
    for (d, s) in pm.pixels_mut().iter_mut().zip(img.pixels()) {
        let [r, g, b, a] = s.0;
        *d = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
    }
    pm
}

fn from_pixmap(pm: &Pixmap) -> RgbaImage {
    let mut img = RgbaImage::new(pm.width(), pm.height());
    for (d, s) in img.pixels_mut().zip(pm.pixels()) {
        let c = PremultipliedColorU8::demultiply(s);
        d.0 = [c.red(), c.green(), c.blue(), c.alpha()];
    }
    img
}

/// 另存的格式。`Auto`：會動的存 GIF，其他存 PNG。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SaveFormat {
    #[default]
    Auto,
    Png,
    Jpeg,
}

/// 編碼好的成品。
pub struct Encoded {
    pub bytes: Vec<u8>,
    pub kind: MediaKind,
    pub width: u32,
    pub height: u32,
    /// 拿來算 pHash 的那一格。
    pub still: RgbaImage,
}

pub fn encode(rendered: Rendered, format: SaveFormat) -> Result<Encoded, RenderError> {
    encode_with(rendered, format, &mut |_| {})
}

/// 另存走到哪一步（畫面上的「GIF 編碼中 62%」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveStep {
    /// 畫字、套裁切與去字。
    Rendering,
    /// 動圖寫完第幾格（已寫, 總格數）。
    Encoding { done: usize, total: usize },
    /// 寫進庫（原圖檔、縮圖、日誌）。
    Storing,
}

/// 同 [`encode`]，動圖每寫完一格回報一次。
pub fn encode_with(
    rendered: Rendered,
    format: SaveFormat,
    progress: &mut dyn FnMut(SaveStep),
) -> Result<Encoded, RenderError> {
    let (width, height) = rendered.first().dimensions();
    if rendered.is_animated() && format == SaveFormat::Auto {
        let bytes =
            gif_edit::encode_with(&rendered.frames, rendered.repeat, &mut |done, total| {
                progress(SaveStep::Encoding { done, total })
            })?;
        let still = rendered.frames.into_iter().next().expect("至少一格").image;
        return Ok(Encoded {
            bytes,
            kind: MediaKind::Gif,
            width,
            height,
            still,
        });
    }
    let still = rendered.frames.into_iter().next().expect("至少一格").image;
    let mut bytes = Vec::new();
    let kind = if format == SaveFormat::Jpeg {
        let rgb = image::DynamicImage::ImageRgba8(still.clone()).to_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 92).write_image(
            &rgb,
            width,
            height,
            image::ExtendedColorType::Rgb8,
        )?;
        MediaKind::Jpeg
    } else {
        PngEncoder::new_with_quality(
            Cursor::new(&mut bytes),
            CompressionType::Fast,
            PngFilter::Adaptive,
        )
        .write_image(&still, width, height, image::ExtendedColorType::Rgba8)?;
        MediaKind::Png
    };
    Ok(Encoded {
        bytes,
        kind,
        width,
        height,
        still,
    })
}

/// 另存：畫 → 編碼 → 寫進庫的 blobs（先寫 `.part` 再改名；同內容的檔已經在就不重寫）→ 記一筆 `AddMeme`，
/// `derived_from` 帶來源與整份編輯文件，之後打開這張還能接著改。原圖不動。
///
/// 走 `ingest::add_derived`：跟收圖同一條路，所以有縮圖、sha256 去重、同一套 pHash。
/// 回傳 `Added` 原樣，編輯器才能對「新的」「一模一樣的已經在庫裡」「很像的」各給一句提示。
pub fn save_edit(
    store: &mut Store,
    renderer: &Renderer,
    doc: &EditDoc,
    format: SaveFormat,
) -> Result<Added, RenderError> {
    save_edit_with(store, renderer, doc, format, &mut |_| {})
}

/// 同 [`save_edit`]，一路回報走到哪一步（給背景另存的進度）。
pub fn save_edit_with(
    store: &mut Store,
    renderer: &Renderer,
    doc: &EditDoc,
    format: SaveFormat,
    progress: &mut dyn FnMut(SaveStep),
) -> Result<Added, RenderError> {
    progress(SaveStep::Rendering);
    let rendered = renderer.render_all(doc, store)?;
    let encoded = encode_with(rendered, format, progress)?;
    progress(SaveStep::Storing);
    let derived = Derived {
        from: doc.base().primary(),
        edit_doc: doc.clone(),
    };
    Ok(ingest::add_derived(
        store,
        &encoded.bytes,
        Source::Editor,
        Some(derived),
    )?)
}

#[cfg(test)]
mod tests;
