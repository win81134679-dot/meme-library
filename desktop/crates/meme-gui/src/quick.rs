//! 快速面板的狀態：開著沒、搜尋框裡的字、選到第幾張，以及每個按鍵會造成什麼（`step`）。
//! 畫面在 `ui\quick.rs`，複製、編輯這些副作用由 `App` 照 `Effect` 去做。
//!
//! 面板一關就不再理任何按鍵：連按兩次 Enter 只會複製一張、只記一筆 `Used`。

use std::collections::HashSet;
use std::time::Instant;

use meme_core::model::MemeId;

use crate::catalog::Item;
use crate::layout::{self, Layout};

const HOME_EACH: usize = 4;
pub const RESULT_LIMIT: usize = 40;
/// 沒打字時最多放幾張：跟搜尋結果一樣多，一屏放不下就捲。
const HOME_LIMIT: usize = RESULT_LIMIT;
/// 等高列的目標列高；一般比例的梗圖一列放三、四張。
pub const ROW_H: f32 = 120.0;
pub const GAP: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Closed,
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Up,
    Down,
    Left,
    Right,
    /// 複製並關閉。
    Enter,
    /// 複製但面板留著。
    CtrlEnter,
    /// 用編輯器開選到的那張。
    CtrlE,
    Esc,
    /// 滑鼠點了第幾張：複製並關閉。
    Click(usize),
    /// 使用者點到別的視窗。
    FocusLost,
    /// 搜尋框的字變了，選取回到第一張。
    QueryChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    None,
    Copy {
        id: MemeId,
        close: bool,
    },
    Edit(MemeId),
    /// 收起來；`restore_focus` 是要不要把前景還給叫出面板前的視窗（點到別處時不還）。
    Close {
        restore_focus: bool,
    },
}

/// 分區是哪一種，決定標題與首頁的快捷鍵提示。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shelf {
    RecentlyUsed,
    MostUsed,
    /// 首頁其餘的圖，新加的在前，把面板排滿。
    RecentlyAdded,
    /// 搜尋結果（標題另外畫「符合 N 張」）。
    Matches,
}

impl Shelf {
    pub fn label(self) -> &'static str {
        match self {
            Shelf::RecentlyUsed => "最近用過",
            Shelf::MostUsed => "最常用",
            Shelf::RecentlyAdded => "最近加入",
            Shelf::Matches => "",
        }
    }
}

/// 面板上一個分區。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub shelf: Shelf,
    pub ids: Vec<MemeId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewKind {
    /// 沒打字：最近用過、最常用，再用最近加入的排滿。
    Home,
    Results,
    NoResults,
    EmptyLibrary,
}

/// 面板上的一張圖：第幾列、左右邊在哪（等高列裡每張寬度不同，上下鍵靠這個找正上、正下方那張）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tile {
    pub id: MemeId,
    pub row: usize,
    pub left: f32,
    pub right: f32,
}

impl Tile {
    fn center(&self) -> f32 {
        (self.left + self.right) / 2.0
    }
}

/// 從第 `from` 張往上（`dir` = -1）或往下（1）一列：落在跟目前這張中心同一條直線上的那張，
/// 那條線沒有圖（列比較短）就取中心最近的。沒有那一列就留在原地。
fn vertical(tiles: &[Tile], from: usize, dir: isize) -> usize {
    let here = tiles[from];
    let Some(row) = here.row.checked_add_signed(dir) else {
        return from;
    };
    let x = here.center();
    let distance = |t: &Tile| {
        if (t.left..=t.right).contains(&x) {
            0.0
        } else {
            (t.center() - x).abs()
        }
    };
    tiles
        .iter()
        .enumerate()
        .filter(|(_, t)| t.row == row)
        .min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)))
        .map_or(from, |(i, _)| i)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub kind: ViewKind,
    pub sections: Vec<Section>,
    /// 搜尋命中幾張（畫面上最多放 `RESULT_LIMIT` 張）。
    pub matches: usize,
}

