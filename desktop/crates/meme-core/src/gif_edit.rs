//! GIF：解出每一格的完整畫面（照 disposal 合成部分影格），逐格套用編輯，再用 NeuQuant（color_quant）
//! 量化成一組全域調色盤重新編碼。每格的延遲照原樣保留，「速度」只改延遲。

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};

use color_quant::NeuQuant;
use gif::{ColorOutput, DecodeOptions, DisposalMethod, Encoder, Repeat};
use image::{Rgba, RgbaImage};

use crate::render::RenderError;

/// 一格完整的畫面（已經合成過前面的格子）。
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub image: RgbaImage,
    /// 百分之一秒。
    pub delay_cs: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Animation {
    pub frames: Vec<Frame>,
    pub repeat: Repeat,
}

pub fn is_gif(bytes: &[u8]) -> bool {
    bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")
}

/// 解出每一格的完整畫面。部分影格貼在上一格的結果上；`Background` 在下一格之前把那塊清成透明
/// （瀏覽器都這樣做，不用 GIF 的背景色），`Previous` 退回貼之前的樣子。
pub fn decode(bytes: &[u8]) -> Result<Animation, RenderError> {
    let mut opts = DecodeOptions::new();
    opts.set_color_output(ColorOutput::RGBA);
    let mut dec = opts.read_info(bytes)?;
    let (w, h) = (u32::from(dec.width()), u32::from(dec.height()));
    let mut canvas = RgbaImage::new(w, h);
    let mut frames = Vec::new();
    while let Some(f) = dec.read_next_frame()? {
        let (left, top) = (u32::from(f.left), u32::from(f.top));
        let (fw, fh) = (u32::from(f.width), u32::from(f.height));
        let restore = (f.dispose == DisposalMethod::Previous).then(|| canvas.clone());
        for y in 0..fh {
            for x in 0..fw {
                let (cx, cy) = (left + x, top + y);
                if cx >= w || cy >= h {
                    continue;
                }
                let i = ((y * fw + x) * 4) as usize;
                let px = &f.buffer[i..i + 4];
                if px[3] != 0 {
                    canvas.put_pixel(cx, cy, Rgba([px[0], px[1], px[2], px[3]]));
                }
            }
        }
        frames.push(Frame {
            image: canvas.clone(),
            delay_cs: f.delay,
        });
        match f.dispose {
            DisposalMethod::Background => {
                for y in top..(top + fh).min(h) {
                    for x in left..(left + fw).min(w) {
                        canvas.put_pixel(x, y, Rgba([0, 0, 0, 0]));
                    }
                }
            }
            DisposalMethod::Previous => {
                if let Some(prev) = restore {
                    canvas = prev;
                }
            }
            DisposalMethod::Any | DisposalMethod::Keep => {}
        }
    }
    if frames.is_empty() {
        return Err(RenderError::Decode("GIF 裡沒有任何一格".into()));
    }
    Ok(Animation {
        frames,
        repeat: dec.repeat(),
    })
}

/// alpha 低於這個值的像素寫成透明（GIF 只有全透明或不透明）。
const ALPHA_CUT: u8 = 128;
const TRANSPARENT: u8 = 255;
/// NeuQuant 的取樣間隔：1 最準最慢、30 最快。10 是它文件建議的折衷。
const SAMPLE_FACTOR: i32 = 10;

/// 全部影格共用的調色盤：255 色＋第 255 號留給透明。顏色本來就不到 255 種時直接用原色，不量化。
struct Palette {
    rgb: Vec<u8>,
    exact: Option<HashMap<[u8; 3], u8>>,
    quant: Option<NeuQuant>,
}

impl Palette {
    fn build(frames: &[Frame]) -> Palette {
        let mut unique = BTreeSet::new();
        'scan: for f in frames {
            for p in f.image.pixels() {
                if p[3] >= ALPHA_CUT {
                    unique.insert([p[0], p[1], p[2]]);
                    if unique.len() > 255 {
                        break 'scan;
                    }
                }
            }
        }
        if unique.len() <= 255 {
            let mut rgb = vec![0u8; 256 * 3];
            let mut map = HashMap::new();
            for (i, c) in unique.iter().enumerate() {
                rgb[i * 3..i * 3 + 3].copy_from_slice(c);
                map.insert(*c, i as u8);
            }
            return Palette {
                rgb,
                exact: Some(map),
                quant: None,
            };
        }
        let mut sample = Vec::new();
        for f in frames {
            for p in f.image.pixels() {
                if p[3] >= ALPHA_CUT {
                    sample.extend_from_slice(&[p[0], p[1], p[2], 255]);
                }
            }
        }
        let nq = NeuQuant::new(SAMPLE_FACTOR, 255, &sample);
        let mut rgb = nq.color_map_rgb();
        rgb.resize(256 * 3, 0);
        Palette {
            rgb,
            exact: None,
            quant: Some(nq),
        }
    }

    fn indices(&self, img: &RgbaImage, cache: &mut HashMap<[u8; 3], u8>) -> Vec<u8> {
        img.pixels()
            .map(|p| {
                if p[3] < ALPHA_CUT {
                    return TRANSPARENT;
                }
                let c = [p[0], p[1], p[2]];
                if let Some(map) = &self.exact {
                    return map[&c];
                }
                *cache.entry(c).or_insert_with(|| {
                    let nq = self.quant.as_ref().expect("沒有原色表就一定有量化器");
                    nq.index_of(&[c[0], c[1], c[2], 255]) as u8
                })
            })
            .collect()
    }
}

