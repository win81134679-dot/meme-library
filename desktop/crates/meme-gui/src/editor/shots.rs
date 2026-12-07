//! `--page editor --editor-state <名稱>`：把編輯器擺成草圖 `mockup\畫面\編輯器-01`～`10` 的樣子再截圖。
//! 每個狀態都走畫面按鈕背後的同一批函式（推 `EditOp`、開工具、開對話框），只有「拖到一半」與「補不乾淨」
//! 這種要真的滑鼠或特定圖才會出現的瞬間是直接把狀態擺好。

use eframe::egui::pos2;
use meme_core::edit::{
    Base, Collage, EditOp, EraseMask, Finite, FrameRange, Layout, Point, Rgba, TextLayer,
};
use meme_core::model::MediaKind;

use super::logic::{self, Gesture, TextDraft};
use super::{Editor, EraseNote, Exit, Modal, Tool};
use crate::app::App;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shot {
    /// 01 打開編輯
    Open,
    /// 02 加字・打字中
    Typing,
    /// 03 移動與刪除（拖到一半）
    Move,
    /// 04 裁切與旋轉
    Crop,
    /// 05 拼圖（三格都是整張）
    Collage,
    /// 05 拼圖：選中的那格切成填滿，選單上變成「顯示整張」
    CollageFill,
    /// 06 GIF 加字
    Gif,
    /// 07 另存新圖
    Save,
    /// 08 去掉原本的字
    Erase,
    /// 09 去掉了
    Erased,
    /// 09 去不乾淨
    Rough,
    /// 09 按住空白鍵看原圖
    Original,
    /// 10 關閉時捨棄修改
    Discard,
    /// 另存 GIF 在背景跑、右下角顯示進度（真的開始存，趁還沒存完拍）。
    Saving,
}

