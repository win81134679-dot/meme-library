//! 常駐：系統匣、全域快捷鍵、快速面板的開關、第二個行程轉過來的要求、關視窗縮到系統匣、結束時收乾淨。
//! Win32 那一半在 `tray.rs`（自己的執行緒），這裡是畫面執行緒這一半，掛在 `App` 上。

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, ViewportCommand, ViewportId};
use meme_core::model::MemeId;

use crate::app::App;
use crate::clipboard_out::Sink;
use crate::hotkey::{Hotkey, Status};
use crate::quick::Effect;
use crate::services::{Binding, Server};
use crate::thumbs::Request;
use crate::tray::{self, Event, HotkeyError, Shell};

/// 快速面板的視窗標題：`tray` 用它找到面板的視窗。
pub const PANEL_TITLE: &str = "梗圖庫 快速面板";
pub const PANEL_ID: &str = "meme-quick-panel";
/// 面板 580×470（`DESIGN.md` 的 `quick-panel`），視窗就是這麼大：圓角與陰影由系統畫（`panel_frame`）。
pub const PANEL_SIZE: egui::Vec2 = egui::vec2(580.0, 470.0);
const BENCH_ROUNDS: usize = 20;
/// 上一輪複製完，隔這麼久再按下一次快捷鍵。
const BENCH_EVERY: Duration = Duration::from_millis(400);
/// 一輪最多等多久；等不到（複製失敗、面板沒畫）就照樣按下一次。
const BENCH_ROUND_WAIT: Duration = Duration::from_secs(10);
/// 整個量測的時限：到了就印出記到幾輪、結束碼 1，不要無聲卡住。
const BENCH_LIMIT: Duration = Duration::from_secs(60);

pub fn panel_id() -> ViewportId {
    ViewportId::from_hash_of(PANEL_ID)
}

/// `--bench quick` 的兩個量測。
pub struct QuickBench {
    pub hotkey_to_frame_ms: Vec<f64>,
    pub copy_ms: Vec<f64>,
    started: Instant,
    /// 每複製完一輪通知 `bench_driver` 按下一次。
    round_done: Option<Sender<()>>,
}

impl QuickBench {
    pub fn new() -> QuickBench {
        QuickBench {
            hotkey_to_frame_ms: Vec::new(),
            copy_ms: Vec::new(),
            started: Instant::now(),
            round_done: None,
        }
    }

    fn timed_out(&self) -> bool {
        self.started.elapsed() > BENCH_LIMIT
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// 一般：主視窗開著。
    Window,
    /// `--tray`：只進系統匣。
    Tray,
    /// `--quick`：直接開快速面板，主視窗不出來。
    Quick,
}

pub struct Resident {
    pub shell: Option<Shell>,
    /// 最近一次註冊的結果（設定頁的錯誤列照它說）。
    pub hotkey: Status,
    /// 現在真的註冊著、按了會叫出面板的那組；換失敗時還是原本那組。
    pub active: Option<Hotkey>,
    pub main_visible: bool,
    pub quitting: bool,
    told_tray: bool,
    pub sync_paused: bool,
    pub binding: Binding,
    /// 面板的視窗開好後要叫它出來一次（`--quick`、`--bench quick`）。
    pending_quick: bool,
    /// 第一格畫完後把主視窗藏起來（`--tray`、`--quick`）。
    hide_main: bool,
    /// 主視窗是在螢幕外開的，第一次叫出來時移回螢幕中央。
    recenter: bool,
    /// 設定頁正在等使用者按新的組合。
    pub recording: bool,
    pub record_error: Option<String>,
    /// 面板這一格想要的縮圖；主視窗那一格排隊時一起帶上，兩邊才不會互相把對方的佇列清掉。
    pub panel_wants: Vec<Request>,
    /// 面板視窗上次套的外框（底色、大小變了才重套）。
    pub panel_frame: Option<crate::panel_frame::Applied>,
    pub bench: Option<QuickBench>,
    pub sink: Sink,
}

impl Resident {
    pub fn new(start: Start, binding: Binding, headless: bool) -> Resident {
        Resident {
            shell: None,
            hotkey: Status::Off,
            active: None,
            main_visible: start == Start::Window,
            quitting: false,
            told_tray: false,
            sync_paused: false,
            binding,
            pending_quick: start == Start::Quick,
            hide_main: start != Start::Window,
            recenter: start != Start::Window && !headless,
            recording: false,
            record_error: None,
            panel_wants: Vec::new(),
            panel_frame: None,
            bench: None,
            sink: if headless {
                Sink::Discard
            } else {
                Sink::System
            },
        }
    }
}

impl App {
    /// 開系統匣執行緒、註冊快捷鍵。截圖與量測只在用得到面板時開（不放圖示、面板擺螢幕外），
    /// 也只有明講 `--register-hotkey` 才註冊，不搶使用者的按鍵。
    pub fn start_resident(&mut self, quick: bool, register_hotkey: bool) {
        let headless = self.headless;
        if headless && !quick && !register_hotkey {
            return;
        }
        let class = if headless {
            format!("{}-headless-{}", tray::CLASS, std::process::id())
        } else {
            tray::CLASS.to_string()
        };
        #[cfg(windows)]
        match tray::start(tray::Options {
            class,
            icon: !headless,
            panel_title: PANEL_TITLE.into(),
            offscreen: headless,
            ctx: Some(self.ctx.clone()),
            panel_viewport: Some(panel_id()),
        }) {
            Ok(shell) => self.resident.shell = Some(shell),
            Err(e) => self.notify(format!("系統匣與快捷鍵開不起來：{e}")),
        }
        #[cfg(not(windows))]
        let _ = class;
        if !headless || register_hotkey {
            let key = self.config.hotkey;
            self.register_hotkey(key);
        }
        if self.debug.bench == Some(crate::args::Bench::Quick) {
            self.resident.bench = Some(QuickBench::new());
        }
        self.update_menu();
    }

