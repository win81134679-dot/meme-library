//! 圖牆的多選（桌面-03）：Ctrl＋點加減一張、Shift＋點選一段、全選、取消；批次標籤的勾選框三種狀態與要寫哪幾筆。
//! 畫面只把點擊與按鈕接過來，規則都在這裡。

use meme_core::model::MemeId;
use meme_core::tags::fold;

/// 選了哪些圖。空的就是不在多選模式。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    /// 照點選的先後；拼成一張時照這個順序放。
    ids: Vec<MemeId>,
    /// Shift＋點從這張拉到點的那張。
    anchor: Option<MemeId>,
}

impl Selection {
    pub fn is_active(&self) -> bool {
        !self.ids.is_empty()
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn ids(&self) -> &[MemeId] {
        &self.ids
    }

    pub fn contains(&self, id: MemeId) -> bool {
        self.ids.contains(&id)
    }

    /// Ctrl＋點（多選中直接點也是）：沒選的加進來、選了的拿掉。
    pub fn toggle(&mut self, id: MemeId) {
        match self.ids.iter().position(|x| *x == id) {
            Some(i) => {
                self.ids.remove(i);
            }
            None => self.ids.push(id),
        }
        self.anchor = Some(id);
    }

    /// Shift＋點：從上一次點的那張到這張（照畫面上的順序）整段加進來；之前選的留著。
    /// 上一次點的那張已經不在畫面上（被篩掉）就只選這一張。
    pub fn extend_to(&mut self, id: MemeId, order: &[MemeId]) {
        let from = self.anchor.and_then(|a| order.iter().position(|x| *x == a));
        let to = order.iter().position(|x| *x == id);
        match (from, to) {
            (Some(a), Some(b)) => {
                let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                for x in &order[lo..=hi] {
                    if !self.ids.contains(x) {
                        self.ids.push(*x);
                    }
                }
            }
            _ => {
                if !self.ids.contains(&id) {
                    self.ids.push(id);
                }
                self.anchor = Some(id);
            }
        }
    }

    pub fn select_all(&mut self, order: &[MemeId]) {
        for x in order {
            if !self.ids.contains(x) {
                self.ids.push(*x);
            }
        }
    }

    pub fn clear(&mut self) {
        self.ids.clear();
        self.anchor = None;
    }

    /// 刪掉、被別台刪掉的圖從選取裡拿掉。
    pub fn retain(&mut self, alive: impl Fn(MemeId) -> bool) {
        self.ids.retain(|x| alive(*x));
        if self.anchor.is_some_and(|a| !alive(a)) {
            self.anchor = None;
        }
    }
}

/// 一個標籤在選的圖裡有幾張有。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    All,
    /// 部分有（勾選框畫橫線）。
    Some,
    None,
}

/// 批次加標籤畫面的一列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagRow {
    pub name: String,
    /// 選的圖裡有幾張有這個標籤。
    pub have: usize,
    /// 使用者要它變成什麼；`Some` 表示不動（只有原本就部分有的能停在這裡）。
    pub want: Mark,
    /// 打字新增、庫裡還沒有的。
    pub new: bool,
}

impl TagRow {
    pub fn now(&self, total: usize) -> Mark {
        match self.have {
            0 => Mark::None,
            n if n >= total => Mark::All,
            _ => Mark::Some,
        }
    }
}

/// 一筆要寫的標籤異動（之後各自寫成一筆 `TagAdd`／`TagRemove`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagEdit {
    pub id: MemeId,
    pub name: String,
    pub add: bool,
}

/// 批次加標籤的浮動面板（桌面-03）：選的圖用到的標籤在上，常用的在下，勾選框三態。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchTags {
    pub total: usize,
    /// 選的圖上已經有的（照有幾張排）。
    pub present: Vec<TagRow>,
    /// 常用、選的圖都沒有的。
    pub common: Vec<TagRow>,
    pub input: String,
}

impl BatchTags {
    /// `memes`：選的每張圖現有的標籤；`common`：庫裡常用的標籤（多的在前）。
    pub fn new(memes: &[Vec<String>], common: &[String], show_common: usize) -> BatchTags {
        let total = memes.len();
        let mut present: Vec<TagRow> = Vec::new();
        for tags in memes {
            let mut seen: Vec<String> = Vec::new();
            for t in tags {
                let key = fold(t);
                if seen.contains(&key) {
                    continue;
                }
                seen.push(key.clone());
                match present.iter_mut().find(|r| fold(&r.name) == key) {
                    Some(r) => r.have += 1,
                    None => present.push(TagRow {
                        name: t.clone(),
                        have: 1,
                        want: Mark::None,
                        new: false,
                    }),
                }
            }
        }
        for r in &mut present {
            r.want = r.now(total);
        }
        present.sort_by_key(|r| std::cmp::Reverse(r.have));
        let common = common
            .iter()
            .filter(|c| !present.iter().any(|r| fold(&r.name) == fold(c)))
            .take(show_common)
            .map(|c| TagRow {
                name: c.clone(),
                have: 0,
                want: Mark::None,
                new: false,
            })
            .collect();
        BatchTags {
            total,
            present,
            common,
            input: String::new(),
        }
    }

