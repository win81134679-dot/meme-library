//! 畫面在哪一頁、選了哪張、編輯器開著沒。換頁的規則都在這裡，畫面程式只讀結果。

use meme_core::model::MemeId;

/// 上方三段導覽。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    Wall,
    Recent,
    Settings,
}

impl Section {
    pub const ALL: [Section; 3] = [Section::Wall, Section::Recent, Section::Settings];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RecentTab {
    #[default]
    Used,
    Added,
    Trash,
}

/// 一個時間點只會有一種畫面：編輯器蓋住全部；不然就是某一頁，圖牆與「最近」可以帶一張打開詳細面板的圖。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Nav {
    section: Section,
    recent_tab: RecentTab,
    selected: Option<MemeId>,
    editor: Option<MemeId>,
}

impl Nav {
    pub fn section(&self) -> Section {
        self.section
    }

    pub fn recent_tab(&self) -> RecentTab {
        self.recent_tab
    }

    /// 詳細面板開著的那張。回收區與設定頁沒有詳細面板。
    pub fn selected(&self) -> Option<MemeId> {
        self.selected
    }

    pub fn editor(&self) -> Option<MemeId> {
        self.editor
    }

    fn has_detail(&self) -> bool {
        match self.section {
            Section::Wall => true,
            Section::Recent => self.recent_tab != RecentTab::Trash,
            Section::Settings => false,
        }
    }

    /// 點上方導覽：關掉編輯器與詳細面板，換頁。
    pub fn go(&mut self, section: Section) {
        self.editor = None;
        if section != self.section {
            self.selected = None;
        }
        self.section = section;
    }

    pub fn set_recent_tab(&mut self, tab: RecentTab) {
        self.go(Section::Recent);
        if tab != self.recent_tab {
            self.selected = None;
        }
        self.recent_tab = tab;
    }

    /// 點一張圖。在沒有詳細面板的頁面不做事，回 `false`。
    pub fn select(&mut self, id: MemeId) -> bool {
        if self.editor.is_some() || !self.has_detail() {
            return false;
        }
        self.selected = Some(id);
        true
    }

    /// Esc：先關編輯器，再關詳細面板。回傳有沒有關掉東西。
    pub fn back(&mut self) -> bool {
        if self.editor.take().is_some() {
            return true;
        }
        self.selected.take().is_some()
    }

    /// 詳細面板的「編輯」。關掉編輯器後回到原本那頁、原本選的那張。
    pub fn open_editor(&mut self, id: MemeId) {
        self.editor = Some(id);
    }

    /// 這張圖不在目前的清單了（刪掉、被篩掉）：換成 `next`，沒有就關面板。
    pub fn replace_selection(&mut self, gone: MemeId, next: Option<MemeId>) {
        if self.selected == Some(gone) {
            self.selected = next.filter(|_| self.has_detail());
        }
        if self.editor == Some(gone) {
            self.editor = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u64) -> MemeId {
        MemeId::from_parts(1_765_000_000_000 + n, u128::from(n))
    }

    #[test]
    fn starts_on_the_wall_with_nothing_selected() {
        let nav = Nav::default();
        assert_eq!(nav.section(), Section::Wall);
        assert_eq!((nav.selected(), nav.editor()), (None, None));
    }

    #[test]
    fn selecting_opens_the_detail_and_escape_closes_it() {
        let mut nav = Nav::default();
        assert!(nav.select(id(1)));
        assert_eq!(nav.selected(), Some(id(1)));
        assert!(nav.select(id(2)), "點別張就換成那張");
        assert_eq!(nav.selected(), Some(id(2)));
        assert!(nav.back());
        assert_eq!(nav.selected(), None);
        assert!(!nav.back(), "沒有東西可關");
    }

    #[test]
    fn switching_pages_drops_the_selection_but_reclicking_the_same_page_keeps_it() {
        let mut nav = Nav::default();
        nav.select(id(1));
        nav.go(Section::Wall);
        assert_eq!(nav.selected(), Some(id(1)));
        nav.go(Section::Settings);
        assert_eq!(nav.selected(), None);
        assert!(!nav.select(id(1)), "設定頁沒有詳細面板");
        assert_eq!(nav.selected(), None);
    }

    #[test]
    fn the_trash_tab_has_no_detail_panel() {
        let mut nav = Nav::default();
        nav.set_recent_tab(RecentTab::Added);
        assert_eq!(nav.section(), Section::Recent);
        assert!(nav.select(id(3)));
        nav.set_recent_tab(RecentTab::Trash);
        assert_eq!(nav.selected(), None);
        assert!(!nav.select(id(3)));
    }

    #[test]
    fn the_editor_covers_the_page_and_returns_to_it() {
        let mut nav = Nav::default();
        nav.select(id(5));
        nav.open_editor(id(5));
        assert_eq!(nav.editor(), Some(id(5)));
        assert!(!nav.select(id(6)), "編輯器開著時點不到圖牆");
        assert!(nav.back(), "Esc 先關編輯器");
        assert_eq!((nav.editor(), nav.selected()), (None, Some(id(5))));
        nav.open_editor(id(5));
        nav.go(Section::Recent);
        assert_eq!(nav.editor(), None, "點導覽也會關編輯器");
    }

    #[test]
    fn a_deleted_selection_moves_to_the_next_picture() {
        let mut nav = Nav::default();
        nav.select(id(1));
        nav.replace_selection(id(9), Some(id(2)));
        assert_eq!(nav.selected(), Some(id(1)), "別張不見了不影響");
        nav.replace_selection(id(1), Some(id(2)));
        assert_eq!(nav.selected(), Some(id(2)));
        nav.replace_selection(id(2), None);
        assert_eq!(nav.selected(), None);
    }
}
