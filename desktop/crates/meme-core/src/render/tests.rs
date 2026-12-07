use std::collections::HashMap;
use std::io::Cursor;

use image::{Rgba, RgbaImage};
use sha2::Digest;

use super::*;
use crate::edit::{
    Align, Aspect, Cell, EditOp, EditSession, Finite, FontId, FrameRange, LayerId, Layout, NRect,
    Point, Rgba as Color, Speed, Stroke, TextStyle,
};
use crate::gif_edit::encode as encode_gif;
use crate::model::{MemeFacts, Op, PHash, Sha256, Source, Time};

fn fonts_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../assets/fonts")
}

fn renderer() -> Renderer {
    Renderer::with_fonts_dir(fonts_dir())
}

fn meme(n: u128) -> MemeId {
    MemeId::from_parts(1_765_000_000_000, n)
}

/// 斜向漸層，顏色刻意避開接近白與接近黑，去字的測試才分得出「原字的顏色」。
fn gradient(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| {
        let t = (x as f32 / w as f32 + y as f32 / h as f32) / 2.0;
        let lerp = |a: f32, b: f32| (a + (b - a) * t).round() as u8;
        Rgba([lerp(40.0, 200.0), lerp(90.0, 130.0), lerp(170.0, 60.0), 255])
    })
}

/// 有紋理的「照片底」：固定種子的雜訊疊在漸層上。
fn textured(w: u32, h: u32) -> RgbaImage {
    let mut img = gradient(w, h);
    let mut s: u32 = 0x1234_5678;
    for p in img.pixels_mut() {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        let n = (s % 61) as i32 - 30;
        for c in 0..3 {
            p[c] = (i32::from(p[c]) + n).clamp(0, 255) as u8;
        }
    }
    img
}

