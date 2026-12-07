//! 命令列。一般用法不帶參數；其餘都是測試、截圖與量測用的。

use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForcedTheme {
    Light,
    Dark,
}

/// `--page`：截圖要停在哪個畫面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageArg {
    Wall,
    Detail,
    Recent,
    RecentAdded,
    Trash,
    Settings,
    FirstRun,
    States,
    Editor,
}

/// `--do`：截圖前照順序做的事，每一件都走畫面按鈕背後的同一個函式。
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// 選圖牆上第 n 張（從 0 算），打開詳細面板。
    Select(usize),
    Tag(String),
    Untag(String),
    Note(String),
    Favorite,
    Delete,
    /// 還原回收區最上面那張。
    Restore,
    RestoreAll,
    /// 把這個檔的位元組當成剪貼簿的圖收進來（不碰真的剪貼簿）。
    Paste(PathBuf),
    /// 對自己的視窗投遞 `WM_DROPFILES`，路徑用 `;` 分隔。
    Drop(Vec<PathBuf>),
    /// 打開「清空回收區」的確認對話框（不按下去）。
    AskEmptyTrash,
    /// 在快速面板的搜尋框打這些字。
    QuickType(String),
    /// 在快速面板按一個鍵（`enter`、`ctrl-enter`、`esc`、`up`、`down`、`left`、`right`、`ctrl-e`）。
    QuickKey(crate::quick::Input),
    /// 圖牆第 n 張 Ctrl＋點（加減多選）。
    Pick(usize),
    /// 圖牆第 n 張 Shift＋點（選到這張為止一段）。
    PickRange(usize),
    /// 打開多選列的「加標籤」。
    BatchTags,
    /// 在「加標籤」框打字（不按 Enter）。
    BatchType(String),
    /// 點「加標籤」面板裡這個標籤的勾選框。
    BatchToggle(String),
    /// 按「套用」。
    BatchApply,
    /// 多選列的「刪除」。
    BatchDelete,
    /// 假裝有 n 個檔案拖在視窗上（懸停提示的截圖；不動滑鼠）。
    Hover(usize),
    /// 設定頁已配對的第 n 台按「移除」（打開確認框）。
    Unpair(usize),
    /// 在開著的確認框按確定（移除配對、清空回收區）。
    Confirm,
    /// 設定頁把電腦名稱改成這個並儲存。
    PcName(String),
    /// 系統匣的「暫停同步」／「繼續同步」。
    TogglePause,
    /// 設定頁「檢查更新」（清單網址照 `MEME_UPDATE_URL`）。
    CheckUpdate,
    /// 設定頁「下載並安裝」（下載資料夾照 `MEME_UPDATE_DIR`）。
    UpdateDownload,
    /// 設定頁「安裝」：截圖時只印 `update_launch path=…`，不執行安裝檔。
    UpdateInstall,
    /// 詳細面板「圖裡的字」的筆鈕（打開修正框）。
    EditOcr,
    /// 圖牆第 n 張按「複製」（截圖與量測時不碰真的剪貼簿）。
    Copy(usize),
    /// 截圖時把離屏視窗自己的游標停在圖牆第 n 張上（不動真的滑鼠）。
    Point(usize),
    /// 等這麼多毫秒再做下一件。
    Wait(u64),
}

