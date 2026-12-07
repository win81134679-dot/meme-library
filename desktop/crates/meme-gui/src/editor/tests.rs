//! 真的把主視窗跑起來（egui_kittest，不開視窗、不碰滑鼠鍵盤與剪貼簿），用滑鼠與鍵盤事件操作編輯器，
//! 看結果是不是推進 `EditSession` 的那一筆、存進庫的那一張。

use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};
use egui_kittest::Harness;
use meme_core::edit::{EditOp, LayerId, Point, TextLayer};
use meme_core::model::MemeId;

use super::logic::View;
use super::{Modal, Tool};
use crate::app::{App, Startup};
use crate::args::{Args, PageArg};

const W: f32 = 1180.0;
const H: f32 = 740.0;

struct Fixture {
    _tmp: tempfile::TempDir,
    app: Option<App>,
    ids: Vec<MemeId>,
    lib: Option<(meme_core::store::Store, std::path::PathBuf)>,
}

fn harness(n: u8) -> Harness<'static, Fixture> {
    let (tmp, store, ids) = crate::catalog::tests::library(n);
    let dir = tmp.path().to_path_buf();
    let state = Fixture {
        _tmp: tmp,
        app: None,
        ids,
        lib: Some((store, dir)),
    };
    let mut h = Harness::builder()
        .with_size(vec2(W, H))
        .with_context_setup(|ctx| {
            crate::theme::install(ctx);
            crate::theme::install_fonts(ctx);
        })
        .build_ui_state(
            |ui, s: &mut Fixture| {
                if s.app.is_none() {
                    let (store, dir) = s.lib.take().expect("只建一次");
                    let args = Args {
                        timing: true,
                        page: Some(PageArg::Editor),
                        ..Args::default()
                    };
                    let start = Startup {
                        dir,
                        store,
                        config_file: crate::config::ConfigFile::memory(),
                        binding: crate::services::Binding::Off,
                        other_instance: true,
                        start: crate::resident::Start::Window,
                    };
                    s.app = Some(App::new(ui.ctx().clone(), &args, start).expect("開得起來"));
                }
                let app = s.app.as_mut().expect("剛建好");
                crate::ui::draw(app, ui);
            },
            state,
        );
    steps(&mut h, 3);
    h
}

fn steps(h: &mut Harness<'static, Fixture>, n: usize) {
    for _ in 0..n {
        h.step();
    }
}

fn app<'h>(h: &'h mut Harness<'static, Fixture>) -> &'h mut App {
    h.state_mut().app.as_mut().expect("App 在")
}

fn editor<'h>(h: &'h mut Harness<'static, Fixture>) -> &'h mut super::Editor {
    app(h).editor.as_mut().expect("編輯器開著")
}