    /// 換快捷鍵：先試著註冊，成功才存進設定；失敗時設定頁與通知都說清楚，原本那組（如果有）保持不動。
    pub fn register_hotkey(&mut self, key: Hotkey) {
        let Some(shell) = &self.resident.shell else {
            return;
        };
        let status = match shell.set_hotkey(Some(key)) {
            Ok(()) => Status::Registered(key),
            Err(HotkeyError::Taken) => Status::Taken(key),
            Err(HotkeyError::Other(e)) => Status::Failed(key, e),
        };
        match &status {
            Status::Registered(k) => {
                self.resident.active = Some(*k);
                if self.config.hotkey != *k {
                    self.config.hotkey = *k;
                    self.save_config();
                }
            }
            Status::Taken(k) => self.system_notify(
                "快速面板的快捷鍵沒註冊成功",
                &format!(
                    "{} 已經被別的常駐程式用掉了，到梗圖庫的設定換一組。",
                    k.spaced()
                ),
            ),
            Status::Failed(k, e) => self.system_notify(
                "快速面板的快捷鍵沒註冊成功",
                &format!("{} 註冊失敗（{e}），到梗圖庫的設定換一組。", k.spaced()),
            ),
            Status::Off => {}
        }
        self.resident.hotkey = status;
        self.update_menu();
    }

    /// 系統通知：有登記通知來源（安裝版）就發 toast，沒有就用系統匣氣球；截圖與量測不發。
    pub fn system_notify(&mut self, title: &str, body: &str) {
        if self.headless {
            println!("system_notify title={title} body={body}");
            self.debug.notices.push((title.into(), body.into()));
            return;
        }
        #[cfg(windows)]
        if crate::toast::registered() {
            let (t, b) = (title.to_string(), body.to_string());
            std::thread::spawn(move || crate::toast::show(&t, &b));
            return;
        }
        if let Some(shell) = &self.resident.shell {
            shell.balloon(title, body);
        }
    }

    pub fn update_menu(&self) {
        let Some(shell) = &self.resident.shell else {
            return;
        };
        let mut m = shell.menu.lock().unwrap_or_else(|e| e.into_inner());
        m.hotkey = self.resident.active;
        m.cloud = self.config.cloud.is_some();
        m.paused = self.resident.sync_paused;
        m.last_sync = self
            .cloud
            .last_sync
            .map(|t| ago(t.elapsed()))
            .filter(|_| self.config.cloud.is_some());
        m.update = self.update_menu_label();
    }

    /// 收系統匣執行緒送來的事。畫面執行緒的每一格（主視窗或面板）都會叫。
    pub fn drain_shell(&mut self) {
        let events: Vec<Event> = match &self.resident.shell {
            Some(s) => std::iter::from_fn(|| s.try_event()).collect(),
            None => return,
        };
        for e in events {
            match e {
                Event::Quick { at } => {
                    self.quick.open(at);
                    crate::panel_frame::invalidate(PANEL_TITLE);
                }
                Event::ShowMain => self.show_main(),
                Event::PasteClipboard => {
                    self.show_main();
                    self.paste_from_clipboard();
                }
                Event::SyncNow => {
                    self.show_main();
                    self.sync_cloud_now();
                }
                Event::TogglePause => self.toggle_pause(),
                Event::CheckUpdate => {
                    self.show_main();
                    self.nav.go(crate::nav::Section::Settings);
                    self.check_update_now();
                }
                Event::Quit => self.quit(),
            }
        }
    }