pub struct Quick {
    pub phase: Phase,
    pub query: String,
    pub selected: usize,
    /// 這次叫出來的時間（快捷鍵按下那一刻），量 `hotkey_to_frame_ms` 用。
    pub opened_at: Option<Instant>,
    /// 開了之後畫了幾格。
    pub frames: u32,
    pub focus_search: bool,
    /// 開了之後拿到過焦點沒；拿到過再失去才算「點到別的視窗」。
    pub was_focused: bool,
    /// 方向鍵換了選取：下一格把選到的那張捲進畫面。
    pub scroll: bool,
    pub error: Option<String>,
    pub view: Option<(String, u64, View)>,
}

impl Default for Quick {
    fn default() -> Quick {
        Quick {
            phase: Phase::Closed,
            query: String::new(),
            selected: 0,
            opened_at: None,
            frames: 0,
            focus_search: false,
            was_focused: false,
            scroll: false,
            error: None,
            view: None,
        }
    }
}

impl Quick {
    pub fn is_open(&self) -> bool {
        self.phase == Phase::Open
    }

    /// 每次叫出來都從空白的搜尋框、選第一張開始。
    pub fn open(&mut self, at: Instant) {
        *self = Quick {
            phase: Phase::Open,
            opened_at: Some(at),
            focus_search: true,
            ..Quick::default()
        };
    }

    pub fn close(&mut self) {
        self.phase = Phase::Closed;
    }

    /// 複製失敗：面板開回來，把原因寫在上面。
    pub fn fail(&mut self, reason: String) {
        self.phase = Phase::Open;
        self.error = Some(reason);
    }

    /// `tiles` 是面板上的每張圖與它排在哪，順序是各分區依序攤平（Enter、點第幾張都照這個順序）。
    pub fn step(&mut self, input: Input, tiles: &[Tile]) -> Effect {
        if self.phase == Phase::Closed {
            return Effect::None;
        }
        let n = tiles.len();
        self.selected = self.selected.min(n.saturating_sub(1));
        self.scroll = matches!(
            input,
            Input::Up | Input::Down | Input::Left | Input::Right | Input::QueryChanged
        );
        let id_at = |i: usize| tiles.get(i).map(|t| t.id);
        match input {
            Input::Left => self.selected = self.selected.saturating_sub(1),
            Input::Right => self.selected = (self.selected + 1).min(n.saturating_sub(1)),
            Input::Up | Input::Down if n > 0 => {
                self.selected = vertical(
                    tiles,
                    self.selected,
                    if input == Input::Up { -1 } else { 1 },
                );
            }
            Input::Up | Input::Down => {}
            Input::QueryChanged => self.selected = 0,
            Input::Enter | Input::CtrlEnter => {
                let Some(id) = id_at(self.selected) else {
                    return Effect::None;
                };
                let close = input == Input::Enter;
                if close {
                    self.close();
                }
                return Effect::Copy { id, close };
            }
            Input::Click(i) => {
                let Some(id) = id_at(i) else {
                    return Effect::None;
                };
                self.selected = i;
                self.close();
                return Effect::Copy { id, close: true };
            }
            Input::CtrlE => {
                let Some(id) = id_at(self.selected) else {
                    return Effect::None;
                };
                self.close();
                return Effect::Edit(id);
            }
            Input::Esc | Input::FocusLost => {
                self.close();
                return Effect::Close {
                    restore_focus: input == Input::Esc,
                };
            }
        }
        Effect::None
    }
}

