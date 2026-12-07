//! 兩個庫各自隨機 200 筆操作，中間隨機穿插部分拉、部分推、重放舊的一頁、套用了卻沒存游標（當機）、
//! 反方向同步；最後跑一輪完整同步，兩邊的 `meme dump` 要逐字相同。
//! 再把電腦日誌裡的全部 `Change` 打亂、隨機重複，套進記憶體的 `Library`，每張圖要跟 sqlite 的一樣（與順序無關）。

use meme_core::model::{
    Change, Library, MediaKind, MemeFacts, MemeId, Op, PHash, Sha256, Source, TagId, Time,
};
use meme_core::store::Store;
use meme_core::sync::{self, LocalPeer, LogPos, Page, SyncOptions};
use proptest::prelude::*;

#[derive(Debug, Clone, Copy)]
enum Side {
    Pc,
    Phone,
}

#[derive(Debug, Clone)]
enum OpSpec {
    Add { slot: usize, sha: usize },
    Note { target: usize, text: usize },
    TagAdd { target: usize, tag: usize },
    TagRemove { target: usize, tag: usize },
    Favorite { target: usize, on: bool },
    Used { target: usize, at: i64 },
    Delete { target: usize },
    Restore { target: usize },
}

/// 每台各有 6 個自己收的 id；改動可以指向任何一台的 id（含對方還沒同步過來、或從沒被收的）。
const SLOTS: usize = 6;
const SHAS: usize = 4;
const NOTES: [&str; 4] = ["", "週五", "加班", "準時下班"];
const TAGS: [&str; 3] = ["心累", "LOL", "老闆"];

fn op_spec() -> impl Strategy<Value = OpSpec> {
    let target = 0..SLOTS * 2 + 2;
    prop_oneof![
        3 => (0..SLOTS, 0..SHAS).prop_map(|(slot, sha)| OpSpec::Add { slot, sha }),
        2 => (target.clone(), 0..NOTES.len()).prop_map(|(target, text)| OpSpec::Note { target, text }),
        3 => (target.clone(), 0..TAGS.len()).prop_map(|(target, tag)| OpSpec::TagAdd { target, tag }),
        2 => (target.clone(), 0..TAGS.len()).prop_map(|(target, tag)| OpSpec::TagRemove { target, tag }),
        1 => (target.clone(), any::<bool>()).prop_map(|(target, on)| OpSpec::Favorite { target, on }),
        2 => (target.clone(), 0i64..1_000).prop_map(|(target, at)| OpSpec::Used { target, at }),
        1 => target.clone().prop_map(|target| OpSpec::Delete { target }),
        1 => target.prop_map(|target| OpSpec::Restore { target }),
    ]
}

fn meme_id(index: usize) -> MemeId {
    MemeId::from_parts(1_765_000_000_000, 1_000 + index as u128)
}

fn sha(index: usize) -> Sha256 {
    format!("{:02x}", 0xa0 + index).repeat(32).parse().unwrap()
}

fn tag(i: usize) -> TagId {
    TAGS[i].parse().unwrap()
}

fn to_op(side: Side, spec: &OpSpec) -> Op {
    let id = |t: usize| meme_id(t);
    match *spec {
        OpSpec::Add { slot, sha: s } => {
            let index = match side {
                Side::Pc => slot,
                Side::Phone => SLOTS + slot,
            };
            Op::AddMeme(MemeFacts {
                id: meme_id(index),
                sha256: sha(s),
                phash: PHash(s as u64),
                kind: MediaKind::Png,
                width: 10,
                height: 10,
                bytes: 100,
                added_at: Time(index as i64),
                source: Source::Clipboard,
                derived_from: None,
            })
        }
        OpSpec::Note { target, text } => Op::SetNote {
            id: id(target),
            note: NOTES[text].into(),
        },
        OpSpec::TagAdd { target, tag: t } => Op::TagAdd {
            id: id(target),
            tag: tag(t),
        },
        OpSpec::TagRemove { target, tag: t } => Op::TagRemove {
            id: id(target),
            tag: tag(t),
        },
        OpSpec::Favorite { target, on } => Op::SetFavorite { id: id(target), on },
        OpSpec::Used { target, at } => Op::Used {
            id: id(target),
            at: Time(at),
        },
        OpSpec::Delete { target } => Op::Delete { id: id(target) },
        OpSpec::Restore { target } => Op::Restore { id: id(target) },
    }
}

/// 一步：0–8 電腦做下一筆、9–17 手機做下一筆，18–24 是同步事件；`n` 是那一步的頁大小。
#[derive(Debug, Clone)]
struct Step {
    kind: u8,
    n: usize,
}

fn step() -> impl Strategy<Value = Step> {
    (0u8..25, 1usize..25).prop_map(|(kind, n)| Step { kind, n })
}

struct World {
    _dirs: (tempfile::TempDir, tempfile::TempDir),
    pc: Store,
    phone: Store,
    last_page: Option<Page>,
    last_push: Vec<Change>,
}