/// 編碼。不透明的動圖只寫每格跟上一格不同的那塊、沒變的像素寫成透明（LZW 壓得更好）；
/// 有透明的動圖每格寫整張，disposal 用 `Background`，透明的地方才不會留下上一格的殘影。
pub fn encode(frames: &[Frame], repeat: Repeat) -> Result<Vec<u8>, RenderError> {
    encode_with(frames, repeat, &mut |_, _| {})
}

/// 同 [`encode`]，每寫完一格回報（已寫格數, 總格數）；另存 GIF 時畫面拿它畫進度。
pub fn encode_with(
    frames: &[Frame],
    repeat: Repeat,
    on_frame: &mut dyn FnMut(usize, usize),
) -> Result<Vec<u8>, RenderError> {
    let first = frames
        .first()
        .ok_or_else(|| RenderError::Decode("沒有影格可以編碼".into()))?;
    let (w, h) = first.image.dimensions();
    let (w16, h16) = (to_u16(w)?, to_u16(h)?);
    let has_alpha = frames
        .iter()
        .any(|f| f.image.pixels().any(|p| p[3] < ALPHA_CUT));
    let palette = Palette::build(frames);
    let mut cache = HashMap::new();
    let mut out = Vec::new();
    {
        let mut enc = Encoder::new(&mut out, w16, h16, &palette.rgb)?;
        enc.set_repeat(repeat)?;
        let mut prev: Option<Vec<u8>> = None;
        for (done, f) in frames.iter().enumerate() {
            let idx = palette.indices(&f.image, &mut cache);
            let frame = match (&prev, has_alpha) {
                (Some(before), false) => delta_frame(before, &idx, w, h),
                _ => gif::Frame {
                    width: w16,
                    height: h16,
                    buffer: Cow::Owned(idx.clone()),
                    dispose: if has_alpha {
                        DisposalMethod::Background
                    } else {
                        DisposalMethod::Keep
                    },
                    ..gif::Frame::default()
                },
            };
            enc.write_frame(&gif::Frame {
                delay: f.delay_cs,
                transparent: Some(TRANSPARENT),
                ..frame
            })?;
            prev = Some(idx);
            on_frame(done + 1, frames.len());
        }
    }
    Ok(out)
}

/// 只框出跟上一格不同的範圍；完全沒變的格子寫一個透明像素，保住這一格的延遲。
fn delta_frame(before: &[u8], now: &[u8], w: u32, h: u32) -> gif::Frame<'static> {
    let (w, h) = (w as usize, h as usize);
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if before[i] != now[i] {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    if x0 >= x1 {
        return gif::Frame {
            width: 1,
            height: 1,
            buffer: Cow::Owned(vec![TRANSPARENT]),
            ..gif::Frame::default()
        };
    }
    let mut buf = Vec::with_capacity((x1 - x0) * (y1 - y0));
    for y in y0..y1 {
        for x in x0..x1 {
            let i = y * w + x;
            buf.push(if before[i] == now[i] {
                TRANSPARENT
            } else {
                now[i]
            });
        }
    }
    gif::Frame {
        left: x0 as u16,
        top: y0 as u16,
        width: (x1 - x0) as u16,
        height: (y1 - y0) as u16,
        buffer: Cow::Owned(buf),
        dispose: DisposalMethod::Keep,
        ..gif::Frame::default()
    }
}