    pub fn rows(&self) -> impl Iterator<Item = &TagRow> {
        self.present.iter().chain(&self.common)
    }

    fn row_mut(&mut self, name: &str) -> Option<&mut TagRow> {
        let key = fold(name);
        self.present
            .iter_mut()
            .chain(&mut self.common)
            .find(|r| fold(&r.name) == key)
    }

    /// 點勾選框：原本部分有的照「全部有 → 都沒有 → 不動」輪；其他的在有與沒有之間切。
    pub fn toggle(&mut self, name: &str) {
        let total = self.total;
        if let Some(r) = self.row_mut(name) {
            r.want = match (r.now(total), r.want) {
                (Mark::Some, Mark::Some) => Mark::All,
                (Mark::Some, Mark::All) => Mark::None,
                (Mark::Some, Mark::None) => Mark::Some,
                (_, Mark::All) => Mark::None,
                (_, _) => Mark::All,
            };
        }
    }

    /// 打的字：已經有這個標籤就勾成全部有，沒有就加一列新的。空字（或只有 #）不做事。
    pub fn add_typed(&mut self) -> bool {
        let name = self
            .input
            .trim()
            .trim_start_matches(['#', '＃'])
            .trim()
            .to_string();
        if name.is_empty() {
            return false;
        }
        match self.row_mut(&name) {
            Some(r) => r.want = Mark::All,
            None => self.present.insert(
                0,
                TagRow {
                    name,
                    have: 0,
                    want: Mark::All,
                    new: true,
                },
            ),
        }
        self.input.clear();
        true
    }

    /// 打的字是不是一個還沒有的標籤（顯示「加標籤「週五」 新的」那一列）。
    pub fn typed_is_new(&self) -> Option<String> {
        let name = self.input.trim().trim_start_matches(['#', '＃']).trim();
        if name.is_empty() {
            return None;
        }
        let key = fold(name);
        (!self.rows().any(|r| fold(&r.name) == key)).then(|| name.to_string())
    }

