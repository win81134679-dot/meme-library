//! 主視窗跑起來（egui_kittest，不開視窗、不碰滑鼠鍵盤與剪貼簿）：多選與批次標籤、配對管理、同步進新圖的通知。

use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use meme_core::model::{Change, Lamport, MemeFacts, MemeId, Op, Seq, Time};
use meme_core::store::Store;
use meme_core::token::{self, PairSecret};

use crate::app::{App, Dialog, SnackAction, Startup, arrival_notice, last_sync_text};
use crate::args::{Args, PageArg};
use crate::catalog::Arrival;

const W: f32 = 1180.0;
const H: f32 = 740.0;

struct Fixture {
    _tmp: tempfile::TempDir,
    dir: std::path::PathBuf,
    app: Option<App>,
    lib: Option<Store>,
    page: PageArg,
}

fn harness(n: u8, page: PageArg) -> Harness<'static, Fixture> {
    let (tmp, store, _ids) = crate::catalog::tests::library(n);
    let dir = tmp.path().to_path_buf();
    let state = Fixture {
        _tmp: tmp,
        dir,
        app: None,
        lib: Some(store),
        page,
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
                    let store = s.lib.take().expect("只建一次");
                    let args = Args {
                        timing: true,
                        page: Some(s.page),
                        ..Args::default()
                    };
                    let start = Startup {
                        dir: s.dir.clone(),
                        store,
                        config_file: crate::config::ConfigFile::memory(),
                        binding: crate::services::Binding::Off,
                        other_instance: true,
                        start: crate::resident::Start::Window,
                    };
                    s.app = Some(App::new(ui.ctx().clone(), &args, start).expect("開得起來"));
                }
                let app = s.app.as_mut().expect("剛建好");
                app.tick();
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

fn shown(h: &mut Harness<'static, Fixture>) -> Vec<MemeId> {
    let a = app(h);
    a.shown.iter().map(|&i| a.all[i].id()).collect()
}

/// 圖牆上那張磚的中心（上一格畫出來的位置）。
fn tile_center(h: &mut Harness<'static, Fixture>, id: MemeId) -> Pos2 {
    h.ctx
        .read_response(egui::Id::unique(("tile", id)))
        .expect("這張畫在畫面上")
        .rect
        .center()
}

fn click_with(h: &mut Harness<'static, Fixture>, p: Pos2, modifiers: Modifiers) {
    h.event(Event::PointerMoved(p));
    h.event(Event::PointerButton {
        pos: p,
        button: PointerButton::Primary,
        pressed: true,
        modifiers,
    });
    h.event(Event::PointerButton {
        pos: p,
        button: PointerButton::Primary,
        pressed: false,
        modifiers,
    });
    steps(h, 3);
}