fn to_u16(v: u32) -> Result<u16, RenderError> {
    u16::try_from(v).map_err(|_| RenderError::TooLarge {
        width: v,
        height: v,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, c: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba(c))
    }

    /// 自己寫一個用到部分影格與三種 disposal 的 GIF。
    fn handmade_gif() -> Vec<u8> {
        let palette = [255, 0, 0, 0, 0, 255, 0, 255, 0, 0, 0, 0];
        let mut out = Vec::new();
        {
            let mut enc = Encoder::new(&mut out, 4, 4, &palette).unwrap();
            enc.set_repeat(Repeat::Infinite).unwrap();
            enc.write_frame(&gif::Frame {
                width: 4,
                height: 4,
                buffer: Cow::Owned(vec![0; 16]),
                delay: 7,
                ..gif::Frame::default()
            })
            .unwrap();
            enc.write_frame(&gif::Frame {
                left: 1,
                top: 1,
                width: 2,
                height: 2,
                buffer: Cow::Owned(vec![1; 4]),
                delay: 9,
                dispose: DisposalMethod::Previous,
                ..gif::Frame::default()
            })
            .unwrap();
            enc.write_frame(&gif::Frame {
                left: 0,
                top: 0,
                width: 1,
                height: 1,
                buffer: Cow::Owned(vec![2]),
                delay: 11,
                dispose: DisposalMethod::Background,
                ..gif::Frame::default()
            })
            .unwrap();
            enc.write_frame(&gif::Frame {
                left: 3,
                top: 3,
                width: 1,
                height: 1,
                buffer: Cow::Owned(vec![3]),
                transparent: Some(3),
                delay: 13,
                ..gif::Frame::default()
            })
            .unwrap();
        }
        out
    }

    #[test]
    fn partial_frames_are_composited_with_their_disposal() {
        let anim = decode(&handmade_gif()).unwrap();
        let delays: Vec<u16> = anim.frames.iter().map(|f| f.delay_cs).collect();
        assert_eq!(delays, [7, 9, 11, 13]);
        assert_eq!(anim.repeat, Repeat::Infinite);
        let red = Rgba([255, 0, 0, 255]);
        let blue = Rgba([0, 0, 255, 255]);
        let green = Rgba([0, 255, 0, 255]);
        let clear = Rgba([0, 0, 0, 0]);
        let f = |i: usize, x: u32, y: u32| *anim.frames[i].image.get_pixel(x, y);
        assert_eq!(
            (f(1, 1, 1), f(1, 0, 0)),
            (blue, red),
            "部分影格貼在上一格上"
        );
        assert_eq!(f(2, 1, 1), red, "Previous：下一格之前退回貼之前的樣子");
        assert_eq!(f(2, 0, 0), green);
        assert_eq!(f(3, 0, 0), clear, "Background：那塊清成透明");
        assert_eq!(f(3, 3, 3), red, "透明的像素不蓋掉底下的");
    }

    #[test]
    fn encode_then_decode_keeps_frames_delays_and_exact_colors() {
        let frames = vec![
            Frame {
                image: solid(8, 6, [10, 20, 30, 255]),
                delay_cs: 4,
            },
            Frame {
                image: {
                    let mut i = solid(8, 6, [10, 20, 30, 255]);
                    i.put_pixel(5, 2, Rgba([200, 100, 0, 255]));
                    i
                },
                delay_cs: 6,
            },
            Frame {
                image: solid(8, 6, [10, 20, 30, 255]),
                delay_cs: 8,
            },
            Frame {
                image: solid(8, 6, [10, 20, 30, 255]),
                delay_cs: 3,
            },
        ];
        let bytes = encode(&frames, Repeat::Finite(2)).unwrap();
        let back = decode(&bytes).unwrap();
        assert_eq!(back.repeat, Repeat::Finite(2));
        assert_eq!(back.frames, frames, "顏色少於 255 種時不量化，逐像素相同");
    }

    /// 編碼時間拆成三段（量化表、對應索引、LZW 寫檔）。`cargo test --release -p meme-core -- --ignored encode_phases --nocapture`
    #[test]
    #[ignore = "量效能，手動跑"]
    fn encode_phases() {
        use std::time::Instant;
        let frames: Vec<Frame> = (0..48u32)
            .map(|i| Frame {
                image: RgbaImage::from_fn(480, 480, |x, y| {
                    Rgba([
                        ((x * 255 / 480 + i * 37) % 256) as u8,
                        ((y * 255 / 480 + i * 74) % 256) as u8,
                        (128 + i * 20 % 128) as u8,
                        255,
                    ])
                }),
                delay_cs: 5,
            })
            .collect();
        for _ in 0..3 {
            let t0 = Instant::now();
            let palette = Palette::build(&frames);
            let t1 = Instant::now();
            let mut cache = HashMap::new();
            let idx: Vec<Vec<u8>> = frames
                .iter()
                .map(|f| palette.indices(&f.image, &mut cache))
                .collect();
            let t2 = Instant::now();
            let bytes = encode(&frames, Repeat::Infinite).unwrap();
            let t3 = Instant::now();
            println!(
                "palette {:.0} ms, index {:.0} ms ({} colors cached), full encode {:.0} ms, {} bytes, {} frames",
                (t1 - t0).as_secs_f64() * 1e3,
                (t2 - t1).as_secs_f64() * 1e3,
                cache.len(),
                (t3 - t2).as_secs_f64() * 1e3,
                bytes.len(),
                idx.len()
            );
        }
    }

    #[test]
    fn transparent_animations_do_not_leave_trails() {
        let mut a = solid(4, 4, [0, 0, 0, 0]);
        a.put_pixel(0, 0, Rgba([255, 255, 255, 255]));
        let mut b = solid(4, 4, [0, 0, 0, 0]);
        b.put_pixel(3, 3, Rgba([255, 255, 255, 255]));
        let frames = vec![
            Frame {
                image: a,
                delay_cs: 5,
            },
            Frame {
                image: b,
                delay_cs: 5,
            },
        ];
        let back = decode(&encode(&frames, Repeat::Infinite).unwrap()).unwrap();
        assert_eq!(
            back.frames[1].image.get_pixel(0, 0)[3],
            0,
            "上一格的白點要消失"
        );
        assert_eq!(back.frames, frames);
    }
}