    /// 要寫哪幾筆：要「全部有」的補到還沒有的圖上，要「都沒有」的從有的圖上拿掉；沒變的不寫。
    pub fn plan(&self, memes: &[(MemeId, Vec<String>)]) -> Vec<TagEdit> {
        let mut out = Vec::new();
        for r in self.rows() {
            if r.want == r.now(self.total) || r.want == Mark::Some {
                continue;
            }
            let key = fold(&r.name);
            for (id, tags) in memes {
                let has = tags.iter().any(|t| fold(t) == key);
                match r.want {
                    Mark::All if !has => out.push(TagEdit {
                        id: *id,
                        name: r.name.clone(),
                        add: true,
                    }),
                    Mark::None if has => out.push(TagEdit {
                        id: *id,
                        name: r.name.clone(),
                        add: false,
                    }),
                    _ => {}
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u64) -> MemeId {
        MemeId::from_parts(1_765_000_000_000 + n, u128::from(n))
    }

    fn order() -> Vec<MemeId> {
        (1..=8).map(id).collect()
    }

    #[test]
    fn ctrl_click_adds_and_removes_one_picture() {
        let mut s = Selection::default();
        assert!(!s.is_active());
        s.toggle(id(3));
        s.toggle(id(5));
        assert_eq!(s.ids(), [id(3), id(5)]);
        s.toggle(id(3));
        assert_eq!(s.ids(), [id(5)], "再點一次拿掉");
        s.toggle(id(5));
        assert!(!s.is_active(), "全部拿掉就離開多選");
    }

    #[test]
    fn shift_click_selects_the_run_in_screen_order_both_ways() {
        let mut s = Selection::default();
        s.toggle(id(2));
        s.extend_to(id(5), &order());
        assert_eq!(s.ids(), [id(2), id(3), id(4), id(5)]);
        let mut back = Selection::default();
        back.toggle(id(6));
        back.extend_to(id(4), &order());
        assert_eq!(back.ids(), [id(6), id(4), id(5)], "往前拉也行，不重複");
        let mut nothing = Selection::default();
        nothing.extend_to(id(7), &order());
        assert_eq!(nothing.ids(), [id(7)], "還沒點過就只選這張");
        let mut gone = Selection::default();
        gone.toggle(id(99));
        gone.extend_to(id(2), &order());
        assert_eq!(gone.ids(), [id(99), id(2)], "起點不在畫面上：只加這張");
    }

    #[test]
    fn select_all_clear_and_dropping_deleted_pictures() {
        let mut s = Selection::default();
        s.toggle(id(8));
        s.select_all(&order());
        assert_eq!(s.len(), 8);
        assert_eq!(s.ids()[0], id(8), "先選的排前面");
        s.retain(|x| x != id(8) && x != id(1));
        assert_eq!(s.len(), 6);
        s.extend_to(id(3), &order());
        assert_eq!(s.len(), 6, "起點被刪了：只選點的那張（已經在）");
        s.clear();
        assert!(!s.is_active());
    }

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// 草圖桌面-03：5 張，上班 5／5、週末 2／5；常用的開會、心累。
    fn mockup() -> (Vec<(MemeId, Vec<String>)>, BatchTags) {
        let memes: Vec<(MemeId, Vec<String>)> = vec![
            (id(1), names(&["上班", "週末"])),
            (id(2), names(&["上班"])),
            (id(3), names(&["上班", "週末"])),
            (id(4), names(&["上班"])),
            (id(5), names(&["上班"])),
        ];
        let tags: Vec<Vec<String>> = memes.iter().map(|(_, t)| t.clone()).collect();
        let b = BatchTags::new(&tags, &names(&["上班", "開會", "心累", "加班"]), 2);
        (memes, b)
    }

    #[test]
    fn the_popover_shows_how_many_pictures_have_each_tag() {
        let (_, b) = mockup();
        let rows: Vec<(String, usize, Mark)> = b
            .rows()
            .map(|r| (r.name.clone(), r.have, r.now(b.total)))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("上班".into(), 5, Mark::All),
                ("週末".into(), 2, Mark::Some),
                ("開會".into(), 0, Mark::None),
                ("心累".into(), 0, Mark::None),
            ],
            "常用裡已經出現在上面的不重複，只取 2 個"
        );
    }

    #[test]
    fn nothing_changed_writes_nothing() {
        let (memes, b) = mockup();
        assert!(b.plan(&memes).is_empty());
    }

    #[test]
    fn a_typed_tag_is_added_to_every_picture_once() {
        let (memes, mut b) = mockup();
        b.input = "＃週五 ".into();
        assert_eq!(b.typed_is_new().as_deref(), Some("週五"));
        assert!(b.add_typed());
        assert!(b.input.is_empty());
        let plan = b.plan(&memes);
        assert_eq!(plan.len(), 5);
        assert!(plan.iter().all(|e| e.add && e.name == "週五"));
        b.input = "上班".into();
        assert_eq!(b.typed_is_new(), None, "已經有的不算新的");
        b.input = "  ".into();
        assert!(!b.add_typed());
    }

    #[test]
    fn partial_tags_cycle_all_none_unchanged_and_write_only_the_difference() {
        let (memes, mut b) = mockup();
        b.toggle("週末");
        let plan = b.plan(&memes);
        assert_eq!(
            plan.iter().map(|e| (e.id, e.add)).collect::<Vec<_>>(),
            vec![(id(2), true), (id(4), true), (id(5), true)],
            "全部有：只補給還沒有的 3 張"
        );
        b.toggle("週末");
        let plan = b.plan(&memes);
        assert_eq!(
            plan.iter().map(|e| (e.id, e.add)).collect::<Vec<_>>(),
            vec![(id(1), false), (id(3), false)],
            "都沒有：從有的 2 張拿掉"
        );
        b.toggle("週末");
        assert!(b.plan(&memes).is_empty(), "第三下回到不動");
    }

    #[test]
    fn unticking_a_full_tag_removes_it_and_ticking_a_common_one_adds_it() {
        let (memes, mut b) = mockup();
        b.toggle("上班");
        b.toggle("開會");
        let plan = b.plan(&memes);
        assert_eq!(plan.iter().filter(|e| !e.add).count(), 5);
        assert!(plan.iter().all(|e| e.add == (e.name == "開會")));
        assert_eq!(plan.iter().filter(|e| e.add).count(), 5);
        b.toggle("開會");
        assert_eq!(
            b.plan(&memes).len(),
            5,
            "開會再點一下回到沒有，只剩拿掉上班"
        );
    }

    #[test]
    fn tag_names_match_ignoring_width_and_case() {
        let memes = vec![(id(1), names(&["ＯＫ"])), (id(2), names(&["ok"]))];
        let tags: Vec<Vec<String>> = memes.iter().map(|(_, t)| t.clone()).collect();
        let mut b = BatchTags::new(&tags, &names(&["Ok"]), 5);
        assert_eq!(b.present.len(), 1, "全形、大小寫算同一個");
        assert_eq!(b.present[0].have, 2);
        assert!(b.common.is_empty());
        b.toggle("OK");
        assert_eq!(b.plan(&memes).len(), 2);
    }
}