fn png(img: &RgbaImage) -> Vec<u8> {
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn blobs(items: &[(MemeId, Vec<u8>)]) -> HashMap<MemeId, Vec<u8>> {
    items.iter().cloned().collect()
}

fn layer(id: u32, text: &str) -> TextLayer {
    TextLayer::new(LayerId(id), text)
}

fn hash(img: &RgbaImage) -> [u8; 32] {
    let mut h = sha2::Sha256::new();
    h.update(img.width().to_le_bytes());
    h.update(img.height().to_le_bytes());
    h.update(img.as_raw());
    h.finalize().into()
}

#[test]
fn the_same_doc_renders_to_the_same_bits_twice() {
    let src = blobs(&[(meme(1), png(&gradient(320, 240)))]);
    let mut top = layer(0, "老闆說下班前\n再開個短會");
    top.pos = Point::new(0.5, 0.2).unwrap();
    let mut boxed = layer(1, "我已經下班了");
    boxed.font = FontId::Round;
    boxed.style = TextStyle::Box;
    boxed.color = Color::opaque(0xFF, 0xD6, 0x0A);
    boxed.rotation = Finite::new(-8.0).unwrap();
    boxed.shadow = true;
    boxed.pos = Point::new(0.5, 0.75).unwrap();
    let doc = EditDoc::new(
        Base::Single { meme: meme(1) },
        vec![
            EditOp::Crop(Crop {
                angle: Finite::new(7.5).unwrap(),
                rect: NRect::new(0.05, 0.05, 0.9, 0.9).unwrap(),
                ..Crop::identity()
            }),
            EditOp::Erase(EraseMask {
                rects: vec![NRect::new(0.4, 0.4, 0.2, 0.2).unwrap()],
                strokes: vec![],
            }),
            EditOp::AddText(top),
            EditOp::AddText(boxed),
        ],
    )
    .unwrap();
    let r = renderer();
    let a = r.render(&doc, &src).unwrap();
    let b = renderer().render(&doc, &src).unwrap();
    assert_eq!(hash(&a), hash(&b));
    assert_ne!(a, gradient(320, 240), "真的畫了東西");
}

#[test]
fn undoing_everything_gives_back_the_original() {
    let original = gradient(200, 150);
    let src = blobs(&[(meme(1), png(&original))]);
    let mut s = EditSession::new(Base::Single { meme: meme(1) }).unwrap();
    s.push(EditOp::AddText(layer(0, "加班"))).unwrap();
    s.push(EditOp::Crop(Crop {
        quarter_turns: 1,
        rect: NRect::new(0.0, 0.0, 0.5, 1.0).unwrap(),
        ..Crop::identity()
    }))
    .unwrap();
    s.push(EditOp::Erase(EraseMask {
        rects: vec![NRect::new(0.1, 0.1, 0.3, 0.3).unwrap()],
        strokes: vec![],
    }))
    .unwrap();
    let r = renderer();
    assert_ne!(r.render(&s.doc(), &src).unwrap(), original);
    while s.undo() {}
    assert_eq!(r.render(&s.doc(), &src).unwrap(), original);
}

#[test]
fn four_quarter_turns_give_back_the_original_and_compose_with_a_crop() {
    let original = textured(97, 61);
    let quarter = || {
        EditOp::Crop(Crop {
            quarter_turns: 1,
            ..Crop::identity()
        })
    };
    let r = renderer();
    let src = blobs(&[(meme(1), png(&original))]);
    let doc = |ops: Vec<EditOp>| EditDoc::new(Base::Single { meme: meme(1) }, ops).unwrap();
    let turned = r.render(&doc(vec![quarter(); 4]), &src).unwrap();
    assert_eq!(turned, original);
    let one = r.render(&doc(vec![quarter()]), &src).unwrap();
    assert_eq!(one.dimensions(), (61, 97));
    assert_eq!(
        one.get_pixel(60, 0),
        original.get_pixel(0, 0),
        "順時針：左上角轉到右上角"
    );

    let cut = EditOp::Crop(Crop {
        rect: NRect::new(0.25, 0.1, 0.5, 0.6).unwrap(),
        aspect: Aspect::Free,
        ..Crop::identity()
    });
    let mut ops = vec![cut.clone()];
    ops.extend(vec![quarter(); 4]);
    let crop_then_turn = r.render(&doc(ops), &src).unwrap();
    let crop_only = r.render(&doc(vec![cut]), &src).unwrap();
    assert_eq!(crop_then_turn, crop_only);
    assert_eq!(crop_only.dimensions(), (49, 37), "97×0.5、61×0.6 四捨五入");
    assert_eq!(
        crop_only.get_pixel(0, 0),
        original.get_pixel(24, 6),
        "左上角從 (round(97×0.25), round(61×0.1)) 開始"
    );
}

#[test]
fn flips_mirror_pixels_exactly() {
    let original = textured(40, 30);
    let src = blobs(&[(meme(1), png(&original))]);
    let doc = EditDoc::new(
        Base::Single { meme: meme(1) },
        vec![EditOp::Crop(Crop {
            flip_h: true,
            flip_v: true,
            ..Crop::identity()
        })],
    )
    .unwrap();
    let out = renderer().render(&doc, &src).unwrap();
    assert_eq!(out.get_pixel(0, 0), original.get_pixel(39, 29));
}

#[test]
fn straightening_never_shows_empty_corners() {
    let src = blobs(&[(meme(1), png(&gradient(160, 90)))]);
    for angle in [-45.0, -12.0, 3.0, 45.0] {
        let doc = EditDoc::new(
            Base::Single { meme: meme(1) },
            vec![EditOp::Crop(Crop {
                angle: Finite::new(angle).unwrap(),
                ..Crop::identity()
            })],
        )
        .unwrap();
        let out = renderer().render(&doc, &src).unwrap();
        assert_eq!(out.dimensions(), (160, 90), "畫布尺寸不變");
        for (x, y) in [(0, 0), (159, 0), (0, 89), (159, 89)] {
            assert_eq!(
                out.get_pixel(x, y)[3],
                255,
                "角度 {angle} 的角落 ({x},{y}) 不能是空的"
            );
        }
    }
}

/// 6 格、每格背景不同、第 2 格之後只寫部分影格的 GIF。
fn sample_gif(w: u32, h: u32, delays: &[u16]) -> Vec<u8> {
    let frames: Vec<Frame> = delays
        .iter()
        .enumerate()
        .map(|(i, d)| Frame {
            image: RgbaImage::from_fn(w, h, |x, y| {
                let k = i as u32 * 37;
                Rgba([
                    ((x * 255 / w + k) % 256) as u8,
                    ((y * 255 / h + 2 * k) % 256) as u8,
                    (128 + i as u32 * 20) as u8,
                    255,
                ])
            }),
            delay_cs: *d,
        })
        .collect();
    encode_gif(&frames, Repeat::Infinite).unwrap()
}

#[test]
fn gif_text_only_on_its_frames_and_delays_follow_speed() {
    let delays = [8, 10, 6, 12, 4, 20];
    let src = blobs(&[(meme(7), sample_gif(120, 90, &delays))]);
    let mut t = layer(0, "準備衝刺");
    t.frames = Some(FrameRange { start: 2, end: 4 });
    let base = Base::Single { meme: meme(7) };
    let r = renderer();
    let plain = r
        .render_all(&EditDoc::new(base.clone(), vec![]).unwrap(), &src)
        .unwrap();
    let with_text = r
        .render_all(
            &EditDoc::new(base.clone(), vec![EditOp::AddText(t.clone())]).unwrap(),
            &src,
        )
        .unwrap();
    assert_eq!(with_text.frames.len(), 6);
    for (i, (a, b)) in plain.frames.iter().zip(&with_text.frames).enumerate() {
        assert_eq!(a.delay_cs, delays[i], "延遲保留");
        assert_eq!(b.delay_cs, delays[i]);
        let differs = a.image != b.image;
        assert_eq!(differs, (2..4).contains(&i), "第 {i} 格有沒有字");
    }

    let fast = r
        .render_all(
            &EditDoc::new(
                base,
                vec![
                    EditOp::AddText(t),
                    EditOp::Speed {
                        speed: Speed::Double,
                    },
                ],
            )
            .unwrap(),
            &src,
        )
        .unwrap();
    let got: Vec<u16> = fast.frames.iter().map(|f| f.delay_cs).collect();
    assert_eq!(got, [4, 5, 3, 6, 2, 10], "2× 延遲減半");
    assert_eq!(
        fast.frames[3].image, with_text.frames[3].image,
        "速度不改畫面"
    );

    let bytes = gif_edit::encode(&fast.frames, fast.repeat).unwrap();
    let back = gif_edit::decode(&bytes).unwrap();
    let got: Vec<u16> = back.frames.iter().map(|f| f.delay_cs).collect();
    assert_eq!(got, [4, 5, 3, 6, 2, 10], "編碼後延遲還在");
}

#[test]
fn frame_ranges_apply_to_gifs_only_and_previews_match_the_saved_frames() {
    let src = blobs(&[
        (meme(7), sample_gif(120, 90, &[8, 10, 6, 12])),
        (meme(1), png(&gradient(120, 90))),
    ]);
    let mut late = layer(0, "晚一點");
    late.frames = Some(FrameRange { start: 2, end: 4 });
    let r = renderer();
    let gif_doc = EditDoc::new(
        Base::Single { meme: meme(7) },
        vec![EditOp::AddText(late.clone())],
    )
    .unwrap();
    let all = r.render_all(&gif_doc, &src).unwrap();
    let base = r.load_base(gif_doc.base(), &src).unwrap();
    for i in 0..4 {
        assert_eq!(
            r.render_frame(&base, &gif_doc.scene(), i).unwrap(),
            all.frames[i].image,
            "預覽第 {i} 格跟另存的一樣"
        );
    }
    assert_eq!(
        r.render(&gif_doc, &src).unwrap(),
        base.frames[0].image,
        "第一格沒有字"
    );

    let still = |ops: Vec<EditOp>| {
        r.render(
            &EditDoc::new(Base::Single { meme: meme(1) }, ops).unwrap(),
            &src,
        )
        .unwrap()
    };
    let mut everywhere = late.clone();
    everywhere.frames = None;
    assert_eq!(
        still(vec![EditOp::AddText(late)]),
        still(vec![EditOp::AddText(everywhere)]),
        "靜態圖不管影格範圍"
    );
}

/// 漸層底上的白字黑邊，畫字也用正式的畫法。回傳圖與字塊在畫布上的範圍（比例）。
fn gradient_with_caption(w: u32, h: u32) -> (RgbaImage, NRect) {
    let src = blobs(&[(meme(1), png(&gradient(w, h)))]);
    let mut t = layer(0, "老闆說下班前");
    t.size = Finite::new(0.12).unwrap();
    t.pos = Point::new(0.5, 0.5).unwrap();
    let img = renderer()
        .render(
            &EditDoc::new(Base::Single { meme: meme(1) }, vec![EditOp::AddText(t)]).unwrap(),
            &src,
        )
        .unwrap();
    let plain = gradient(w, h);
    let diff: Vec<(u32, u32)> = img
        .enumerate_pixels()
        .filter(|(x, y, p)| *p != plain.get_pixel(*x, *y))
        .map(|(x, y, _)| (x, y))
        .collect();
    let (x0, x1) = (
        diff.iter().map(|p| p.0).min().unwrap(),
        diff.iter().map(|p| p.0).max().unwrap(),
    );
    let (y0, y1) = (
        diff.iter().map(|p| p.1).min().unwrap(),
        diff.iter().map(|p| p.1).max().unwrap(),
    );
    let rect = NRect::new(
        x0 as f32 / w as f32,
        y0 as f32 / h as f32,
        (x1 - x0 + 1) as f32 / w as f32,
        (y1 - y0 + 1) as f32 / h as f32,
    )
    .unwrap();
    (img, rect)
}

fn near_white(p: &Rgba<u8>) -> bool {
    p[0] > 225 && p[1] > 225 && p[2] > 225
}

fn near_black(p: &Rgba<u8>) -> bool {
    p[0] < 30 && p[1] < 30 && p[2] < 30
}

#[test]
fn erased_text_leaves_no_trace_of_its_colors_on_a_gradient() {
    let (w, h) = (360, 240);
    let (captioned, rect) = gradient_with_caption(w, h);
    let in_rect = |x: u32, y: u32| {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        fx >= rect.x.get()
            && fx <= rect.x.get() + rect.w.get()
            && fy >= rect.y.get()
            && fy <= rect.y.get() + rect.h.get()
    };
    let (white, black) = captioned
        .enumerate_pixels()
        .filter(|(x, y, _)| in_rect(*x, *y))
        .fold((0, 0), |(w, b), (_, _, p)| {
            (
                w + usize::from(near_white(p)),
                b + usize::from(near_black(p)),
            )
        });
    assert!(
        white > 200 && black > 200,
        "前提：測試圖真的有白字黑邊（{white}、{black}）"
    );

    let mut erased = captioned.clone();
    let report = erase(
        &mut erased,
        &EraseMask {
            rects: vec![rect],
            strokes: vec![],
        },
    );
    assert!(report.clean(), "漸層底補得乾淨：{report:?}");
    let truth = gradient(w, h);
    let mut err = 0u64;
    let mut n = 0u64;
    for (x, y, p) in erased.enumerate_pixels() {
        if in_rect(x, y) {
            assert!(
                !near_white(p) && !near_black(p),
                "({x},{y}) 還有原字的顏色 {p:?}"
            );
            for c in 0..3 {
                err += u64::from(p[c].abs_diff(truth.get_pixel(x, y)[c]));
                n += 1;
            }
        }
    }
    let mean = err as f64 / n as f64;
    assert!(mean < 3.0, "補回的漸層跟原本差不多（平均每色差 {mean:.2}）");
}

#[test]
fn brush_strokes_erase_too_and_textured_backgrounds_are_flagged() {
    let mut img = textured(200, 200);
    for x in 60..140 {
        for y in 95..105 {
            img.put_pixel(x, y, Rgba([255, 255, 255, 255]));
        }
    }
    let report = erase(
        &mut img,
        &EraseMask {
            rects: vec![],
            strokes: vec![Stroke {
                radius: Finite::new(0.04).unwrap(),
                points: vec![Point::new(0.3, 0.5).unwrap(), Point::new(0.7, 0.5).unwrap()],
            }],
        },
    );
    assert!(!report.clean(), "雜訊底要提示背景太複雜：{report:?}");
    for x in 60..140 {
        assert!(!near_white(img.get_pixel(x, 100)), "筆刷塗過的白線要不見");
    }
}

#[test]
fn collage_cells_land_where_the_layout_says() {
    let colors = [
        [220, 40, 40, 255],
        [40, 160, 60, 255],
        [40, 80, 220, 255],
        [230, 200, 30, 255],
    ];
    let shapes = [(300, 200), (120, 400), (500, 500), (80, 60)];
    let items: Vec<(MemeId, Vec<u8>)> = (0..4)
        .map(|i| {
            let (w, h) = shapes[i];
            (
                meme(i as u128 + 1),
                png(&RgbaImage::from_pixel(w, h, Rgba(colors[i]))),
            )
        })
        .collect();
    let src = blobs(&items);
    let ids: Vec<MemeId> = items.iter().map(|(id, _)| *id).collect();
    for layout in Layout::ALL {
        let mut c = Collage::new(layout, &ids);
        c.width = 900;
        c.height = 600;
        c.gap = 10;
        c.bg = Color::opaque(1, 2, 3);
        for cell in c.cells.iter_mut().flatten() {
            cell.fit = Fit::Cover;
        }
        let rects = cell_rects(&c);
        assert_eq!(rects.len(), layout.slots().len());
        let doc = EditDoc::new(Base::Collage(c.clone()), vec![]).unwrap();
        let out = renderer().render(&doc, &src).unwrap();
        assert_eq!(out.dimensions(), (900, 600), "{layout:?}");
        for (i, (x, y, w, h)) in rects.iter().enumerate() {
            assert_eq!(
                out.get_pixel(x + w / 2, y + h / 2).0,
                colors[i],
                "{layout:?} 第 {i} 格"
            );
            assert_eq!(out.get_pixel(*x, *y).0, colors[i]);
            assert_eq!(out.get_pixel(x + w - 1, y + h - 1).0, colors[i]);
            assert_eq!(
                out.get_pixel(x - 1, *y).0,
                [1, 2, 3, 255],
                "{layout:?} 第 {i} 格左邊是間距"
            );
            assert_eq!(out.get_pixel(*x, y - 1).0, [1, 2, 3, 255]);
        }
        assert_eq!(out.get_pixel(0, 0).0, [1, 2, 3, 255], "外框也是間距");
        for a in 0..rects.len() {
            for b in a + 1..rects.len() {
                let (ra, rb) = (rects[a], rects[b]);
                let apart = ra.0 + ra.2 + 10 <= rb.0
                    || rb.0 + rb.2 + 10 <= ra.0
                    || ra.1 + ra.3 + 10 <= rb.1
                    || rb.1 + rb.3 + 10 <= ra.1;
                assert!(apart, "{layout:?} 第 {a}、{b} 格之間至少隔一個間距");
            }
        }
    }
}

#[test]
fn collage_pan_chooses_which_part_of_a_cell_shows() {
    let stripes = RgbaImage::from_fn(400, 100, |x, _| {
        if x < 200 {
            Rgba([255, 0, 0, 255])
        } else {
            Rgba([0, 0, 255, 255])
        }
    });
    let src = blobs(&[(meme(1), png(&stripes)), (meme(2), png(&stripes))]);
    let mut c = Collage::new(Layout::Side2, &[meme(1), meme(2)]);
    c.cells[0] = Some(Cell {
        fit: Fit::Cover,
        pan: Point::new(-1.0, 0.0).unwrap(),
        ..Cell::new(meme(1))
    });
    c.cells[1] = Some(Cell {
        fit: Fit::Cover,
        pan: Point::new(1.0, 0.0).unwrap(),
        ..Cell::new(meme(2))
    });
    let out = renderer()
        .render(
            &EditDoc::new(Base::Collage(c.clone()), vec![]).unwrap(),
            &src,
        )
        .unwrap();
    let rects = cell_rects(&c);
    let center = |i: usize| {
        let (x, y, w, h) = rects[i];
        out.get_pixel(x + w / 2, y + h / 2).0
    };
    assert_eq!(center(0), [255, 0, 0, 255], "pan -1 露出左邊");
    assert_eq!(center(1), [0, 0, 255, 255], "pan 1 露出右邊");
}

#[test]
fn contain_keeps_the_captions_and_cover_cuts_them() {
    let yellow = [250, 210, 20, 255];
    let green = [30, 150, 70, 255];
    let captioned = RgbaImage::from_fn(300, 300, |_, y| {
        Rgba(if !(30..270).contains(&y) {
            yellow
        } else {
            green
        })
    });
    let src = blobs(&[(meme(1), png(&captioned)), (meme(2), png(&captioned))]);
    let mut c = Collage::new(Layout::Stack2, &[meme(1), meme(2)]);
    c.width = 900;
    c.height = 600;
    c.gap = 10;
    c.bg = Color::opaque(1, 2, 3);
    c.cells[1].as_mut().unwrap().fit = Fit::Cover;
    let out = renderer()
        .render(
            &EditDoc::new(Base::Collage(c.clone()), vec![]).unwrap(),
            &src,
        )
        .unwrap();
    let rects = cell_rects(&c);
    let (x, y, w, h) = rects[0];
    let mid = x + w / 2;
    assert_eq!(out.get_pixel(mid, y + 2).0, yellow, "上面的字幕整條在");
    assert_eq!(out.get_pixel(mid, y + h - 3).0, yellow, "下面的字幕整條在");
    assert_eq!(
        out.get_pixel(x + 2, y + h / 2).0,
        [1, 2, 3, 255],
        "左右塞不滿的地方是底色"
    );
    assert_eq!(out.get_pixel(x + w - 3, y + h / 2).0, [1, 2, 3, 255]);
    let (x, y, w, h) = rects[1];
    assert_eq!(
        out.get_pixel(x + w / 2, y + 2).0,
        green,
        "蓋滿就把上面的字幕裁掉"
    );
    assert_eq!(
        out.get_pixel(x + 2, y + h / 2).0,
        green,
        "蓋滿時格子裡沒有底色"
    );
}

#[test]
fn text_is_centered_on_its_position_and_scales_with_the_canvas() {
    let bg = RgbaImage::from_pixel(400, 300, Rgba([0, 0, 0, 255]));
    let src = blobs(&[(meme(1), png(&bg))]);
    let mut t = layer(0, "中");
    t.style = TextStyle::Plain;
    t.pos = Point::new(0.25, 0.5).unwrap();
    t.align = Align::Center;
    let out = renderer()
        .render(
            &EditDoc::new(Base::Single { meme: meme(1) }, vec![EditOp::AddText(t)]).unwrap(),
            &src,
        )
        .unwrap();
    let lit: Vec<(u32, u32)> = out
        .enumerate_pixels()
        .filter(|(_, _, p)| p[0] > 128)
        .map(|(x, y, _)| (x, y))
        .collect();
    assert!(!lit.is_empty(), "字有畫出來（字型讀得到）");
    let cx = lit.iter().map(|p| f64::from(p.0)).sum::<f64>() / lit.len() as f64;
    let cy = lit.iter().map(|p| f64::from(p.1)).sum::<f64>() / lit.len() as f64;
    assert!((cx - 100.0).abs() < 4.0, "水平中心 {cx}");
    assert!((cy - 150.0).abs() < 6.0, "垂直中心 {cy}");
    let height = lit.iter().map(|p| p.1).max().unwrap() - lit.iter().map(|p| p.1).min().unwrap();
    assert!(
        (16..=26).contains(&height),
        "字高約短邊 300 的 8%（24px）× 字身比例：{height}"
    );
}

#[test]
fn every_font_draws_chinese_glyphs() {
    let r = renderer();
    for font in FontId::ALL {
        assert!(r.fonts().available(font), "{font:?} 讀不到");
        let mut t = layer(0, "準時下班 OK");
        t.font = font;
        let laid = lay_out(r.fonts(), &t, 600, 600);
        let path = laid.glyphs.expect("有字形");
        assert!(
            path.bounds().width() > 100.0,
            "{font:?} 的字太窄，可能是缺字的方框"
        );
    }
}

#[test]
fn long_lines_wrap_inside_the_canvas() {
    let r = renderer();
    let t = layer(0, "這是一段很長很長很長很長很長很長很長很長很長很長的字");
    let laid = lay_out(r.fonts(), &t, 500, 500);
    assert!(laid.lines.len() >= 2, "要自動換行");
    assert!(
        laid.width <= 0.9 * 500.0 + 0.5,
        "每行不超過畫布寬的 90%：{}",
        laid.width
    );
}

fn library_with(img_bytes: &[u8], kind: MediaKind) -> (tempfile::TempDir, Store, MemeId) {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::init(dir.path()).unwrap();
    let sha = Sha256::of(img_bytes);
    let path = store.blob_path(&sha, kind);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, img_bytes).unwrap();
    let id = meme(42);
    let decoded = decode(img_bytes).unwrap();
    let (w, h) = decoded.frames[0].image.dimensions();
    store
        .record(
            Op::AddMeme(MemeFacts {
                id,
                sha256: sha,
                phash: PHash(0),
                kind,
                width: w,
                height: h,
                bytes: img_bytes.len() as u64,
                added_at: Time(1),
                source: Source::File {
                    path: "test.png".into(),
                },
                derived_from: None,
            }),
            Time(1),
        )
        .unwrap();
    (dir, store, id)
}