fn changes_of(dir: &std::path::Path, op_type: &str) -> i64 {
    let conn = rusqlite::Connection::open(dir.join(meme_core::store::DB_FILE)).unwrap();
    conn.query_row(
        "SELECT count(*) FROM changes WHERE json_extract(op, '$.type') = ?1",
        [op_type],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn ctrl_and_shift_clicks_pick_pictures_and_esc_leaves() {
    let mut h = harness(6, PageArg::Wall);
    let ids = shown(&mut h);
    let a = tile_center(&mut h, ids[1]);
    click_with(&mut h, a, Modifiers::COMMAND);
    let c = tile_center(&mut h, ids[3]);
    click_with(&mut h, c, Modifiers::SHIFT);
    assert_eq!(
        app(&mut h).selection.ids(),
        [ids[1], ids[2], ids[3]],
        "Ctrl＋點一張、Shift＋點到第 4 張：中間那張也選到"
    );
    assert!(app(&mut h).nav.selected().is_none(), "多選時沒有詳細面板");
    h.get_by_label("已選 3 張");
    let e = tile_center(&mut h, ids[5]);
    click_with(&mut h, e, Modifiers::NONE);
    assert_eq!(app(&mut h).selection.len(), 4, "多選中直接點也是加減");
    click_with(&mut h, e, Modifiers::NONE);
    assert_eq!(app(&mut h).selection.len(), 3);
    h.key_press(Key::Escape);
    steps(&mut h, 2);
    assert!(!app(&mut h).selection.is_active(), "Esc 取消多選");
    let b = tile_center(&mut h, ids[0]);
    click_with(&mut h, b, Modifiers::NONE);
    assert_eq!(
        app(&mut h).nav.selected(),
        Some(ids[0]),
        "不在多選時點一下是開詳細面板"
    );
}

#[test]
fn batch_tags_write_one_change_per_picture_and_tag() {
    let mut h = harness(5, PageArg::Wall);
    let dir = h.state().dir.clone();
    let ids = shown(&mut h);
    {
        let a = app(&mut h);
        meme_core::tags::add(&mut a.store, ids[0], "週末", Time::now()).unwrap();
        meme_core::tags::add(&mut a.store, ids[2], "週末", Time::now()).unwrap();
        for id in &ids[..4] {
            meme_core::tags::add(&mut a.store, *id, "上班", Time::now()).unwrap();
        }
        a.mark_dirty();
    }
    steps(&mut h, 2);
    let before_add = changes_of(&dir, "tag_add");
    let before_remove = changes_of(&dir, "tag_remove");
    {
        let a = app(&mut h);
        for id in &ids[..4] {
            a.click_tile(*id, true, false);
        }
        a.open_batch_tags();
    }
    steps(&mut h, 2);
    h.get_by_label("給 4 張加標籤");
    {
        let b = app(&mut h).batch_tags.as_mut().expect("面板開著");
        b.input = "週五".into();
        b.toggle("週末");
        b.toggle("週末");
        b.toggle("上班");
    }
    app(&mut h).apply_batch_tags();
    steps(&mut h, 2);
    let a = app(&mut h);
    for (k, id) in ids.iter().enumerate() {
        let tags: Vec<String> = a
            .store
            .meme(*id)
            .unwrap()
            .unwrap()
            .tags
            .iter()
            .map(|t| t.as_str().to_string())
            .collect();
        if k < 4 {
            assert!(tags.contains(&"週五".to_string()), "第 {k} 張加了週五");
            assert!(!tags.contains(&"週末".to_string()), "週末拿掉了");
            assert!(!tags.contains(&"上班".to_string()), "上班拿掉了");
        } else {
            assert!(tags.is_empty(), "沒選的那張不動");
        }
    }
    assert_eq!(
        changes_of(&dir, "tag_add") - before_add,
        4,
        "週五：4 張各一筆"
    );
    assert_eq!(
        changes_of(&dir, "tag_remove") - before_remove,
        6,
        "週末 2 筆＋上班 4 筆，沒有的不寫"
    );
    assert!(a.batch_tags.is_none(), "套用後面板收起來");
    assert_eq!(a.selection.len(), 4, "選取留著，可以接著做別的");
}

#[test]
fn batch_delete_moves_each_to_the_trash_and_undo_brings_them_back() {
    let mut h = harness(4, PageArg::Wall);
    let dir = h.state().dir.clone();
    let ids = shown(&mut h);
    let before = changes_of(&dir, "delete");
    {
        let a = app(&mut h);
        a.click_tile(ids[0], true, false);
        a.click_tile(ids[2], true, false);
    }
    steps(&mut h, 1);
    h.key_press(Key::Delete);
    steps(&mut h, 2);
    assert_eq!(changes_of(&dir, "delete") - before, 2, "一張一筆 Delete");
    let a = app(&mut h);
    assert!(!a.selection.is_active());
    assert_eq!(a.all.len(), 2);
    assert_eq!(a.trash.len(), 2);
    let Some(SnackAction::UndoDeleteMany(undo)) = a.snack.as_ref().and_then(|s| s.action.as_ref())
    else {
        panic!("有「復原」");
    };
    let undo = undo.clone();
    a.restore_many(&undo);
    a.reload_if_dirty();
    assert_eq!(a.all.len(), 4, "復原一次還原兩張");
}

#[test]
fn collage_from_the_selection_opens_the_editor_with_those_pictures() {
    let mut h = harness(4, PageArg::Wall);
    let ids = shown(&mut h);
    {
        let a = app(&mut h);
        for id in &ids[..3] {
            a.click_tile(*id, true, false);
        }
        a.collage_selection();
    }
    steps(&mut h, 3);
    let a = app(&mut h);
    assert_eq!(a.nav.editor(), Some(ids[0]));
    let ed = a.editor.as_ref().expect("編輯器開著");
    let meme_core::edit::Base::Collage(c) = ed.base() else {
        panic!("底圖是拼圖");
    };
    assert_eq!(c.layout, meme_core::edit::Layout::Stack3, "3 張用上下 3 格");
    assert_eq!(c.filled().map(|x| x.meme).collect::<Vec<_>>(), ids[..3]);
}

fn pair(store: &mut Store, id: &str, name: &str, at: i64) -> token::PairedDevice {
    let phone: meme_core::model::DeviceId = id.parse().unwrap();
    let (pin, _) = token::new_pin(store, Time(at)).unwrap();
    token::redeem(store, &PairSecret::Pin(pin), &phone, name, Time(at)).unwrap();
    token::paired_devices(store)
        .unwrap()
        .into_iter()
        .find(|d| d.id == phone)
        .unwrap()
}

#[test]
fn removing_a_phone_drops_it_from_the_list_and_revokes_its_token() {
    let mut h = harness(1, PageArg::Settings);
    let now = Time::now().0;
    {
        let a = app(&mut h);
        pair(
            &mut a.store,
            "phone-aaaaaaaaaaaaaaaa",
            "Pixel 9",
            now - 60_000,
        );
        pair(&mut a.store, "phone-bbbbbbbbbbbbbbbb", "iPad", now - 50_000);
        pair(
            &mut a.store,
            "phone-cccccccccccccccc",
            "舊手機",
            now - 40_000,
        );
    }
    std::thread::sleep(std::time::Duration::from_millis(1100));
    steps(&mut h, 3);
    assert_eq!(app(&mut h).devices.len(), 3, "設定頁開著時配對進來的會出現");
    h.get_by_label("舊手機");
    let old = app(&mut h).devices[2].clone();
    app(&mut h).dialog = Some(Dialog::Unpair(old.clone()));
    steps(&mut h, 2);
    h.get_by_label("移除「舊手機」？");
    {
        let a = app(&mut h);
        a.dialog = None;
        a.unpair_device(&old);
    }
    steps(&mut h, 2);
    let a = app(&mut h);
    let names: Vec<&str> = a.devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["Pixel 9", "iPad"], "移除後立刻從名單消失");
    assert!(
        token::paired_devices(&a.store)
            .unwrap()
            .iter()
            .all(|d| d.id != old.id),
        "庫裡的權杖也沒了（手機下一個請求會被拒）"
    );
    assert!(
        a.snack.as_ref().is_some_and(|s| s.text.contains("舊手機")),
        "提示移除了哪一台"
    );
}

#[test]
fn renaming_the_computer_is_what_phones_and_the_qr_see() {
    let mut h = harness(1, PageArg::Settings);
    {
        let a = app(&mut h);
        a.pc_name_input = "  辦公室電腦 ".into();
        a.save_pc_name();
    }
    steps(&mut h, 2);
    let a = app(&mut h);
    assert_eq!(a.store.display_name().unwrap(), "辦公室電腦");
    assert_eq!(a.pc_name(), "辦公室電腦");
    assert_eq!(a.pc_name_input, "辦公室電腦");
    assert!(a.pairing.is_some(), "設定頁重新發了一組帶新名字的配對碼");
}

fn add_from(store: &mut Store, device: &str, seq: u64, template: &MemeFacts) {
    let change = Change {
        device: device.parse().unwrap(),
        seq: Seq(seq),
        lamport: Lamport(1000 + seq),
        at: Time::now(),
        op: Op::AddMeme(MemeFacts {
            id: MemeId::generate(),
            ..template.clone()
        }),
    };
    store.apply(&change).unwrap();
}

#[test]
fn the_server_waking_the_window_shows_a_phones_pictures_at_once() {
    let mut h = harness(1, PageArg::Wall);
    let dir = h.state().dir.clone();
    let template = app(&mut h).all[0].facts.clone();
    let mut server_side = Store::open(&dir).unwrap();
    add_from(&mut server_side, "phone-bbbbbbbbbbbbbbbb", 1, &template);
    steps(&mut h, 1);
    assert_eq!(app(&mut h).all.len(), 1, "還沒到每秒一次的輪詢，也沒被叫醒");
    let flag = app(&mut h).sync_arrived.clone();
    let wake = crate::app::sync_wake(&h.ctx, &flag);
    wake();
    steps(&mut h, 1);
    assert_eq!(app(&mut h).all.len(), 2, "伺服器叫醒後下一格就看得到");
}

#[test]
fn pictures_synced_from_a_phone_raise_one_notice_per_round() {
    let mut h = harness(1, PageArg::Wall);
    let dir = h.state().dir.clone();
    let template = app(&mut h).all[0].facts.clone();
    pair(
        &mut app(&mut h).store,
        "phone-aaaaaaaaaaaaaaaa",
        "Pixel 9",
        Time::now().0,
    );
    let mut server_side = Store::open(&dir).unwrap();
    for seq in 1..=3 {
        add_from(&mut server_side, "phone-aaaaaaaaaaaaaaaa", seq, &template);
    }
    std::thread::sleep(std::time::Duration::from_millis(1100));
    steps(&mut h, 3);
    assert_eq!(
        app(&mut h).debug.notices,
        vec![(
            "從 Pixel 9 收到 3 張新圖".to_string(),
            "打開梗圖庫，排在圖牆最前面".to_string()
        )],
        "同一輪 3 張合成一則"
    );
    meme_core::ingest::add(
        &mut app(&mut h).store,
        &crate::catalog::tests::png(99, 50, 40),
        meme_core::model::Source::Clipboard,
    )
    .unwrap();
    app(&mut h).mark_dirty();
    steps(&mut h, 2);
    assert_eq!(app(&mut h).debug.notices.len(), 1, "自己收的圖不通知");
}

#[test]
fn notice_and_last_sync_wording() {
    assert_eq!(arrival_notice(&[]), None);
    let two = arrival_notice(&[
        Arrival {
            name: "Pixel 9".into(),
            count: 2,
        },
        Arrival {
            name: String::new(),
            count: 1,
        },
    ])
    .unwrap();
    assert_eq!(two.0, "從 2 台裝置收到 3 張新圖");
    assert_eq!(two.1, "Pixel 9 2 張、手機 1 張");
    let now = Time(1_765_000_000_000);
    assert_eq!(last_sync_text(None, now), "還沒同步過");
    assert_eq!(
        last_sync_text(Some(Time(now.0 - 125_000)), now),
        "2 分鐘前同步"
    );
    assert_eq!(
        last_sync_text(Some(Time(now.0 - 8 * 24 * 3600 * 1000)), now),
        format!(
            "{}同步",
            crate::ui::detail::date(Time(now.0 - 8 * 24 * 3600 * 1000))
        ),
        "一週以上寫日期"
    );
}

#[test]
fn related_link_lists_only_the_versions_edited_from_this_picture() {
    let mut h = harness(3, PageArg::Wall);
    let ids = shown(&mut h);
    let original = *ids.last().expect("有三張");
    let added = meme_core::ingest::add_derived(
        &mut app(&mut h).store,
        &crate::catalog::tests::png(201, 64, 48),
        meme_core::model::Source::Editor,
        Some(meme_core::model::Derived {
            from: original,
            edit_doc: meme_core::edit::EditDoc::single(original),
        }),
    )
    .unwrap();
    let meme_core::ingest::Added::New(edited) = added else {
        panic!("另存的圖應該是新的：{added:?}");
    };
    app(&mut h).mark_dirty();
    steps(&mut h, 3);
    let at = tile_center(&mut h, original);
    click_with(&mut h, at, Modifiers::NONE);
    h.get_by_label("改過的版本 1 張").scroll_to_me();
    steps(&mut h, 3);
    let link = h.get_by_label("改過的版本 1 張").rect();
    assert!(link.bottom() <= H, "詳細面板捲得到資訊列：{link:?}");
    h.get_by_label("改過的版本 1 張").click();
    steps(&mut h, 3);
    let a = app(&mut h);
    assert_eq!(a.filter.derived_of, Some(original), "篩的是這張改出來的");
    assert_eq!(shown(&mut h), vec![edited], "圖牆只剩改過的版本");
}

#[test]
fn pressing_install_hands_the_checked_file_to_the_launcher_and_quits() {
    use crate::updater::tests::Recorder;
    use crate::updater::{Phase, Updater};
    use meme_core::update::{Asset, Offer, Source, TrustedKey};
    use sha2::Digest as _;

    let mut h = harness(1, PageArg::Settings);
    let dir = h.state().dir.join("downloads");
    std::fs::create_dir_all(&dir).unwrap();
    let body = b"pretend installer".to_vec();
    let path = dir.join("meme-library-setup-0.2.0.exe");
    std::fs::write(&path, &body).unwrap();
    let hex: String = sha2::Sha256::digest(&body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let asset: Asset = serde_json::from_value(serde_json::json!({
        "name": "meme-library-setup-0.2.0.exe", "url": "http://127.0.0.1:1/x",
        "size": body.len(), "sha256": hex,
    }))
    .unwrap();
    let rec = Recorder::default();
    {
        let a = app(&mut h);
        let mut u = Updater::with(
            Source {
                manifest_url: "http://127.0.0.1:1/update.json".into(),
            },
            TrustedKey::release(),
            dir.clone(),
            Box::new(rec.clone()),
        );
        u.phase = Phase::Ready {
            offer: Offer {
                version: "0.2.0".parse().unwrap(),
                published: "2026-12-07".into(),
                notes: "測試".into(),
                asset,
            },
            path: path.clone(),
        };
        a.updater = u;
    }
    steps(&mut h, 2);
    h.get_by_label("安裝").scroll_to_me();
    steps(&mut h, 3);
    assert!(
        h.get_by_label("安裝").rect().bottom() <= H,
        "捲得到「安裝」"
    );
    assert!(!app(&mut h).resident.quitting, "還沒按安裝");
    h.get_by_label("安裝").click();
    steps(&mut h, 2);
    assert_eq!(*rec.0.lock().unwrap(), vec![path], "開的是核對過的那個檔");
    assert!(app(&mut h).resident.quitting, "開了安裝程式就結束自己");
}