impl World {
    fn new() -> World {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        World {
            pc: Store::init(a.path()).unwrap(),
            phone: Store::init(b.path()).unwrap(),
            _dirs: (a, b),
            last_page: None,
            last_push: Vec::new(),
        }
    }

    fn local(&mut self, side: Side, spec: &OpSpec, at: i64) {
        let store = match side {
            Side::Pc => &mut self.pc,
            Side::Phone => &mut self.phone,
        };
        store.record(to_op(side, spec), Time(at)).unwrap();
    }

    fn phone_pulls(&mut self, n: usize, save_cursor: bool) {
        let pc_dev = self.pc.device().clone();
        let since = sync::pulled_pos(&self.phone, &pc_dev).unwrap();
        let page = sync::export_page(&self.pc, since, n).unwrap();
        if save_cursor {
            sync::apply_page(&mut self.phone, &pc_dev, &page).unwrap();
        } else {
            for c in &page.changes {
                self.phone.apply(c).unwrap();
            }
        }
        self.last_page = Some(page);
    }

    fn phone_pushes(&mut self, n: usize) {
        let me = self.phone.device().clone();
        let have = sync::have_from(&self.pc, &me).unwrap();
        let batch = sync::own_changes_after(&self.phone, have, n).unwrap();
        sync::accept_push(&mut self.pc, &me, &batch).unwrap();
        self.last_push = batch;
    }

    fn step(&mut self, s: &Step) {
        match s.kind {
            18 | 19 => self.phone_pulls(s.n, true),
            20 => self.phone_pushes(s.n),
            21 => {
                if let Some(page) = self.last_page.clone() {
                    let pc_dev = self.pc.device().clone();
                    sync::apply_page(&mut self.phone, &pc_dev, &page).unwrap();
                }
            }
            22 => self.phone_pulls(s.n, false),
            23 => {
                let me = self.phone.device().clone();
                let batch = self.last_push.clone();
                sync::accept_push(&mut self.pc, &me, &batch).unwrap();
            }
            24 => {
                let asker = self.pc.device().clone();
                let mut peer = LocalPeer {
                    host: &mut self.phone,
                    asker,
                };
                sync::run(&mut self.pc, &mut peer, SyncOptions::default()).unwrap();
            }
            _ => unreachable!(),
        }
    }
}

fn all_changes(store: &Store) -> Vec<Change> {
    let mut out = Vec::new();
    let mut since = LogPos(0);
    loop {
        let page = sync::export_page(store, since, sync::PAGE_MAX).unwrap();
        out.extend(page.changes);
        since = page.next;
        if !page.more {
            return out;
        }
    }
}

/// splitmix64：打亂與重複要可重現，用 proptest 給的種子。
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn sync_two_libraries_with_random_interleaving_and_replays_converge(
        pc_ops in prop::collection::vec(op_spec(), 200),
        phone_ops in prop::collection::vec(op_spec(), 200),
        steps in prop::collection::vec(step(), 520..600),
        seed in any::<u64>(),
    ) {
        let mut w = World::new();
        let (mut pi, mut qi) = (0, 0);
        let mut clock = 0i64;
        for s in &steps {
            clock += 1;
            match s.kind {
                0..=8 if pi < pc_ops.len() => { w.local(Side::Pc, &pc_ops[pi], clock); pi += 1; }
                9..=17 if qi < phone_ops.len() => { w.local(Side::Phone, &phone_ops[qi], clock); qi += 1; }
                0..=17 => {}
                _ => w.step(s),
            }
        }
        for spec in &pc_ops[pi..] { clock += 1; w.local(Side::Pc, spec, clock); }
        for spec in &phone_ops[qi..] { clock += 1; w.local(Side::Phone, spec, clock); }

        let asker = w.phone.device().clone();
        let mut peer = LocalPeer { host: &mut w.pc, asker };
        sync::run(&mut w.phone, &mut peer, SyncOptions::default()).unwrap();

        let pc_dump = sync::dump(&w.pc).unwrap();
        prop_assert_eq!(&pc_dump, &sync::dump(&w.phone).unwrap(), "一輪完整同步後兩邊要一樣");

        let changes = all_changes(&w.pc);
        prop_assert_eq!(changes.len(), 400, "兩台各 200 筆，一筆不多一筆不少");
        let mut shuffled = changes.clone();
        let mut rng = Rng(seed);
        for i in (1..shuffled.len()).rev() {
            shuffled.swap(i, rng.below(i + 1));
        }
        for _ in 0..40 {
            let c = changes[rng.below(changes.len())].clone();
            let at = rng.below(shuffled.len() + 1);
            shuffled.insert(at, c);
        }
        let mut model = Library::default();
        for c in &shuffled {
            model.apply(c);
        }
        for index in 0..SLOTS * 2 + 2 {
            let id = meme_id(index);
            prop_assert_eq!(w.pc.meme(id).unwrap(), model.meme(id), "{} 跟到達順序無關", id);
        }
    }
}