#[test]
fn save_edit_writes_a_new_blob_and_links_it_to_the_original() {
    let original = png(&gradient(240, 160));
    let (dir, mut store, id) = library_with(&original, MediaKind::Png);
    let mut t = layer(0, "準時下班");
    t.color = Color::opaque(0xFF, 0xD6, 0x0A);
    let doc = EditDoc::new(
        Base::Single { meme: id },
        vec![
            EditOp::AddText(t),
            EditOp::Crop(Crop {
                rect: NRect::new(0.0, 0.0, 160.0 / 240.0, 1.0).unwrap(),
                aspect: Aspect::Square,
                ..Crop::identity()
            }),
        ],
    )
    .unwrap();
    let r = renderer();
    let added = save_edit(&mut store, &r, &doc, SaveFormat::Auto).unwrap();
    assert!(
        matches!(added, Added::New(_)),
        "第一次另存是新的一張：{added:?}"
    );
    let new_id = added.id();
    drop(store);

    let store = Store::open(dir.path()).unwrap();
    let m = store.meme(new_id).unwrap().expect("新圖在庫裡");
    assert_eq!(m.facts.kind, MediaKind::Png);
    assert_eq!((m.facts.width, m.facts.height), (160, 160), "裁成 1:1");
    assert_eq!(m.facts.source, Source::Editor);
    let derived = m.facts.derived_from.expect("記得從哪張改的");
    assert_eq!(derived.from, id);
    assert_eq!(
        derived.edit_doc, doc,
        "重開庫之後編輯文件還在，可以再打開來改"
    );
    let saved = std::fs::read(store.blob_path(&m.facts.sha256, m.facts.kind)).unwrap();
    assert_eq!(Sha256::of(&saved), m.facts.sha256);
    assert_eq!(
        image::load_from_memory(&saved).unwrap().to_rgba8(),
        r.render(&doc, &store).unwrap(),
        "存出來的 PNG 跟預覽逐像素相同"
    );
    let orig = store.meme(id).unwrap().unwrap();
    assert_eq!(
        std::fs::read(store.blob_path(&orig.facts.sha256, orig.facts.kind)).unwrap(),
        original,
        "原圖不動"
    );
}