    /// 根視窗每一格之前：面板的視窗開好了就叫出來、該藏的主視窗藏起來。
    pub fn resident_tick(&mut self, panel_exists: bool) {
        self.drain_shell();
        if panel_exists && std::mem::take(&mut self.resident.pending_quick) {
            if let Some(shell) = &self.resident.shell {
                shell.show_quick();
            }
            if let Some(b) = &mut self.resident.bench
                && let Some(shell) = &self.resident.shell
            {
                let (tx, rx) = mpsc::channel();
                b.round_done = Some(tx);
                bench_driver(shell.hwnd(), rx);
            }
        }
        if self
            .resident
            .bench
            .as_ref()
            .is_some_and(QuickBench::timed_out)
        {
            let b = self.resident.bench.take().expect("剛檢查過");
            println!(
                "bench=quick timeout after {} s rounds={}/{BENCH_ROUNDS} hotkey_to_frame_ms_median={:.1} copy_ms_median={:.1}",
                BENCH_LIMIT.as_secs(),
                b.hotkey_to_frame_ms.len().min(b.copy_ms.len()),
                median(&b.hotkey_to_frame_ms),
                median(&b.copy_ms),
            );
            crate::app::EXIT_CODE.store(1, std::sync::atomic::Ordering::Relaxed);
            self.finish_headless();
        }
        if panel_exists && std::mem::take(&mut self.resident.hide_main) {
            self.ctx
                .send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(false));
            self.resident.main_visible = false;
        }
    }

    pub fn show_main(&mut self) {
        let root = ViewportId::ROOT;
        if std::mem::take(&mut self.resident.recenter) {
            let center = self.ctx.input(|i| {
                let v = i.raw.viewports.get(&root)?;
                let size = v.outer_rect?.size();
                Some(
                    ((v.monitor_size? - size) / 2.0)
                        .max(egui::Vec2::ZERO)
                        .to_pos2(),
                )
            });
            if let Some(pos) = center {
                self.ctx
                    .send_viewport_cmd_to(root, ViewportCommand::OuterPosition(pos));
            }
        }
        self.ctx
            .send_viewport_cmd_to(root, ViewportCommand::Minimized(false));
        self.ctx
            .send_viewport_cmd_to(root, ViewportCommand::Visible(true));
        self.ctx.send_viewport_cmd_to(root, ViewportCommand::Focus);
        self.ctx.request_repaint_of(root);
        self.resident.main_visible = true;
    }

    /// 按 X：有系統匣就藏起來（第一次跳一則通知說還在），沒有系統匣（截圖、另一個在跑）就照常關。回傳要不要取消關閉。
    pub fn close_to_tray(&mut self) -> bool {
        let has_tray = self.resident.shell.is_some() && !self.headless;
        if !has_tray || self.resident.quitting || !self.config.close_to_tray {
            return false;
        }
        self.ctx
            .send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(false));
        self.resident.main_visible = false;
        if !std::mem::replace(&mut self.resident.told_tray, true) {
            let how = match self.resident.active {
                Some(k) => format!("按 {} 叫出快速面板，", k.spaced()),
                None => String::new(),
            };
            self.system_notify(
                "梗圖庫還在系統匣",
                &format!("{how}點右下角的圖示打開主視窗；要真的關掉，在圖示上按右鍵選「結束」。"),
            );
        }
        true
    }

    pub fn quit(&mut self) {
        self.resident.quitting = true;
        self.ctx
            .send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        self.ctx.request_repaint_of(ViewportId::ROOT);
    }

    /// 暫停同步：關掉內嵌伺服器（手機連不進來）、停掉雲端的定時推送；繼續時照原本的綁法重開。
    pub fn toggle_pause(&mut self) {
        let paused = !self.resident.sync_paused;
        self.resident.sync_paused = paused;
        if paused {
            self.server.stop();
            self.notify("已暫停同步；手機與雲端都不會收送，按「繼續同步」恢復");
        } else if !self.headless && !self.other_instance {
            self.server = Server::start(
                &self.dir,
                self.resident.binding,
                meme_server::PORT,
                crate::app::sync_wake(&self.ctx, &self.sync_arrived),
            );
            self.notify("同步恢復了");
        }
        self.update_menu();
    }

    /// 收起面板並把前景還給原本的視窗（Ctrl+V 才貼得到那裡）。
    pub fn hide_panel_window(&self) {
        if let Some(shell) = &self.resident.shell {
            shell.hide_panel(true);
        }
    }

    /// 收起面板、改開主視窗：前景留給主視窗。
    pub fn hide_panel_for_main(&mut self) {
        self.quick.close();
        if let Some(shell) = &self.resident.shell {
            shell.hide_panel(false);
        }
        self.show_main();
    }

    /// 面板的一個 `Effect`：複製成功才收起來，失敗就開著把原因寫在面板上。
    pub fn apply_quick(&mut self, effect: Effect) {
        match effect {
            Effect::None => {}
            Effect::Close { restore_focus } => {
                if let Some(shell) = &self.resident.shell {
                    shell.hide_panel(restore_focus);
                }
            }
            Effect::Copy { id, close } => self.quick_copy(id, close),
            Effect::Edit(id) => {
                self.hide_panel_for_main();
                self.open_editor(id);
            }
        }
    }

    fn quick_copy(&mut self, id: MemeId, close: bool) {
        let started = Instant::now();
        match crate::clip::copy_meme(
            &mut self.store,
            id,
            self.resident.sink,
            self.config.attach_file,
        ) {
            Ok(crate::clip::Copied {
                title,
                formats,
                file,
            }) => {
                if self.headless {
                    let file = file.map(|p| p.display().to_string()).unwrap_or_default();
                    println!("copied id={id} formats={} file={file}", formats.join(","));
                }
                if let Some(b) = &mut self.resident.bench {
                    b.copy_ms.push(started.elapsed().as_secs_f64() * 1000.0);
                    if let Some(tx) = &b.round_done {
                        let _ = tx.send(());
                    }
                }
                self.copied = Some((id, Instant::now()));
                self.mark_dirty();
                if self.resident.main_visible {
                    self.notify(format!("已複製「{title}」，到聊天視窗按 Ctrl+V 貼上"));
                }
                if close {
                    self.hide_panel_window();
                }
            }
            Err(e) => self.quick.fail(e),
        }
    }

    /// 面板的「開梗圖庫找」：把打的字帶到主視窗的搜尋框。
    pub fn search_in_main(&mut self, query: String) {
        self.hide_panel_for_main();
        self.nav.go(crate::nav::Section::Wall);
        self.query = query;
        self.refilter();
    }

    /// 結束前：收掉系統匣執行緒（拿掉圖示、取消快捷鍵）。
    pub fn stop_resident(&mut self) {
        if let Some(mut shell) = self.resident.shell.take() {
            shell.stop();
        }
    }
}