impl Action {
    /// 要等快速面板開過才做的動作。
    pub fn is_quick(&self) -> bool {
        matches!(self, Action::QuickType(_) | Action::QuickKey(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bench {
    Scroll,
    /// 快捷鍵到面板第一格、Enter 到複製完，各 20 次。
    Quick,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Args {
    /// 畫面穩定後存成這個 PNG 再結束；視窗開在螢幕外、不搶焦點。
    pub screenshot: Option<PathBuf>,
    /// 印 `first_frame_ms=<毫秒>` 後結束。
    pub timing: bool,
    pub theme: Option<ForcedTheme>,
    pub page: Option<PageArg>,
    /// 假的電腦名稱與位址：截圖不帶這台機器的真實資訊。
    pub demo: bool,
    pub library: Option<PathBuf>,
    /// `gui.json` 放哪個資料夾；截圖、量測沒給就只放記憶體。
    pub config: Option<PathBuf>,
    /// 印看得到的圖的 id（一行一個）後結束。
    pub dump_visible: bool,
    pub bench: Option<Bench>,
    /// 同步伺服器只綁 127.0.0.1。
    pub local_only: bool,
    /// 不開同步伺服器。
    pub no_server: bool,
    pub query: Option<String>,
    /// 視窗內部大小（`680x520`）。
    pub size: Option<[f32; 2]>,
    pub actions: Vec<Action>,
    /// 開機自動啟動用：只進系統匣，主視窗不出來。
    pub tray: bool,
    /// 直接叫出快速面板（右鍵選單、測試）。
    pub quick: bool,
    /// 截圖、量測時也註冊快捷鍵（測「被別的程式佔用」用；平常截圖不搶使用者的按鍵）。
    pub register_hotkey: bool,
    /// 螢幕外跑完 `--do` 就結束，不拍照（實機檢查用）。
    pub offscreen: bool,
    /// `--editor-state`：搭配 `--page editor`，把編輯器擺成某個草圖畫面。
    pub editor_state: Option<crate::editor::Shot>,
}

impl Args {
    /// 這次只拍、只量、只印，不是給人用的視窗。
    pub fn headless(&self) -> bool {
        self.screenshot.is_some()
            || self.timing
            || self.dump_visible
            || self.bench.is_some()
            || self.offscreen
    }
}

fn parse_action(s: &str) -> Result<Action, String> {
    let (name, value) = s.split_once('=').unwrap_or((s, ""));
    let need = || {
        if value.is_empty() {
            Err(format!("--do {name} 要寫成 {name}=<值>"))
        } else {
            Ok(value.to_string())
        }
    };
    Ok(match name {
        "select" => Action::Select(
            need()?
                .parse()
                .map_err(|_| format!("select 要接數字：{value}"))?,
        ),
        "tag" => Action::Tag(need()?),
        "untag" => Action::Untag(need()?),
        "note" => Action::Note(value.to_string()),
        "favorite" => Action::Favorite,
        "delete" => Action::Delete,
        "restore" => Action::Restore,
        "restore-all" => Action::RestoreAll,
        "paste" => Action::Paste(PathBuf::from(need()?)),
        "drop" => Action::Drop(
            need()?
                .split(';')
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .collect(),
        ),
        "ask-empty-trash" => Action::AskEmptyTrash,
        "pick" | "pick-range" | "hover" | "unpair" | "copy" | "point" | "wait" => {
            let n: usize = need()?
                .parse()
                .map_err(|_| format!("{name} 要接數字：{value}"))?;
            match name {
                "pick" => Action::Pick(n),
                "pick-range" => Action::PickRange(n),
                "hover" => Action::Hover(n),
                "copy" => Action::Copy(n),
                "point" => Action::Point(n),
                "wait" => Action::Wait(n as u64),
                _ => Action::Unpair(n),
            }
        }
        "batch-tags" => Action::BatchTags,
        "batch-type" => Action::BatchType(need()?),
        "batch-toggle" => Action::BatchToggle(need()?),
        "batch-apply" => Action::BatchApply,
        "batch-delete" => Action::BatchDelete,
        "confirm" => Action::Confirm,
        "pc-name" => Action::PcName(value.to_string()),
        "toggle-pause" => Action::TogglePause,
        "check-update" => Action::CheckUpdate,
        "update-download" => Action::UpdateDownload,
        "update-install" => Action::UpdateInstall,
        "edit-ocr" => Action::EditOcr,
        "quick-type" => Action::QuickType(need()?),
        "quick-key" => {
            use crate::quick::Input;
            Action::QuickKey(match need()?.as_str() {
                "enter" => Input::Enter,
                "ctrl-enter" => Input::CtrlEnter,
                "esc" => Input::Esc,
                "up" => Input::Up,
                "down" => Input::Down,
                "left" => Input::Left,
                "right" => Input::Right,
                "ctrl-e" => Input::CtrlE,
                k => return Err(format!("quick-key 不認得 {k}")),
            })
        }
        other => return Err(format!("--do 不認得 {other}")),
    })
}

/// `argv` 不含程式名。
pub fn parse(argv: impl IntoIterator<Item = OsString>) -> Result<Args, String> {
    let mut args = Args::default();
    let mut it = argv.into_iter();
    while let Some(raw) = it.next() {
        let flag = raw.to_string_lossy().into_owned();
        let mut value = || {
            it.next()
                .map(|v| v.to_string_lossy().into_owned())
                .ok_or_else(|| format!("{flag} 後面要接一個值"))
        };
        match flag.as_str() {
            "--screenshot" => args.screenshot = Some(PathBuf::from(value()?)),
            "--timing" => args.timing = true,
            "--theme" => {
                args.theme = Some(match value()?.as_str() {
                    "light" => ForcedTheme::Light,
                    "dark" => ForcedTheme::Dark,
                    other => return Err(format!("--theme 不認得 {other}，只有 light / dark")),
                })
            }
            "--page" => {
                args.page = Some(match value()?.as_str() {
                    "wall" => PageArg::Wall,
                    "detail" => PageArg::Detail,
                    "recent" => PageArg::Recent,
                    "recent-added" => PageArg::RecentAdded,
                    "trash" => PageArg::Trash,
                    "settings" => PageArg::Settings,
                    "first-run" => PageArg::FirstRun,
                    "states" => PageArg::States,
                    "editor" => PageArg::Editor,
                    other => {
                        return Err(format!(
                            "--page 不認得 {other}（wall|detail|recent|recent-added|trash|settings|first-run|states|editor）"
                        ));
                    }
                })
            }
            "--demo" => args.demo = true,
            "--library" => args.library = Some(PathBuf::from(value()?)),
            "--config" => args.config = Some(PathBuf::from(value()?)),
            "--dump-visible" => args.dump_visible = true,
            "--bench" => {
                args.bench = Some(match value()?.as_str() {
                    "scroll" => Bench::Scroll,
                    "quick" => {
                        args.quick = true;
                        Bench::Quick
                    }
                    other => return Err(format!("--bench 不認得 {other}（scroll|quick）")),
                })
            }
            "--local-only" => args.local_only = true,
            "--no-server" => args.no_server = true,
            "--query" => args.query = Some(value()?),
            "--size" => {
                let v = value()?;
                let parsed = v
                    .split_once('x')
                    .and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]));
                args.size = Some(parsed.ok_or_else(|| format!("--size 要寫成 680x520：{v}"))?);
            }
            "--do" => args.actions.push(parse_action(&value()?)?),
            "--tray" => args.tray = true,
            "--quick" => args.quick = true,
            "--register-hotkey" => args.register_hotkey = true,
            "--offscreen" => args.offscreen = true,
            "--editor-state" => {
                let v = value()?;
                args.editor_state = Some(crate::editor::Shot::parse(&v).ok_or_else(|| {
                    format!(
                        "--editor-state 不認得 {v}（{}）",
                        crate::editor::Shot::names()
                    )
                })?);
            }
            other => return Err(format!("不認得的參數：{other}")),
        }
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Args, String> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn no_args_is_a_normal_window() {
        let a = p(&[]).unwrap();
        assert_eq!(a, Args::default());
        assert!(!a.headless());
    }

    #[test]
    fn screenshot_flags_parse() {
        let a = p(&[
            "--screenshot",
            r"out\m3\m3 牆.png",
            "--page",
            "detail",
            "--theme",
            "dark",
            "--demo",
            "--library",
            r"out\demo lib",
            "--query",
            "下班",
            "--size",
            "680x520",
            "--do",
            "select=2",
            "--do",
            "tag=加班",
            "--do",
            "drop=a.png;b.png",
        ])
        .unwrap();
        assert_eq!(a.screenshot, Some(PathBuf::from(r"out\m3\m3 牆.png")));
        assert_eq!(a.page, Some(PageArg::Detail));
        assert_eq!(a.theme, Some(ForcedTheme::Dark));
        assert!(a.demo && a.headless());
        assert_eq!(a.query.as_deref(), Some("下班"));
        assert_eq!(a.size, Some([680.0, 520.0]));
        assert_eq!(
            a.actions,
            vec![
                Action::Select(2),
                Action::Tag("加班".into()),
                Action::Drop(vec![PathBuf::from("a.png"), PathBuf::from("b.png")]),
            ]
        );
    }

    #[test]
    fn editor_states_parse() {
        let a = p(&["--page", "editor", "--editor-state", "crop"]).unwrap();
        assert_eq!(a.page, Some(PageArg::Editor));
        assert_eq!(a.editor_state, Some(crate::editor::Shot::Crop));
        for (shot, name) in crate::editor::Shot::ALL {
            assert_eq!(
                p(&["--editor-state", name]).unwrap().editor_state,
                Some(shot)
            );
        }
    }

    #[test]
    fn measuring_and_dumping_are_headless_too() {
        assert!(p(&["--timing"]).unwrap().headless());
        assert!(p(&["--dump-visible"]).unwrap().headless());
        let b = p(&["--bench", "scroll", "--library", "x"]).unwrap();
        assert_eq!(b.bench, Some(Bench::Scroll));
        assert!(b.headless());
        assert!(
            !p(&["--local-only"]).unwrap().headless(),
            "只綁本機的視窗仍是給人用的"
        );
    }

    #[test]
    fn tray_quick_and_their_test_actions_parse() {
        use crate::quick::Input;
        let a = p(&[
            "--quick",
            "--screenshot",
            "q.png",
            "--do",
            "quick-type=下班",
            "--do",
            "quick-key=down",
            "--do",
            "quick-key=enter",
            "--register-hotkey",
        ])
        .unwrap();
        assert!(a.quick && a.register_hotkey && a.headless());
        assert_eq!(
            a.actions,
            vec![
                Action::QuickType("下班".into()),
                Action::QuickKey(Input::Down),
                Action::QuickKey(Input::Enter),
            ]
        );
        assert!(a.actions.iter().all(Action::is_quick));
        let t = p(&["--tray"]).unwrap();
        assert!(t.tray && !t.headless(), "開機進系統匣是給人用的");
        let b = p(&["--bench", "quick", "--library", "x"]).unwrap();
        assert_eq!(b.bench, Some(Bench::Quick));
        assert!(b.quick, "量面板就要開面板");
        assert!(p(&["--do", "quick-key=space"]).is_err());
        assert!(p(&["--quick", "--offscreen"]).unwrap().headless());
    }

    #[test]
    fn multi_select_pairing_and_hover_actions_parse() {
        let a = p(&[
            "--do",
            "pick=1",
            "--do",
            "pick-range=4",
            "--do",
            "batch-tags",
            "--do",
            "batch-type=週五",
            "--do",
            "batch-toggle=上班",
            "--do",
            "batch-apply",
            "--do",
            "hover=5",
            "--do",
            "unpair=0",
            "--do",
            "confirm",
            "--do",
            "pc-name=辦公室電腦",
            "--do",
            "toggle-pause",
            "--do",
            "check-update",
            "--do",
            "update-download",
            "--do",
            "update-install",
            "--do",
            "batch-delete",
            "--do",
            "copy=2",
            "--do",
            "point=3",
            "--do",
            "wait=400",
        ])
        .unwrap();
        assert_eq!(
            a.actions,
            vec![
                Action::Pick(1),
                Action::PickRange(4),
                Action::BatchTags,
                Action::BatchType("週五".into()),
                Action::BatchToggle("上班".into()),
                Action::BatchApply,
                Action::Hover(5),
                Action::Unpair(0),
                Action::Confirm,
                Action::PcName("辦公室電腦".into()),
                Action::TogglePause,
                Action::CheckUpdate,
                Action::UpdateDownload,
                Action::UpdateInstall,
                Action::BatchDelete,
                Action::Copy(2),
                Action::Point(3),
                Action::Wait(400),
            ]
        );
        assert!(p(&["--do", "pick=x"]).is_err());
        assert!(p(&["--do", "hover"]).is_err());
    }

    #[test]
    fn bad_input_is_an_error() {
        assert!(p(&["--screenshot"]).is_err());
        assert!(p(&["--theme", "blue"]).is_err());
        assert!(p(&["--page", "home"]).is_err());
        assert!(p(&["--size", "big"]).is_err());
        assert!(p(&["--do", "explode"]).is_err());
        assert!(p(&["--editor-state", "dance"]).is_err());
        assert!(p(&["--do", "tag"]).is_err(), "tag 要有值");
        assert!(p(&["圖.png"]).is_err());
    }
}