#[test]
fn save_edit_keeps_gifs_animated() {
    let delays = [8, 10, 6, 12];
    let gif_bytes = sample_gif(96, 64, &delays);
    let (_dir, mut store, id) = library_with(&gif_bytes, MediaKind::Gif);
    let doc = EditDoc::new(
        Base::Single { meme: id },
        vec![
            EditOp::AddText(layer(0, "五點五十九分")),
            EditOp::Speed { speed: Speed::Half },
        ],
    )
    .unwrap();
    let new_id = save_edit(&mut store, &renderer(), &doc, SaveFormat::Auto)
        .unwrap()
        .id();
    let m = store.meme(new_id).unwrap().unwrap();
    assert_eq!(m.facts.kind, MediaKind::Gif);
    let back =
        gif_edit::decode(&std::fs::read(store.blob_path(&m.facts.sha256, m.facts.kind)).unwrap())
            .unwrap();
    let got: Vec<u16> = back.frames.iter().map(|f| f.delay_cs).collect();
    assert_eq!(got, [16, 20, 12, 24], "0.5× 延遲加倍，格數不變");
}

#[test]
fn saving_reports_each_step_and_every_gif_frame_in_order() {
    let gif_bytes = sample_gif(48, 32, &[8, 10, 6]);
    let (_dir, mut store, id) = library_with(&gif_bytes, MediaKind::Gif);
    let doc = EditDoc::new(
        Base::Single { meme: id },
        vec![EditOp::AddText(layer(0, "進度"))],
    )
    .unwrap();
    let mut steps = Vec::new();
    save_edit_with(&mut store, &renderer(), &doc, SaveFormat::Auto, &mut |s| {
        steps.push(s)
    })
    .unwrap();
    assert_eq!(
        steps,
        [
            SaveStep::Rendering,
            SaveStep::Encoding { done: 1, total: 3 },
            SaveStep::Encoding { done: 2, total: 3 },
            SaveStep::Encoding { done: 3, total: 3 },
            SaveStep::Storing,
        ]
    );
    let mut still = Vec::new();
    save_edit_with(&mut store, &renderer(), &doc, SaveFormat::Jpeg, &mut |s| {
        still.push(s)
    })
    .unwrap();
    assert_eq!(
        still,
        [SaveStep::Rendering, SaveStep::Storing],
        "存成 JPEG 沒有逐格"
    );
}