/// 「立即同步」右邊的「2 分鐘前」。
pub fn ago(d: Duration) -> String {
    match d.as_secs() {
        0..60 => "剛剛".into(),
        s @ 60..3600 => format!("{} 分鐘前", s / 60),
        s @ 3600..86400 => format!("{} 小時前", s / 3600),
        s => format!("{} 天前", s / 86400),
    }
}

/// `--bench quick`：上一輪複製完（第一輪是 `--quick` 自己叫出來的那次）再隔 400 ms，對隱藏視窗投一次 `WM_HOTKEY`，
/// 跟真的按快捷鍵走同一條路。一輪沒做完就不投下一次，量到的才是一次一次分開的叫出與複製。
fn bench_driver(hwnd: isize, round_done: Receiver<()>) {
    #[cfg(windows)]
    std::thread::spawn(move || {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_HOTKEY};
        for _ in 1..BENCH_ROUNDS {
            if round_done.recv_timeout(BENCH_ROUND_WAIT) == Err(RecvTimeoutError::Disconnected) {
                return;
            }
            std::thread::sleep(BENCH_EVERY);
            unsafe { PostMessageW(hwnd as _, WM_HOTKEY, tray::HOTKEY_ID as usize, 0) };
        }
    });
    #[cfg(not(windows))]
    let _ = (
        hwnd,
        round_done,
        BENCH_ROUNDS,
        BENCH_EVERY,
        BENCH_ROUND_WAIT,
    );
}

pub fn bench_done(b: &QuickBench) -> bool {
    b.hotkey_to_frame_ms.len() >= BENCH_ROUNDS && b.copy_ms.len() >= BENCH_ROUNDS
}

pub fn median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    match s.len() {
        0 => 0.0,
        n if n % 2 == 1 => s[n / 2],
        n => (s[n / 2 - 1] + s[n / 2]) / 2.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ago_reads_like_the_mockup() {
        assert_eq!(ago(Duration::from_secs(5)), "剛剛");
        assert_eq!(ago(Duration::from_secs(125)), "2 分鐘前");
        assert_eq!(ago(Duration::from_secs(7200)), "2 小時前");
        assert_eq!(ago(Duration::from_secs(3 * 86400)), "3 天前");
    }

    #[test]
    fn median_of_odd_and_even_lists() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), 2.5);
        assert_eq!(median(&[]), 0.0);
    }

    #[test]
    fn starting_in_the_tray_or_the_panel_hides_the_main_window() {
        let r = Resident::new(Start::Tray, Binding::Off, false);
        assert!(!r.main_visible && r.hide_main && !r.pending_quick);
        let r = Resident::new(Start::Quick, Binding::Off, false);
        assert!(!r.main_visible && r.hide_main && r.pending_quick);
        let r = Resident::new(Start::Window, Binding::Off, true);
        assert!(r.main_visible && !r.hide_main);
        assert_eq!(r.sink, Sink::Discard, "截圖與量測不碰剪貼簿");
    }
}