fn click(h: &mut Harness<'static, Fixture>, p: Pos2) {
    h.event(Event::PointerMoved(p));
    h.event(Event::PointerButton {
        pos: p,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.event(Event::PointerButton {
        pos: p,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    steps(h, 3);
}

fn drag(h: &mut Harness<'static, Fixture>, from: Pos2, to: Pos2) {
    h.event(Event::PointerMoved(from));
    h.event(Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    for k in 1..=8 {
        h.event(Event::PointerMoved(from + (to - from) * (k as f32 / 8.0)));
    }
    h.event(Event::PointerButton {
        pos: to,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    steps(h, 3);
}

fn key(h: &mut Harness<'static, Fixture>, modifiers: Modifiers, k: Key) {
    h.key_press_modifiers(modifiers, k);
    steps(h, 3);
}

/// 主畫面上圖的位置（跟 `idle_screen` 同一套算法）。
fn idle_view(h: &mut Harness<'static, Fixture>) -> View {
    let size = editor(h).preview.size;
    let full = Rect::from_min_size(Pos2::ZERO, vec2(W, H));
    View::fit(
        Rect::from_min_max(full.min + vec2(200.0, 86.0), full.max - vec2(200.0, 124.0)),
        size,
    )
}

fn add_layer(h: &mut Harness<'static, Fixture>, text: &str) -> LayerId {
    let ed = editor(h);
    let mut l = TextLayer::new(ed.session.next_layer_id(), text);
    l.pos = Point::new(0.5, 0.5).unwrap();
    let id = l.id;
    ed.session.push(EditOp::AddText(l)).unwrap();
    steps(h, 2);
    id
}

#[test]
fn the_aa_button_types_text_onto_the_picture_and_undo_takes_it_back() {
    let mut h = harness(2);
    assert!(
        app(&mut h).nav.editor().is_some(),
        "--page editor 打開編輯器"
    );
    click(&mut h, pos2(W - 24.0 - 22.0, 150.0));
    assert!(
        matches!(editor(&mut h).tool, Tool::Text(_)),
        "按「Aa」開始打字"
    );
    h.event(Event::Text("下班了".into()));
    steps(&mut h, 3);
    key(&mut h, Modifiers::COMMAND, Key::Enter);
    let layers = editor(&mut h).session.layers();
    assert_eq!(layers.len(), 1, "完成之後多一段字");
    assert_eq!(layers.values().next().unwrap().text, "下班了");
    assert!(matches!(editor(&mut h).tool, Tool::Idle));

    key(&mut h, Modifiers::COMMAND, Key::Z);
    assert!(editor(&mut h).session.layers().is_empty(), "Ctrl+Z 拿掉");
    key(&mut h, Modifiers::COMMAND, Key::Y);
    assert_eq!(editor(&mut h).session.layers().len(), 1, "Ctrl+Y 放回來");

    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(
        matches!(editor(&mut h).modal, Modal::Discard(_)),
        "改過了，按 Esc 先問要不要捨棄"
    );
    assert!(app(&mut h).nav.editor().is_some(), "還沒關");
}

#[test]
fn clicking_empty_picture_starts_typing_there_and_esc_cancels() {
    let mut h = harness(1);
    let v = idle_view(&mut h);
    click(&mut h, v.to_screen(0.3, 0.7));
    let Tool::Text(d) = &editor(&mut h).tool else {
        panic!("點圖上空白處就開始打字");
    };
    assert!((d.layer.pos.x.get() - 0.3).abs() < 0.01 && (d.layer.pos.y.get() - 0.7).abs() < 0.01);
    h.event(Event::Text("不會留下".into()));
    steps(&mut h, 2);
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(matches!(editor(&mut h).tool, Tool::Idle));
    assert!(
        editor(&mut h).session.layers().is_empty(),
        "Esc 放棄這次打的字"
    );
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(
        app(&mut h).nav.editor().is_none(),
        "沒改過：Esc 直接關，不問"
    );
}

#[test]
fn dragging_text_moves_it_and_dropping_it_on_the_trash_deletes_it() {
    let mut h = harness(1);
    let id = add_layer(&mut h, "拖我");
    let v = idle_view(&mut h);
    let center = v.to_screen(0.5, 0.5);
    let ops_before = editor(&mut h).session.ops().len();
    drag(&mut h, center, center + vec2(0.0, -60.0));
    let moved = editor(&mut h).session.layers()[&id].clone();
    assert!((moved.pos.x.get() - 0.5).abs() < 1e-6, "左右沒動");
    assert!(
        moved.pos.y.get() < 0.5 - 0.05,
        "往上拖就往上：{:?}",
        moved.pos
    );
    assert_eq!(
        editor(&mut h).session.ops().len(),
        ops_before + 1,
        "整個拖曳只記一步"
    );
    assert_eq!(editor(&mut h).selected, Some(id), "拖過的字是選中的");

    let now = v.to_screen(0.5, moved.pos.y.get());
    drag(&mut h, now, pos2(W / 2.0, H - 58.0));
    assert!(
        editor(&mut h).session.layers().is_empty(),
        "丟進垃圾桶就刪掉"
    );
}

#[test]
fn rotating_in_the_crop_screen_records_one_crop() {
    let mut h = harness(1);
    let before = editor(&mut h).preview.size;
    click(&mut h, pos2(W - 24.0 - 22.0, 150.0 + 56.0));
    assert!(matches!(editor(&mut h).tool, Tool::Crop(_)), "按「裁切」");
    click(&mut h, pos2(W / 2.0 - 120.0 + 20.0, 24.0 + 20.0));
    key(&mut h, Modifiers::NONE, Key::Enter);
    let ops = editor(&mut h).session.ops().to_vec();
    let [EditOp::Crop(c)] = ops.as_slice() else {
        panic!("轉一次 90° 記一筆裁切：{ops:?}");
    };
    assert_eq!(c.quarter_turns, 3, "往左轉一次");
    assert_eq!(
        editor(&mut h).preview.size,
        [before[1], before[0]],
        "預覽跟著轉，長寬互換"
    );
}

#[test]
fn saving_from_the_dialog_adds_a_picture_and_selects_it_on_the_wall() {
    let mut h = harness(2);
    let opened = editor(&mut h).id;
    add_layer(&mut h, "另存我");
    click(&mut h, pos2(W - 24.0 - 50.0, H - 22.0 - 22.0));
    let Modal::Save(form) = &mut editor(&mut h).modal else {
        panic!("按「另存新圖」打開另存畫面");
    };
    // 測試不碰使用者的剪貼簿：把「存好後順便複製」關掉再存。
    form.copy_after = false;
    h.key_press_modifiers(Modifiers::COMMAND, Key::Enter);
    h.step();
    assert!(
        matches!(editor(&mut h).modal, Modal::Saving(_)),
        "另存交給背景，畫面不卡住"
    );
    let started = std::time::Instant::now();
    while app(&mut h).editor.is_some() && started.elapsed() < std::time::Duration::from_secs(20) {
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.step();
    }
    let a = app(&mut h);
    assert!(a.nav.editor().is_none(), "存好回到主視窗");
    assert!(a.editor.is_none());
    let new_id = a.nav.selected().expect("選到新圖");
    assert_ne!(new_id, opened);
    let m = a.store.meme(new_id).unwrap().unwrap();
    assert_eq!(m.facts.derived_from.unwrap().from, opened, "新圖指回原圖");
    assert_eq!(
        a.all.first().map(|it| it.id()),
        Some(new_id),
        "圖牆最前面是新圖"
    );
    assert!(
        a.snack.as_ref().is_some_and(|s| s.text.contains("另存")),
        "提示另存好了：{:?}",
        a.snack.as_ref().map(|s| &s.text)
    );
    assert_eq!(h.state().ids.len(), 2);
}

#[test]
fn the_collage_tool_builds_a_collage_from_the_picker_and_switches_layouts() {
    let mut h = harness(3);
    let first = editor(&mut h).id;
    click(&mut h, pos2(W - 24.0 - 22.0, 150.0 + 56.0 * 2.0));
    let base = editor(&mut h).session.base().clone();
    let meme_core::edit::Base::Collage(c) = base else {
        panic!("按「拼圖」底圖變成拼圖");
    };
    assert_eq!(
        c.filled().map(|x| x.meme).collect::<Vec<_>>(),
        [first],
        "這張放第一格"
    );
    assert_eq!(editor(&mut h).cell, Some(1), "選第二格等著挑圖");

    click(&mut h, pos2(24.0 + 48.0, H - 176.0 + 60.0 + 50.0));
    let meme_core::edit::Base::Collage(c) = editor(&mut h).session.base().clone() else {
        panic!("還是拼圖");
    };
    assert_eq!(c.filled().count(), 2, "從下面挑的那張放進第二格");

    click(&mut h, pos2(24.0 + 10.0 + 27.0, 96.0 + 10.0 + 60.0 + 27.0));
    let meme_core::edit::Base::Collage(c) = editor(&mut h).session.base().clone() else {
        panic!("還是拼圖");
    };
    assert_eq!(c.layout, meme_core::edit::Layout::Stack3, "換成上下 3 張");
    assert_eq!(
        (c.cells.len(), c.filled().count()),
        (3, 2),
        "圖照順序留著，多一個空格"
    );
    let ed = editor(&mut h);
    assert!(
        super::logic::discard_prompt(&ed.session, &ed.opened).is_some_and(|p| p.contains("拼圖")),
        "關閉時會問"
    );
}

#[test]
fn brushing_in_the_erase_screen_records_an_erase_and_shows_the_result_bar() {
    let mut h = harness(1);
    click(&mut h, pos2(W - 24.0 - 22.0, 150.0 + 56.0 * 3.0));
    let Tool::Erase(d) = &editor(&mut h).tool else {
        panic!("按「去掉原本的字」");
    };
    assert!(d.brush, "這張沒認過字：直接用筆刷");
    let size = editor(&mut h).preview.size;
    let full = Rect::from_min_size(Pos2::ZERO, vec2(W, H));
    let v = View::fit(
        Rect::from_min_max(full.min + vec2(200.0, 96.0), full.max - vec2(200.0, 110.0)),
        size,
    );
    drag(&mut h, v.to_screen(0.2, 0.3), v.to_screen(0.8, 0.3));
    click(&mut h, pos2(W - 50.0, 22.0 + 22.0));
    let ops = editor(&mut h).session.ops().to_vec();
    let [EditOp::Erase(m)] = ops.as_slice() else {
        panic!("按「完成」記一筆去字：{ops:?}");
    };
    assert_eq!(m.strokes.len(), 1);
    assert!(m.strokes[0].points.len() >= 2, "一筆畫過去");
    assert!(matches!(editor(&mut h).tool, Tool::Idle));
    assert!(editor(&mut h).note.is_some(), "回主畫面提示去掉了");
}

fn add_gif(h: &mut Harness<'static, Fixture>, frames: u16) -> MemeId {
    let frames: Vec<meme_core::gif_edit::Frame> = (0..frames)
        .map(|i| meme_core::gif_edit::Frame {
            image: image::RgbaImage::from_pixel(
                64,
                48,
                image::Rgba([40 + i as u8 * 20, 90, 200, 255]),
            ),
            delay_cs: 10,
        })
        .collect();
    let repeat = meme_core::render::decode(&crate::catalog::tests::png(1, 8, 8))
        .unwrap()
        .repeat;
    let bytes = meme_core::gif_edit::encode(&frames, repeat).unwrap();
    let a = app(h);
    let id = meme_core::ingest::add(&mut a.store, &bytes, meme_core::model::Source::Clipboard)
        .unwrap()
        .id();
    a.reload();
    a.nav.open_editor(id);
    steps(h, 3);
    id
}

#[test]
fn gifs_get_a_speed_button_and_a_frame_range_per_text() {
    let mut h = harness(1);
    let gif = add_gif(&mut h, 8);
    assert_eq!(editor(&mut h).id, gif, "打開的是 GIF");
    assert_eq!(editor(&mut h).preview.frames.len(), 8);
    click(&mut h, pos2(W - 24.0 - 22.0, 150.0 + 56.0 * 2.0));
    assert_eq!(
        editor(&mut h).session.scene().speed,
        meme_core::edit::Speed::OneAndHalf,
        "第三顆是速度：1× → 1.5×"
    );
    let id = add_layer(&mut h, "準備衝刺");
    editor(&mut h).selected = Some(id);
    steps(&mut h, 2);
    let (left, right, y) = (90.0, W - 480.0, H - 48.0);
    drag(
        &mut h,
        pos2(right - 4.0, y),
        pos2(left + (right - left) / 2.0, y),
    );
    let l = editor(&mut h).session.layers()[&id].clone();
    assert_eq!(
        l.frames,
        Some(meme_core::edit::FrameRange { start: 0, end: 4 }),
        "拖白框右端到一半：只在前 4 格出現"
    );
    let rendered = super::renderer()
        .render_all(&editor(&mut h).session.doc(), &app(&mut h).store)
        .unwrap();
    assert_eq!(rendered.frames.len(), 8, "存出來還是 8 格");
    assert!(
        rendered.frames.iter().all(|f| f.delay_cs == 7),
        "1.5× 的延遲：10 → 7"
    );
}