/// 沒打字時：最近用過的 4 張、最常用的 4 張，其餘照加入時間新到舊排滿到 `HOME_LIMIT` 張，三區不重複。
/// `recent` 照最近使用排好，`all` 是庫裡全部（含使用次數）。
pub fn home(recent: &[Item], all: &[Item]) -> View {
    if all.is_empty() {
        return View {
            kind: ViewKind::EmptyLibrary,
            sections: Vec::new(),
            matches: 0,
        };
    }
    let recent_ids: Vec<MemeId> = recent.iter().take(HOME_EACH).map(Item::id).collect();
    let mut used: Vec<&Item> = all
        .iter()
        .filter(|i| i.use_count > 0 && !recent_ids.contains(&i.id()))
        .collect();
    used.sort_by(|a, b| {
        b.use_count
            .cmp(&a.use_count)
            .then(b.last_used_at.cmp(&a.last_used_at))
    });
    let frequent: Vec<MemeId> = used.iter().take(HOME_EACH).map(|i| i.id()).collect();
    let shown: HashSet<MemeId> = recent_ids.iter().chain(&frequent).copied().collect();
    let mut rest: Vec<&Item> = all.iter().filter(|i| !shown.contains(&i.id())).collect();
    rest.sort_by_key(|i| std::cmp::Reverse(i.facts.added_at));
    let added: Vec<MemeId> = rest
        .iter()
        .take(HOME_LIMIT.saturating_sub(shown.len()))
        .map(|i| i.id())
        .collect();
    let sections = [
        (Shelf::RecentlyUsed, recent_ids),
        (Shelf::MostUsed, frequent),
        (Shelf::RecentlyAdded, added),
    ]
    .into_iter()
    .filter(|(_, ids)| !ids.is_empty())
    .map(|(shelf, ids)| Section { shelf, ids })
    .collect();
    View {
        kind: ViewKind::Home,
        sections,
        matches: 0,
    }
}

/// 搜尋結果：命中的照使用次數多到少排（次數一樣的保留相關度順序），最多放 `RESULT_LIMIT` 張。
pub fn results(hits: &[MemeId], use_count: impl Fn(MemeId) -> u32) -> View {
    let mut ranked: Vec<(usize, MemeId)> = hits.iter().copied().enumerate().collect();
    ranked.sort_by(|a, b| use_count(b.1).cmp(&use_count(a.1)).then(a.0.cmp(&b.0)));
    let ids: Vec<MemeId> = ranked
        .into_iter()
        .take(RESULT_LIMIT)
        .map(|(_, id)| id)
        .collect();
    View {
        kind: if ids.is_empty() {
            ViewKind::NoResults
        } else {
            ViewKind::Results
        },
        sections: vec![Section {
            shelf: Shelf::Matches,
            ids,
        }],
        matches: hits.len(),
    }
}

/// 每一區排成等高列（跟主視窗圖牆同一支 `layout::justify`：照圖的比例、不裁圖），
/// 再把每張攤平成方向鍵用的 `Tile`（各區依序、列號跨區連續）。畫面與按鍵都從這裡拿，兩邊不會對不上。
pub fn arrange(v: &View, width: f32, aspect: impl Fn(MemeId) -> f32) -> (Vec<Layout>, Vec<Tile>) {
    let mut layouts = Vec::with_capacity(v.sections.len());
    let mut tiles = Vec::new();
    let mut row0 = 0;
    for section in &v.sections {
        let aspects: Vec<f32> = section.ids.iter().map(|id| aspect(*id)).collect();
        let lay = layout::justify(&aspects, width, ROW_H, GAP);
        for (r, row) in lay.rows.iter().enumerate() {
            for k in row.items.clone() {
                let cell = lay.cells[k];
                tiles.push(Tile {
                    id: section.ids[k],
                    row: row0 + r,
                    left: cell.left(),
                    right: cell.right(),
                });
            }
        }
        row0 += lay.rows.len();
        layouts.push(lay);
    }
    (layouts, tiles)
}