impl Shot {
    pub const ALL: [(Shot, &'static str); 14] = [
        (Shot::Open, "open"),
        (Shot::Typing, "typing"),
        (Shot::Move, "move"),
        (Shot::Crop, "crop"),
        (Shot::Collage, "collage"),
        (Shot::CollageFill, "collage-fill"),
        (Shot::Gif, "gif"),
        (Shot::Save, "save"),
        (Shot::Erase, "erase"),
        (Shot::Erased, "erased"),
        (Shot::Rough, "rough"),
        (Shot::Original, "original"),
        (Shot::Discard, "discard"),
        (Shot::Saving, "saving"),
    ];

    pub fn parse(s: &str) -> Option<Shot> {
        Shot::ALL.iter().find(|(_, n)| *n == s).map(|(x, _)| *x)
    }

    pub fn names() -> String {
        Shot::ALL
            .iter()
            .map(|(_, n)| *n)
            .collect::<Vec<_>>()
            .join("|")
    }
}

fn text(ed: &Editor, s: &str, y: f32, color: Rgba) -> TextLayer {
    let mut l = TextLayer::new(ed.session.next_layer_id(), s);
    l.pos = Point::new(0.5, y).expect("有限的數");
    l.size = Finite::new(0.10).expect("有限的數");
    l.color = color;
    l
}

const YELLOW: Rgba = Rgba([0xFF, 0xD6, 0x0A, 0xFF]);

/// 去字示範用的範圍：OCR 找到的第一段字，沒有就是上方一條。
fn first_box(ed: &Editor) -> [f32; 4] {
    ed.ocr.first().copied().unwrap_or([0.15, 0.05, 0.7, 0.18])
}

fn erase_first(ed: &mut Editor, app: &mut App, clean: bool) {
    let b = first_box(ed);
    let mask = EraseMask {
        rects: vec![logic::nrect_of(b)],
        strokes: vec![],
    };
    ed.push(app, EditOp::Erase(mask));
    ed.note = Some(EraseNote {
        clean,
        bounds: Some(b),
        done: "已去掉 1 段字".into(),
    });
}

pub(super) fn apply(ed: &mut Editor, app: &mut App, shot: Shot) {
    ed.playback.playing = false;
    match shot {
        Shot::Open => {}
        Shot::Typing => {
            let mut d = TextDraft::new(&ed.session, Some([0.5, 0.82]));
            d.layer.text = "我已經下班了".into();
            d.layer.size = Finite::new(0.10).expect("有限的數");
            ed.start_text(d);
        }
        Shot::Move => {
            let l = text(ed, "再開個短會", 0.78, Rgba::WHITE);
            let id = l.id;
            ed.push(app, EditOp::AddText(l.clone()));
            let mut moved = l.clone();
            moved.pos = Point::new(0.5, 0.74).expect("有限的數");
            moved.rotation = Finite::new(-4.0).expect("有限的數");
            ed.selected = Some(id);
            ed.gesture = Some(Gesture::Move {
                id,
                start: l,
                grab: pos2(0.0, 0.0),
            });
            ed.live = Some(moved);
            ed.snap.vertical = true;
        }
        Shot::Crop => {
            ed.open_crop();
            if let Tool::Crop(st) = &mut ed.tool {
                st.draft.set_aspect(meme_core::edit::Aspect::Square);
            }
        }
        Shot::Collage | Shot::CollageFill => {
            let first = ed.session.base().primary();
            let others = app
                .all
                .iter()
                .filter(|it| it.id() != first && it.facts.kind != MediaKind::Gif)
                .map(|it| it.id())
                .take(2);
            let memes: Vec<_> = std::iter::once(first).chain(others).collect();
            let mut c = Collage::new(Layout::Stack3, &memes);
            (c.width, c.height) = super::collage::collage_size(Layout::Stack3);
            if shot == Shot::CollageFill
                && let Some(cell) = c.cells[1].as_mut()
            {
                *cell = super::collage::toggled_fit(cell);
            }
            ed.set_base(app, Base::Collage(c));
            ed.cell = Some(1);
        }
        Shot::Gif => {
            let n = ed.preview.frames.len() as u32;
            let mut top = text(ed, "五點五十九分", 0.14, Rgba::WHITE);
            top.size = Finite::new(0.11).expect("有限的數");
            ed.push(app, EditOp::AddText(top));
            let mut l = text(ed, "準備衝刺", 0.85, YELLOW);
            l.size = Finite::new(0.11).expect("有限的數");
            if n > 1 {
                l.frames = Some(FrameRange {
                    start: n / 2,
                    end: n,
                });
            }
            let id = l.id;
            ed.push(app, EditOp::AddText(l));
            ed.selected = Some(id);
            ed.playback
                .seek((n as usize * 5 / 8).min(n.saturating_sub(1) as usize));
        }
        Shot::Save => {
            let l = text(ed, "我已經下班了", 0.84, YELLOW);
            ed.push(app, EditOp::AddText(l));
            ed.modal = Modal::Save(ed.save_form(app));
        }
        Shot::Erase => {
            ed.open_erase();
            if let Tool::Erase(d) = &mut ed.tool {
                if let Some(first) = d.boxes.first_mut() {
                    first.1 = true;
                } else {
                    let b = [0.2, 0.08, 0.6, 0.0];
                    d.begin_stroke([b[0], b[1] + 0.05]);
                    d.extend_stroke([b[0] + b[2], b[1] + 0.05]);
                }
            }
        }
        Shot::Erased => erase_first(ed, app, true),
        Shot::Rough => erase_first(ed, app, false),
        Shot::Original => {
            erase_first(ed, app, true);
            ed.peek_forced = true;
        }
        Shot::Discard => {
            let l = text(ed, "我已經下班了", 0.84, YELLOW);
            ed.push(app, EditOp::AddText(l));
            erase_first(ed, app, true);
            ed.note = None;
            ed.modal = Modal::Discard(Exit::Editor);
        }
        Shot::Saving => {
            let l = text(ed, "五點五十九分", 0.14, YELLOW);
            ed.push(app, EditOp::AddText(l));
            let mut form = ed.save_form(app);
            form.copy_after = false;
            ed.save(app, &form);
        }
    }
}