/// 輸出範例圖與效能數字。`cargo test --release -p meme-core -- --ignored m9_samples --nocapture`
#[test]
#[ignore = "產生範例圖與量效能，手動跑"]
fn m9_samples_and_timing() {
    use std::time::Instant;
    let out_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../out/m9");
    std::fs::create_dir_all(&out_dir).unwrap();
    let r = renderer();
    let save = |name: &str, img: &RgbaImage| img.save(out_dir.join(name)).unwrap();

    let base = gradient(1080, 1080);
    let src = blobs(&[(meme(1), png(&base))]);
    let mut top = layer(0, "老闆說下班前\n再開個短會");
    top.pos = Point::new(0.5, 0.18).unwrap();
    top.size = Finite::new(0.09).unwrap();
    let mut bottom = layer(1, "我已經下班了");
    bottom.pos = Point::new(0.5, 0.8).unwrap();
    bottom.size = Finite::new(0.1).unwrap();
    bottom.color = Color::opaque(0xFF, 0xD6, 0x0A);
    let outline_doc = EditDoc::new(
        Base::Single { meme: meme(1) },
        vec![
            EditOp::AddText(top.clone()),
            EditOp::AddText(bottom.clone()),
        ],
    )
    .unwrap();
    save("m9-outline.png", &r.render(&outline_doc, &src).unwrap());

    let mut ops = Vec::new();
    for (i, font) in FontId::ALL.iter().enumerate() {
        let mut t = layer(i as u32, &format!("{} 準時下班 OK", font.label()));
        t.font = *font;
        t.size = Finite::new(0.065).unwrap();
        t.style = [TextStyle::Outline, TextStyle::Box, TextStyle::Plain][i % 3];
        t.shadow = i % 2 == 1;
        t.color = [
            Color::WHITE,
            Color::opaque(0xFF, 0xD6, 0x0A),
            Color::opaque(0x3B, 0x6F, 0xD8),
        ][i % 3];
        t.pos = Point::new(0.5, 0.08 + i as f32 * 0.13).unwrap();
        ops.push(EditOp::AddText(t));
    }
    let fonts_doc = EditDoc::new(Base::Single { meme: meme(1) }, ops).unwrap();
    save("m9-fonts-styles.png", &r.render(&fonts_doc, &src).unwrap());

    let mut boxed = bottom.clone();
    boxed.style = TextStyle::Box;
    boxed.rotation = Finite::new(-6.0).unwrap();
    let box_doc =
        EditDoc::new(Base::Single { meme: meme(1) }, vec![EditOp::AddText(boxed)]).unwrap();
    save("m9-box.png", &r.render(&box_doc, &src).unwrap());

    let palette: [[u8; 4]; 4] = [
        [235, 87, 87, 255],
        [242, 153, 74, 255],
        [39, 174, 96, 255],
        [47, 128, 237, 255],
    ];
    let items: Vec<(MemeId, Vec<u8>)> = (0..4)
        .map(|i| {
            let img = RgbaImage::from_fn(400 + i * 100, 300 + i * 50, |x, y| {
                let c = palette[i as usize];
                let shade = ((x / 40 + y / 40) % 2) as u8 * 30;
                Rgba([
                    c[0].saturating_sub(shade),
                    c[1].saturating_sub(shade),
                    c[2],
                    255,
                ])
            });
            (meme(10 + u128::from(i)), png(&img))
        })
        .collect();
    let csrc = blobs(&items);
    let ids: Vec<MemeId> = items.iter().map(|(id, _)| *id).collect();
    for layout in Layout::ALL {
        let mut c = Collage::new(layout, &ids);
        c.bg = Color::opaque(0x1C, 0x1B, 0x1F);
        c.gap = 12;
        let doc = EditDoc::new(Base::Collage(c), vec![EditOp::AddText(layer(0, "拼圖"))]).unwrap();
        save(
            &format!("m9-collage-{layout:?}.png"),
            &r.render(&doc, &csrc).unwrap(),
        );
    }

    let (captioned, rect) = gradient_with_caption(720, 480);
    save("m9-erase-before.png", &captioned);
    let mut erased = captioned.clone();
    let rep = erase(
        &mut erased,
        &EraseMask {
            rects: vec![rect],
            strokes: vec![],
        },
    );
    save("m9-erase-after.png", &erased);
    let truth = gradient(720, 480);
    let mae = |a: &RgbaImage| {
        let (mut e, mut n) = (0u64, 0u64);
        for (x, y, p) in a.enumerate_pixels() {
            let (fx, fy) = (x as f32 / 720.0, y as f32 / 480.0);
            if fx >= rect.x.get()
                && fx <= rect.x.get() + rect.w.get()
                && fy >= rect.y.get()
                && fy <= rect.y.get() + rect.h.get()
            {
                for c in 0..3 {
                    e += u64::from(p[c].abs_diff(truth.get_pixel(x, y)[c]));
                    n += 1;
                }
            }
        }
        e as f64 / n as f64
    };
    println!(
        "erase gradient: report={rep:?} mae_vs_truth={:.2}",
        mae(&erased)
    );

    let photo = textured(720, 480);
    let psrc = blobs(&[(meme(2), png(&photo))]);
    let mut cap = layer(0, "老闆說下班前");
    cap.size = Finite::new(0.12).unwrap();
    let pdoc = EditDoc::new(Base::Single { meme: meme(2) }, vec![EditOp::AddText(cap)]).unwrap();
    let pcap = r.render(&pdoc, &psrc).unwrap();
    save("m9-erase-photo-before.png", &pcap);
    let mut perased = pcap.clone();
    let prep = erase(
        &mut perased,
        &EraseMask {
            rects: vec![rect],
            strokes: vec![],
        },
    );
    save("m9-erase-photo-after.png", &perased);
    let (mut e, mut n) = (0u64, 0u64);
    for (x, y, p) in perased.enumerate_pixels() {
        let (fx, fy) = (x as f32 / 720.0, y as f32 / 480.0);
        if fx >= rect.x.get()
            && fx <= rect.x.get() + rect.w.get()
            && fy >= rect.y.get()
            && fy <= rect.y.get() + rect.h.get()
        {
            for c in 0..3 {
                e += u64::from(p[c].abs_diff(photo.get_pixel(x, y)[c]));
                n += 1;
            }
        }
    }
    println!(
        "erase photo: report={prep:?} mae_vs_truth={:.2}",
        e as f64 / n as f64
    );

    let delays: Vec<u16> = (0..48).map(|i| if i % 4 == 0 { 8 } else { 5 }).collect();
    let gif_bytes = sample_gif(480, 480, &delays);
    let gsrc = blobs(&[(meme(3), gif_bytes.clone())]);
    let mut g1 = layer(0, "五點五十九分");
    g1.pos = Point::new(0.5, 0.15).unwrap();
    let mut g2 = layer(1, "準備衝刺");
    g2.pos = Point::new(0.5, 0.85).unwrap();
    g2.color = Color::opaque(0xFF, 0xD6, 0x0A);
    g2.frames = Some(FrameRange { start: 24, end: 48 });
    let gdoc = EditDoc::new(
        Base::Single { meme: meme(3) },
        vec![EditOp::AddText(g1), EditOp::AddText(g2)],
    )
    .unwrap();
    let rendered = r.render_all(&gdoc, &gsrc).unwrap();
    let encoded = gif_edit::encode(&rendered.frames, rendered.repeat).unwrap();
    std::fs::write(out_dir.join("m9-gif.gif"), &encoded).unwrap();
    save("m9-gif-frame00.png", &rendered.frames[0].image);
    save("m9-gif-frame30.png", &rendered.frames[30].image);
    let back = gif_edit::decode(&encoded).unwrap();
    save("m9-gif-decoded-frame30.png", &back.frames[30].image);
    let psnr = |a: &RgbaImage, b: &RgbaImage| {
        let mut se = 0f64;
        let mut n = 0f64;
        for (p, q) in a.pixels().zip(b.pixels()) {
            for c in 0..3 {
                let d = f64::from(p[c]) - f64::from(q[c]);
                se += d * d;
                n += 1.0;
            }
        }
        10.0 * (255.0f64 * 255.0 / (se / n)).log10()
    };
    let mean_psnr = rendered
        .frames
        .iter()
        .zip(&back.frames)
        .map(|(a, b)| psnr(&a.image, &b.image))
        .sum::<f64>()
        / 48.0;
    let unique_in: std::collections::BTreeSet<[u8; 3]> = rendered.frames[30]
        .image
        .pixels()
        .map(|p| [p[0], p[1], p[2]])
        .collect();
    println!(
        "gif: source {} bytes, re-encoded {} bytes, frames {}, mean PSNR {:.2} dB, colors in frame 30 before quantize {}",
        gif_bytes.len(),
        encoded.len(),
        back.frames.len(),
        mean_psnr,
        unique_in.len()
    );

    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    for (label, bg) in [
        ("gradient", base.clone()),
        ("textured", textured(1080, 1080)),
    ] {
        let (dir, mut store, id) = library_with(&png(&bg), MediaKind::Png);
        let png_doc = EditDoc::new(
            Base::Single { meme: id },
            vec![
                EditOp::AddText(top.clone()),
                EditOp::AddText(bottom.clone()),
            ],
        )
        .unwrap();
        let mut png_ms = Vec::new();
        for _ in 0..10 {
            let t = Instant::now();
            save_edit(&mut store, &r, &png_doc, SaveFormat::Auto).unwrap();
            png_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        let mut phases = Vec::new();
        for _ in 0..10 {
            let t0 = Instant::now();
            let base_anim = r.load_base(png_doc.base(), &store).unwrap();
            let t1 = Instant::now();
            let rendered = r.render_scene(base_anim, &png_doc.scene()).unwrap();
            let t2 = Instant::now();
            let enc = encode(rendered, SaveFormat::Auto).unwrap();
            let t3 = Instant::now();
            let _ = crate::dedup::phash(&image::DynamicImage::ImageRgba8(enc.still.clone()));
            let t4 = Instant::now();
            phases.push([t1 - t0, t2 - t1, t3 - t2, t4 - t3].map(|d| d.as_secs_f64() * 1000.0));
        }
        let phase = |i: usize| median(phases.iter().map(|p| p[i]).collect());
        println!(
            "png save ({label}) ms: {:?} median {:.1} | phases median: load {:.1} render {:.1} encode {:.1} phash {:.1}",
            png_ms
                .iter()
                .map(|v| (v * 10.0).round() / 10.0)
                .collect::<Vec<_>>(),
            median(png_ms.clone()),
            phase(0),
            phase(1),
            phase(2),
            phase(3)
        );
        drop(store);
        drop(dir);
    }

    let (gdir, mut gstore, gid) = library_with(&gif_bytes, MediaKind::Gif);
    let mut g1 = layer(0, "五點五十九分");
    g1.pos = Point::new(0.5, 0.15).unwrap();
    let mut g2 = layer(1, "準備衝刺");
    g2.pos = Point::new(0.5, 0.85).unwrap();
    g2.frames = Some(FrameRange { start: 24, end: 48 });
    let gdoc = EditDoc::new(
        Base::Single { meme: gid },
        vec![EditOp::AddText(g1), EditOp::AddText(g2)],
    )
    .unwrap();
    let mut gif_ms = Vec::new();
    for _ in 0..10 {
        let t = Instant::now();
        save_edit(&mut gstore, &r, &gdoc, SaveFormat::Auto).unwrap();
        gif_ms.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let mut gphases = Vec::new();
    for _ in 0..10 {
        let t0 = Instant::now();
        let base_anim = r.load_base(gdoc.base(), &gstore).unwrap();
        let t1 = Instant::now();
        let rendered = r.render_scene(base_anim, &gdoc.scene()).unwrap();
        let t2 = Instant::now();
        let enc = encode(rendered, SaveFormat::Auto).unwrap();
        let t3 = Instant::now();
        let _ = crate::dedup::phash(&image::DynamicImage::ImageRgba8(enc.still.clone()));
        let t4 = Instant::now();
        gphases.push([t1 - t0, t2 - t1, t3 - t2, t4 - t3].map(|d| d.as_secs_f64() * 1000.0));
    }
    let gphase = |i: usize| median(gphases.iter().map(|p| p[i]).collect());
    println!(
        "gif save ms: {:?} median {:.1} | phases median: decode {:.1} render {:.1} encode {:.1} phash {:.1}",
        gif_ms.iter().map(|v| v.round()).collect::<Vec<_>>(),
        median(gif_ms.clone()),
        gphase(0),
        gphase(1),
        gphase(2),
        gphase(3)
    );
    drop(gstore);
    drop(gdir);
}