/// 找不到時建議的短關鍵字：前兩個字（「加班到天亮」→「加班」）；本來就很短就不建議。
pub fn shorter(query: &str) -> Option<String> {
    let q = query.trim();
    (q.chars().count() > 2).then(|| q.chars().take(2).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use meme_core::model::Time;

    fn ids(n: usize) -> Vec<MemeId> {
        (0..n).map(|_| MemeId::generate()).collect()
    }

    fn items(v: &View) -> Vec<MemeId> {
        v.sections.iter().flat_map(|s| s.ids.clone()).collect()
    }

    fn open() -> Quick {
        let mut q = Quick::default();
        q.open(Instant::now());
        q
    }

    /// 每列給每張的寬度，間距 8，排成面板上的樣子。
    fn rows(widths: &[&[f32]]) -> Vec<Tile> {
        let mut out = Vec::new();
        for (row, ws) in widths.iter().enumerate() {
            let mut x = 0.0;
            for w in *ws {
                out.push(Tile {
                    id: MemeId::generate(),
                    row,
                    left: x,
                    right: x + w,
                });
                x += w + 8.0;
            }
        }
        out
    }

    fn line(n: usize) -> Vec<Tile> {
        rows(&[&vec![100.0; n]])
    }

    #[test]
    fn enter_copies_the_selected_one_and_a_second_enter_does_nothing() {
        let items = line(6);
        let mut q = open();
        assert_eq!(q.step(Input::Right, &items), Effect::None);
        assert_eq!(
            q.step(Input::Enter, &items),
            Effect::Copy {
                id: items[1].id,
                close: true
            }
        );
        assert!(!q.is_open());
        assert_eq!(q.step(Input::Enter, &items), Effect::None, "關了就不再複製");
        assert_eq!(q.step(Input::Click(0), &items), Effect::None);
    }

    #[test]
    fn ctrl_enter_copies_and_stays_open() {
        let items = line(3);
        let mut q = open();
        assert_eq!(
            q.step(Input::CtrlEnter, &items),
            Effect::Copy {
                id: items[0].id,
                close: false
            }
        );
        assert!(q.is_open());
    }

    #[test]
    fn arrows_follow_the_picture_straight_above_or_below_in_uneven_rows() {
        // 0:[0,200] 1:[208,308] 2:[316,548]
        // 3:[0,80] 4:[88,388] 5:[396,548]
        // 6:[0,150]
        let items = rows(&[&[200.0, 100.0, 232.0], &[80.0, 300.0, 152.0], &[150.0]]);
        let mut q = open();
        q.step(Input::Left, &items);
        assert_eq!(q.selected, 0, "最左邊不再往左");
        q.step(Input::Up, &items);
        assert_eq!(q.selected, 0, "第一列不再往上");
        q.step(Input::Down, &items);
        assert_eq!(q.selected, 4, "第 0 張的中心 100 落在第 4 張（88–388）裡");
        q.step(Input::Up, &items);
        assert_eq!(q.selected, 1, "第 4 張的中心 238 落在第 1 張（208–308）裡");
        q.selected = 2;
        q.step(Input::Down, &items);
        assert_eq!(q.selected, 5);
        q.step(Input::Down, &items);
        assert_eq!(q.selected, 6, "最後一列只有一張、不在正下方，就取最近的");
        q.step(Input::Down, &items);
        assert_eq!(q.selected, 6, "沒有下一列");
        q.step(Input::Right, &items);
        assert_eq!(q.selected, 6, "最後一張不再往右");
        q.selected = 2;
        q.step(Input::Right, &items);
        assert_eq!(q.selected, 3, "往右走到列尾就接下一列的第一張");
        q.step(Input::QueryChanged, &items);
        assert_eq!(q.selected, 0, "打字後回到第一張");
    }

    #[test]
    fn esc_focus_loss_and_edit_close_the_panel() {
        let items = line(2);
        let mut q = open();
        assert_eq!(
            q.step(Input::Esc, &items),
            Effect::Close {
                restore_focus: true
            }
        );
        assert!(!q.is_open());
        let mut q = open();
        assert_eq!(
            q.step(Input::FocusLost, &items),
            Effect::Close {
                restore_focus: false
            },
            "點到別的視窗就不把前景搶回去"
        );
        let mut q = open();
        q.step(Input::Right, &items);
        assert_eq!(q.step(Input::CtrlE, &items), Effect::Edit(items[1].id));
        assert!(!q.is_open());
    }

    #[test]
    fn nothing_to_copy_keeps_the_panel_open() {
        let mut q = open();
        assert_eq!(q.step(Input::Enter, &[]), Effect::None);
        assert_eq!(q.step(Input::Down, &[]), Effect::None);
        assert_eq!(q.step(Input::Click(3), &line(2)), Effect::None);
        assert!(q.is_open());
    }

    #[test]
    fn a_failed_copy_reopens_with_the_reason_and_reopening_starts_fresh() {
        let items = line(2);
        let mut q = open();
        q.query = "下班".into();
        q.step(Input::Right, &items);
        q.step(Input::Enter, &items);
        q.fail("原圖打不開".into());
        assert!(q.is_open());
        assert_eq!(q.error.as_deref(), Some("原圖打不開"));
        assert_eq!(q.query, "下班", "失敗時打的字還在");
        q.close();
        q.open(Instant::now());
        assert_eq!(
            (q.query.as_str(), q.selected, q.error.clone()),
            ("", 0, None)
        );
        assert!(q.focus_search);
    }

    thread_local! {
        static FACTS: meme_core::model::MemeFacts = {
            let (_tmp, store, ids) = crate::catalog::tests::library(1);
            store.meme(ids[0]).unwrap().unwrap().facts
        };
    }

    fn item(id: MemeId, use_count: u32, last_used: Option<i64>, added: i64) -> Item {
        let mut facts = FACTS.with(Clone::clone);
        facts.id = id;
        facts.added_at = Time(added);
        Item {
            facts,
            favorite: false,
            use_count,
            last_used_at: last_used.map(Time),
            deleted_at: None,
        }
    }

    #[test]
    fn home_shows_recent_then_most_used_without_repeats() {
        let id = ids(7);
        let all = vec![
            item(id[0], 9, Some(10), 1),
            item(id[1], 1, Some(90), 2),
            item(id[2], 5, Some(50), 3),
            item(id[3], 5, Some(60), 4),
            item(id[4], 0, None, 5),
            item(id[5], 2, Some(80), 6),
            item(id[6], 3, Some(70), 7),
        ];
        let recent = vec![all[1].clone(), all[5].clone()];
        let v = home(&recent, &all);
        assert_eq!(v.kind, ViewKind::Home);
        assert_eq!(v.sections[0].shelf, Shelf::RecentlyUsed);
        assert_eq!(v.sections[0].ids, vec![id[1], id[5]]);
        assert_eq!(v.sections[1].shelf, Shelf::MostUsed);
        assert_eq!(
            v.sections[1].ids,
            vec![id[0], id[3], id[2], id[6]],
            "次數一樣的，最近用過的在前；已經在「最近用過」的不重複"
        );
        assert_eq!(v.sections[2].shelf, Shelf::RecentlyAdded);
        assert_eq!(v.sections[2].ids, vec![id[4]], "沒用過的那張接在後面");
        assert_eq!(items(&v).len(), 7);
    }

    fn distinct(v: &View) -> bool {
        let all = items(v);
        all.iter().collect::<HashSet<_>>().len() == all.len()
    }

    /// 使用者回報的情況：剛匯入 19 張、只用過 1 張。
    #[test]
    fn home_with_one_used_picture_fills_the_panel_with_the_rest() {
        let id = ids(19);
        let all: Vec<Item> = (0..19)
            .map(|k| {
                let used = k == 7;
                item(id[k], u32::from(used), used.then_some(100), k as i64)
            })
            .collect();
        let v = home(&[all[7].clone()], &all);
        let shelves: Vec<Shelf> = v.sections.iter().map(|s| s.shelf).collect();
        assert_eq!(shelves, vec![Shelf::RecentlyUsed, Shelf::RecentlyAdded]);
        assert_eq!(v.sections[0].ids, vec![id[7]]);
        let newest_first: Vec<MemeId> = (0..19).rev().filter(|&k| k != 7).map(|k| id[k]).collect();
        assert_eq!(v.sections[1].ids, newest_first, "其餘 18 張新加的在前");
        assert!(distinct(&v));

        let (_, tiles) = arrange(&v, 548.0, |_| 1.0);
        assert_eq!(tiles.len(), 19, "畫面上每張都有位置");
        let mut q = open();
        q.step(Input::Down, &tiles);
        assert_eq!(
            tiles[q.selected].id, id[18],
            "從用過的那張往下走到最近加入的第一張"
        );
        q.step(Input::Up, &tiles);
        assert_eq!(q.selected, 0);
        q.step(Input::Right, &tiles);
        assert_eq!(
            q.step(Input::Enter, &tiles),
            Effect::Copy {
                id: id[18],
                close: true
            },
            "往右也能跨到下一區"
        );
    }

    #[test]
    fn home_of_a_well_used_library_stops_at_the_limit_without_repeats() {
        let id = ids(60);
        let all: Vec<Item> = (0..60)
            .map(|k| {
                let count = if k >= 48 { k as u32 - 47 } else { 0 };
                item(id[k], count, (count > 0).then_some(k as i64), k as i64)
            })
            .collect();
        let mut recent: Vec<Item> = all[48..].to_vec();
        recent.sort_by_key(|i| std::cmp::Reverse(i.last_used_at));
        let v = home(&recent, &all);
        let sizes: Vec<(Shelf, usize)> =
            v.sections.iter().map(|s| (s.shelf, s.ids.len())).collect();
        assert_eq!(
            sizes,
            vec![
                (Shelf::RecentlyUsed, 4),
                (Shelf::MostUsed, 4),
                (Shelf::RecentlyAdded, HOME_LIMIT - 8)
            ]
        );
        assert_eq!(v.sections[0].ids, vec![id[59], id[58], id[57], id[56]]);
        assert_eq!(v.sections[1].ids, vec![id[55], id[54], id[53], id[52]]);
        assert_eq!(
            v.sections[2].ids[0], id[51],
            "最近加入從還沒出現過的最新一張開始"
        );
        assert!(distinct(&v));
        assert_eq!(items(&v).len(), HOME_LIMIT);
    }

    #[test]
    fn home_falls_back_to_recently_added_and_empty_library_is_its_own_state() {
        let id = ids(3);
        let all = vec![
            item(id[0], 0, None, 1),
            item(id[1], 0, None, 3),
            item(id[2], 0, None, 2),
        ];
        let v = home(&[], &all);
        assert_eq!(v.sections.len(), 1);
        assert_eq!(v.sections[0].shelf, Shelf::RecentlyAdded);
        assert_eq!(v.sections[0].ids, vec![id[1], id[2], id[0]]);
        assert_eq!(home(&[], &[]).kind, ViewKind::EmptyLibrary);

        let id = ids(50);
        let all: Vec<Item> = (0..50).map(|k| item(id[k], 0, None, k as i64)).collect();
        let v = home(&[], &all);
        assert_eq!(v.sections.len(), 1);
        assert_eq!(
            v.sections[0].ids.len(),
            HOME_LIMIT,
            "沒用過的庫也排滿，不是只放 8 張"
        );
        assert_eq!(v.sections[0].ids[0], id[49]);
    }

    #[test]
    fn results_put_the_most_used_first_and_keep_relevance_for_ties() {
        let id = ids(4);
        let counts = [0u32, 7, 0, 2];
        let count = |x: MemeId| counts[id.iter().position(|y| *y == x).unwrap()];
        let v = results(&id, count);
        assert_eq!(v.kind, ViewKind::Results);
        assert_eq!(v.matches, 4);
        assert_eq!(items(&v), vec![id[1], id[3], id[0], id[2]]);
        let many = ids(RESULT_LIMIT + 5);
        let v = results(&many, |_| 0);
        assert_eq!(items(&v).len(), RESULT_LIMIT);
        assert_eq!(v.matches, RESULT_LIMIT + 5);
        assert_eq!(results(&[], |_| 0).kind, ViewKind::NoResults);
    }

    #[test]
    fn suggestion_keeps_the_first_two_characters() {
        assert_eq!(shorter("加班到天亮").as_deref(), Some("加班"));
        assert_eq!(shorter("加班"), None);
        assert_eq!(shorter("  下班了沒 ").as_deref(), Some("下班"));
    }
}
