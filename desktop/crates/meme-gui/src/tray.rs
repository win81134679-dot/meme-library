//! 背景的 Win32 執行緒：一個看不見的視窗，收全域快捷鍵（`WM_HOTKEY`）、系統匣圖示的點擊與右鍵選單、
//! 第二個梗圖庫行程轉過來的要求（`instance.rs`），再把它們變成 `Event` 交給畫面那邊。
//!
//! 快速面板的視窗由這條執行緒直接擺到滑鼠所在螢幕的中央、叫到前景：收到快捷鍵的行程才有權搶前景，
//! 而且 eframe 對藏起來的視窗會把重畫拖到 100 ms 一次，不能等畫面那邊的下一格再來顯示。
//! 不掛任何 hook，也不碰別的行程。

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use eframe::egui;

use crate::hotkey::Hotkey;

/// 安裝版的隱藏視窗類別名；第二個行程用它找到第一個（`instance.rs`）。
pub const CLASS: &str = "meme-gui-shell";
/// 第二個行程轉過來的要求（`RegisterWindowMessageW`）。
pub const ACTIVATE_MESSAGE: &str = "meme-gui-activate";
pub const HOTKEY_ID: i32 = 1;
const HOTKEY_TRIAL_ID: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// 叫出快速面板；`at` 是快捷鍵按下（或選單點下）的時間。
    Quick {
        at: Instant,
    },
    ShowMain,
    PasteClipboard,
    SyncNow,
    TogglePause,
    CheckUpdate,
    Quit,
}

/// 第二個行程要第一個做的事（`WPARAM`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    ShowMain = 0,
    Quick = 1,
}

impl Request {
    fn from_wparam(w: usize) -> Option<Request> {
        match w {
            0 => Some(Request::ShowMain),
            1 => Some(Request::Quick),
            _ => None,
        }
    }
}

/// 右鍵選單要顯示的狀態，畫面那邊更新、這條執行緒在開選單時讀。
#[derive(Debug, Clone, Default)]
pub struct MenuState {
    pub hotkey: Option<Hotkey>,
    pub cloud: bool,
    pub paused: bool,
    /// 「立即同步」右邊的字（「2 分鐘前」）。
    pub last_sync: Option<String>,
    /// 「檢查更新」右邊的字（「有新版 0.2.0」）。
    pub update: Option<String>,
}

pub struct Options {
    pub class: String,
    /// 右下角放圖示（截圖、量測、測試不放）。
    pub icon: bool,
    /// 快速面板視窗的標題，用來找到它。
    pub panel_title: String,
    /// 面板擺到螢幕外、不搶焦點（截圖、量測）。
    pub offscreen: bool,
    pub ctx: Option<egui::Context>,
    /// 面板在 egui 裡的 viewport：顯示後請它重畫（擺在螢幕外時 Windows 不會送 WM_PAINT）。
    pub panel_viewport: Option<egui::ViewportId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyError {
    /// 別的程式已經註冊了同一組。
    Taken,
    Other(String),
}

type Balloon = Arc<Mutex<Option<(String, String)>>>;

pub struct Shell {
    hwnd: isize,
    pub events: Receiver<Event>,
    pub menu: Arc<Mutex<MenuState>>,
    icon: bool,
    balloon: Balloon,
    thread: Option<JoinHandle<()>>,
}

impl Shell {
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    pub fn try_event(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::cell::Cell;
    use windows_sys::Win32::Foundation::{
        GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, COLOR_MENUTEXT, CreateDIBSection, DIB_RGB_COLORS,
        DeleteObject, GetMonitorInfoW, GetSysColor, HBITMAP, MONITOR_DEFAULTTONEAREST, MONITORINFO,
        MonitorFromPoint,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const WM_TRAY: u32 = WM_APP + 1;
    const WM_SET_HOTKEY: u32 = WM_APP + 2;
    const WM_SHOW_QUICK: u32 = WM_APP + 3;
    const WM_HIDE_PANEL: u32 = WM_APP + 4;
    const WM_BALLOON: u32 = WM_APP + 5;
    const WM_STOP: u32 = WM_APP + 6;
    const ID_QUICK: usize = 1;
    const ID_PASTE: usize = 2;
    const ID_OPEN: usize = 3;
    const ID_SYNC: usize = 4;
    const ID_PAUSE: usize = 5;
    const ID_QUIT: usize = 6;
    const ID_UPDATE: usize = 7;
    const ICO: &[u8] = include_bytes!("../../../../assets/icon.ico");

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn copy_into(dst: &mut [u16], s: &str) {
        let src: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
        dst[..src.len()].copy_from_slice(&src);
        dst[src.len()] = 0;
    }

    struct State {
        tx: Sender<Event>,
        ctx: Option<egui::Context>,
        panel_viewport: Option<egui::ViewportId>,
        menu: Arc<Mutex<MenuState>>,
        panel_title: Vec<u16>,
        panel: Cell<HWND>,
        /// 叫出面板前在前景的視窗；面板收起來時還給它，Ctrl+V 才貼得到原本的聊天視窗。
        previous: Cell<HWND>,
        /// 現在註冊著的（修飾鍵旗標, 虛擬鍵碼），沒有是 (0, 0)。
        hotkey: Cell<(u32, u32)>,
        offscreen: bool,
        icon: bool,
        hicon: HICON,
        taskbar_created: u32,
        activate: u32,
        balloon: Balloon,
    }

    impl State {
        fn send(&self, e: Event) {
            let _ = self.tx.send(e);
            if let Some(ctx) = &self.ctx {
                ctx.request_repaint();
            }
        }
    }

    pub fn start(opts: Options) -> Result<Shell, String> {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<isize, String>>();
        let menu = Arc::new(Mutex::new(MenuState::default()));
        let balloon = Balloon::default();
        let icon = opts.icon;
        let shared = (menu.clone(), balloon.clone());
        let thread = std::thread::Builder::new()
            .name("meme-shell".into())
            .spawn(move || unsafe { run(opts, tx, shared, ready_tx) })
            .map_err(|e| e.to_string())?;
        let hwnd = ready_rx
            .recv()
            .map_err(|_| "系統匣執行緒沒開起來".to_string())??;
        crate::clipboard_out::set_owner(hwnd);
        Ok(Shell {
            hwnd,
            events: rx,
            menu,
            icon,
            balloon,
            thread: Some(thread),
        })
    }

    unsafe fn run(
        opts: Options,
        tx: Sender<Event>,
        (menu, balloon): (Arc<Mutex<MenuState>>, Balloon),
        ready: Sender<Result<isize, String>>,
    ) {
        unsafe {
            let class = wide(&opts.class);
            let hinst = GetModuleHandleW(std::ptr::null());
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
            };
            RegisterClassW(&wc);
            // 一般的隱藏頂層視窗（不是 HWND_MESSAGE）：FindWindowW 找得到，也收得到 TaskbarCreated 廣播。
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                let _ = ready.send(Err(format!("開不了隱藏視窗（{}）", GetLastError())));
                return;
            }
            let activate = RegisterWindowMessageW(wide(ACTIVATE_MESSAGE).as_ptr());
            // 第一個行程以系統管理員執行、第二個沒有時，UIPI 會擋掉一般權限送來的訊息。
            ChangeWindowMessageFilterEx(hwnd, activate, MSGFLT_ALLOW, std::ptr::null_mut());
            let state = Box::new(State {
                tx,
                ctx: opts.ctx,
                panel_viewport: opts.panel_viewport,
                menu,
                panel_title: opts.panel_title.encode_utf16().collect(),
                panel: Cell::new(std::ptr::null_mut()),
                previous: Cell::new(std::ptr::null_mut()),
                hotkey: Cell::new((0, 0)),
                offscreen: opts.offscreen,
                icon: opts.icon,
                hicon: load_icon(),
                taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
                activate,
                balloon,
            });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
            if opts.icon {
                add_icon(hwnd);
            }
            let _ = ready.send(Ok(hwnd as isize));
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    unsafe fn state<'a>(hwnd: HWND) -> Option<&'a State> {
        unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State).as_ref() }
    }

    /// 編進 exe 的 `icon.ico` 裡挑最接近系統匣尺寸的那一張。
    fn load_icon() -> HICON {
        unsafe {
            let (cx, cy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
            let offset = LookupIconIdFromDirectoryEx(ICO.as_ptr(), 1, cx, cy, LR_DEFAULTCOLOR);
            let icon = usize::try_from(offset)
                .ok()
                .filter(|&o| o > 0 && o < ICO.len())
                .map(|o| {
                    CreateIconFromResourceEx(
                        ICO[o..].as_ptr(),
                        (ICO.len() - o) as u32,
                        1,
                        0x0003_0000,
                        cx,
                        cy,
                        LR_DEFAULTCOLOR,
                    )
                })
                .unwrap_or(std::ptr::null_mut());
            if icon.is_null() {
                LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
            } else {
                icon
            }
        }
    }

    fn base(hwnd: HWND) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid
    }

    unsafe fn add_icon(hwnd: HWND) {
        let Some(s) = (unsafe { state(hwnd) }) else {
            return;
        };
        let mut nid = base(hwnd);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = s.hicon;
        copy_into(&mut nid.szTip, "梗圖庫");
        unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
    }

    /// 自己這個行程、標題相符的視窗（快速面板）。
    unsafe fn find_panel(s: &State) -> HWND {
        let cached = s.panel.get();
        if !cached.is_null() && unsafe { IsWindow(cached) } != 0 {
            return cached;
        }
        struct Search<'a> {
            title: &'a [u16],
            pid: u32,
            found: HWND,
        }
        unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> windows_sys::core::BOOL {
            let search = unsafe { &mut *(lparam as *mut Search) };
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
            if pid != search.pid {
                return 1;
            }
            let mut buf = [0u16; 128];
            let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
            if usize::try_from(n).is_ok_and(|n| buf[..n] == *search.title) {
                search.found = hwnd;
                return 0;
            }
            1
        }
        let mut search = Search {
            title: &s.panel_title,
            pid: unsafe { GetCurrentProcessId() },
            found: std::ptr::null_mut(),
        };
        unsafe { EnumWindows(Some(each), &mut search as *mut Search as LPARAM) };
        s.panel.set(search.found);
        search.found
    }

    /// 面板擺到滑鼠所在螢幕工作區的正中央、放到最上層、叫到前景。
    /// 先移進那個螢幕再量大小：跨到不同縮放的螢幕時 winit 會照新的 DPI 調整視窗大小。
    unsafe fn show_panel(s: &State) -> bool {
        unsafe {
            let panel = find_panel(s);
            if panel.is_null() {
                return false;
            }
            if s.offscreen {
                SetWindowPos(
                    panel,
                    HWND_TOPMOST,
                    -20000,
                    -20000,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                return true;
            }
            let fg = GetForegroundWindow();
            if fg != panel {
                s.previous.set(fg);
            }
            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi);
            let work = mi.rcWork;
            SetWindowPos(
                panel,
                HWND_TOPMOST,
                work.left,
                work.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let mut r: RECT = std::mem::zeroed();
            GetWindowRect(panel, &mut r);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let x = work.left + ((work.right - work.left) - w) / 2;
            let y = work.top + ((work.bottom - work.top) - h) / 2;
            SetWindowPos(panel, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_SHOWWINDOW);
            SetForegroundWindow(panel);
            true
        }
    }

    unsafe fn quick(hwnd: HWND, at: Instant) {
        let Some(s) = (unsafe { state(hwnd) }) else {
            return;
        };
        // 先送事件再顯示：面板第一格畫的時候一定已經是「開著」，不會把剛顯示的自己又藏起來。
        s.send(Event::Quick { at });
        unsafe { show_panel(s) };
        if let (Some(ctx), Some(id)) = (&s.ctx, s.panel_viewport) {
            ctx.request_repaint_of(id);
        }
    }

    /// `restore`：把前景還給叫出面板前的那個視窗（Esc、複製完）；點到別處或改開主視窗時不還。
    unsafe fn hide_panel(s: &State, restore: bool) {
        unsafe {
            let panel = find_panel(s);
            if panel.is_null() {
                return;
            }
            ShowWindow(panel, SW_HIDE);
            let prev = s.previous.replace(std::ptr::null_mut());
            if restore && !s.offscreen && !prev.is_null() && IsWindow(prev) != 0 {
                SetForegroundWindow(prev);
            }
        }
    }

    /// 選單列左邊的小圖示：32 位元預乘透明度的 DIB（Windows 選單才畫得出半透明的邊）。
    unsafe fn menu_bitmap(icon: crate::menu_icons::MenuIcon) -> HBITMAP {
        unsafe {
            let size = GetSystemMetrics(SM_CXSMICON).max(16) as u32;
            let c = GetSysColor(COLOR_MENUTEXT);
            let rgb = [
                (c & 0xFF) as u8,
                ((c >> 8) & 0xFF) as u8,
                ((c >> 16) & 0xFF) as u8,
            ];
            let px = crate::menu_icons::pixels(icon, size, rgb);
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = size as i32;
            bi.bmiHeader.biHeight = -(size as i32);
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            bi.bmiHeader.biCompression = BI_RGB;
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(
                std::ptr::null_mut(),
                &bi,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            if !bmp.is_null() && !bits.is_null() && px.len() == (size * size * 4) as usize {
                std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u8, px.len());
            }
            bmp
        }
    }

    /// 右鍵選單（還沒顯示）與它用到的點陣圖；用完 `DestroyMenu` 再刪點陣圖。
    pub(super) unsafe fn build_menu(m: &MenuState) -> (HMENU, Vec<HBITMAP>) {
        use crate::menu_icons::MenuIcon;
        unsafe {
            let pm = CreatePopupMenu();
            let mut bitmaps: Vec<HBITMAP> = Vec::new();
            let mut item = |id: usize, text: &str, enabled: bool, icon: MenuIcon| {
                let flags = if enabled {
                    MF_STRING
                } else {
                    MF_STRING | MF_GRAYED
                };
                AppendMenuW(pm, flags, id, wide(text).as_ptr());
                let bmp = menu_bitmap(icon);
                if !bmp.is_null() {
                    let mut mii: MENUITEMINFOW = std::mem::zeroed();
                    mii.cbSize = std::mem::size_of::<MENUITEMINFOW>() as u32;
                    mii.fMask = MIIM_BITMAP;
                    mii.hbmpItem = bmp;
                    SetMenuItemInfoW(pm, id as u32, 0, &mii);
                    bitmaps.push(bmp);
                }
            };
            let quick = match m.hotkey {
                Some(k) => format!("快速面板\t{k}"),
                None => "快速面板".into(),
            };
            item(ID_QUICK, &quick, true, MenuIcon::Search);
            item(ID_PASTE, "把剪貼簿的圖收進來", true, MenuIcon::Import);
            item(ID_OPEN, "開啟梗圖庫", true, MenuIcon::Grid);
            AppendMenuW(pm, MF_SEPARATOR, 0, std::ptr::null());
            let sync = match &m.last_sync {
                Some(t) if m.cloud => format!("立即同步\t{t}"),
                _ => "立即同步".into(),
            };
            item(ID_SYNC, &sync, m.cloud && !m.paused, MenuIcon::Sync);
            let (pause, icon) = if m.paused {
                ("繼續同步", MenuIcon::Play)
            } else {
                ("暫停同步", MenuIcon::Pause)
            };
            item(ID_PAUSE, pause, true, icon);
            AppendMenuW(pm, MF_SEPARATOR, 0, std::ptr::null());
            let update = match &m.update {
                Some(t) => format!("檢查更新	{t}"),
                None => "檢查更新".into(),
            };
            item(ID_UPDATE, &update, true, MenuIcon::Update);
            item(ID_QUIT, "結束", true, MenuIcon::Quit);
            (pm, bitmaps)
        }
    }

    unsafe fn menu(hwnd: HWND, s: &State) {
        let m = s.menu.lock().unwrap_or_else(|e| e.into_inner()).clone();
        unsafe {
            let (pm, bitmaps) = build_menu(&m);
            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            // 不先叫到前景，點選單外面時選單不會收起來（Shell_NotifyIcon 文件的已知行為）。
            SetForegroundWindow(hwnd);
            TrackPopupMenu(
                pm,
                TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                hwnd,
                std::ptr::null(),
            );
            PostMessageW(hwnd, WM_NULL, 0, 0);
            DestroyMenu(pm);
            for b in bitmaps {
                DeleteObject(b);
            }
        }
    }

    unsafe extern "system" fn wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_DESTROY => unsafe {
                let raw = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut State;
                if !raw.is_null() {
                    drop(Box::from_raw(raw));
                }
                PostQuitMessage(0);
                return 0;
            },
            WM_STOP => unsafe {
                let icon = state(hwnd).is_some_and(|s| s.icon);
                UnregisterHotKey(hwnd, HOTKEY_ID);
                if icon {
                    Shell_NotifyIconW(NIM_DELETE, &base(hwnd));
                }
                DestroyWindow(hwnd);
                return 0;
            },
            _ => {}
        }
        let Some(s) = (unsafe { state(hwnd) }) else {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        };
        match msg {
            WM_HOTKEY if wparam as i32 == HOTKEY_ID => {
                unsafe { quick(hwnd, Instant::now()) };
                0
            }
            WM_SHOW_QUICK => {
                unsafe { quick(hwnd, Instant::now()) };
                0
            }
            WM_HIDE_PANEL => {
                unsafe { hide_panel(s, wparam != 0) };
                0
            }
            // 新的那組先用另一個編號試註冊，成功才放掉舊的：換失敗時原本那組照樣能用。
            WM_SET_HOTKEY => unsafe {
                let new = (wparam as u32, lparam as u32);
                if wparam == 0 {
                    UnregisterHotKey(hwnd, HOTKEY_ID);
                    s.hotkey.set((0, 0));
                    return 0;
                }
                if new == s.hotkey.get() {
                    return 0;
                }
                if RegisterHotKey(hwnd, HOTKEY_TRIAL_ID, new.0, new.1) == 0 {
                    return GetLastError().max(1) as LRESULT;
                }
                UnregisterHotKey(hwnd, HOTKEY_TRIAL_ID);
                UnregisterHotKey(hwnd, HOTKEY_ID);
                if RegisterHotKey(hwnd, HOTKEY_ID, new.0, new.1) == 0 {
                    s.hotkey.set((0, 0));
                    return GetLastError().max(1) as LRESULT;
                }
                s.hotkey.set(new);
                0
            },
            WM_TRAY => {
                match lparam as u32 {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => s.send(Event::ShowMain),
                    WM_RBUTTONUP => unsafe { menu(hwnd, s) },
                    _ => {}
                }
                0
            }
            WM_COMMAND => {
                match wparam & 0xFFFF {
                    ID_QUICK => unsafe { quick(hwnd, Instant::now()) },
                    ID_PASTE => s.send(Event::PasteClipboard),
                    ID_OPEN => s.send(Event::ShowMain),
                    ID_SYNC => s.send(Event::SyncNow),
                    ID_PAUSE => s.send(Event::TogglePause),
                    ID_UPDATE => s.send(Event::CheckUpdate),
                    ID_QUIT => s.send(Event::Quit),
                    _ => {}
                }
                0
            }
            WM_BALLOON => {
                if let Some((title, body)) =
                    s.balloon.lock().unwrap_or_else(|e| e.into_inner()).take()
                {
                    let mut nid = base(hwnd);
                    nid.uFlags = NIF_INFO;
                    nid.dwInfoFlags = NIIF_INFO;
                    copy_into(&mut nid.szInfoTitle, &title);
                    copy_into(&mut nid.szInfo, &body);
                    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
                }
                0
            }
            m if m == s.activate && m != 0 => {
                match Request::from_wparam(wparam) {
                    Some(Request::Quick) => unsafe { quick(hwnd, Instant::now()) },
                    Some(Request::ShowMain) => s.send(Event::ShowMain),
                    None => {}
                }
                0
            }
            m if m == s.taskbar_created && m != 0 => {
                if s.icon {
                    unsafe { add_icon(hwnd) };
                }
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    impl Shell {
        /// 換一組全域快捷鍵（`None` 是取消）。註冊在這條執行緒上，結果同步回來。
        pub fn set_hotkey(&self, key: Option<Hotkey>) -> Result<(), HotkeyError> {
            let (mods, vk) = key.map_or((0, 0), Hotkey::win32);
            let code = unsafe {
                SendMessageW(
                    self.hwnd as HWND,
                    WM_SET_HOTKEY,
                    mods as WPARAM,
                    vk as LPARAM,
                )
            };
            const ERROR_HOTKEY_ALREADY_REGISTERED: isize = 1409;
            match code {
                0 => Ok(()),
                ERROR_HOTKEY_ALREADY_REGISTERED => Err(HotkeyError::Taken),
                c => Err(HotkeyError::Other(format!("Windows 錯誤碼 {c}"))),
            }
        }

        /// 跟快捷鍵按下走同一條路叫出面板（`--quick`、`--bench quick`）。
        pub fn show_quick(&self) {
            unsafe { PostMessageW(self.hwnd as HWND, WM_SHOW_QUICK, 0, 0) };
        }

        /// 假裝快捷鍵被按下：對自己的隱藏視窗投一個 `WM_HOTKEY`（不經過鍵盤）。
        #[cfg(test)]
        pub fn post_hotkey(&self) {
            unsafe { PostMessageW(self.hwnd as HWND, WM_HOTKEY, HOTKEY_ID as WPARAM, 0) };
        }

        pub fn hide_panel(&self, restore_focus: bool) {
            unsafe {
                PostMessageW(
                    self.hwnd as HWND,
                    WM_HIDE_PANEL,
                    WPARAM::from(restore_focus),
                    0,
                )
            };
        }

        /// 系統匣氣球通知（沒有登記通知來源時的退路）。
        pub fn balloon(&self, title: &str, body: &str) {
            if !self.icon {
                return;
            }
            *self.balloon.lock().unwrap_or_else(|e| e.into_inner()) =
                Some((title.to_string(), body.to_string()));
            unsafe { PostMessageW(self.hwnd as HWND, WM_BALLOON, 0, 0) };
        }

        /// 拿掉圖示、取消快捷鍵、關掉執行緒，等它結束。
        /// 最多等 2 秒：結束時畫面執行緒已經不收訊息，這條執行緒若正卡在跨執行緒擺面板，就不等它。
        pub fn stop(&mut self) {
            if let Some(t) = self.thread.take() {
                unsafe { PostMessageW(self.hwnd as HWND, WM_STOP, 0, 0) };
                let deadline = Instant::now() + std::time::Duration::from_secs(2);
                while !t.is_finished() && Instant::now() < deadline {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                if t.is_finished() {
                    let _ = t.join();
                }
            }
        }
    }
}

#[cfg(windows)]
pub use imp::start;

impl Drop for Shell {
    fn drop(&mut self) {
        #[cfg(windows)]
        self.stop();
    }
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    static N: AtomicU32 = AtomicU32::new(0);

    fn shell() -> Shell {
        let class = format!(
            "meme-gui-shell-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        );
        start(Options {
            class,
            icon: false,
            panel_title: "沒有這個視窗".into(),
            offscreen: true,
            ctx: None,
            panel_viewport: None,
        })
        .unwrap()
    }

    /// 不會跟任何人撞的組合，註冊完馬上取消（不搶使用者的按鍵）。
    fn rare() -> Hotkey {
        Hotkey::parse("Ctrl+Alt+Shift+F23").unwrap()
    }

    #[test]
    fn a_second_registration_of_the_same_combo_is_reported_as_taken() {
        let a = shell();
        let b = shell();
        assert_eq!(a.set_hotkey(Some(rare())), Ok(()));
        assert_eq!(b.set_hotkey(Some(rare())), Err(HotkeyError::Taken));
        assert_eq!(a.set_hotkey(None), Ok(()));
        assert_eq!(b.set_hotkey(Some(rare())), Ok(()), "放掉之後就能註冊");
        assert_eq!(
            b.set_hotkey(Some(rare())),
            Ok(()),
            "再註冊同一組不算撞到自己"
        );
        assert_eq!(b.set_hotkey(None), Ok(()));
    }

    #[test]
    fn a_failed_change_keeps_the_old_combo_working() {
        let (mine, other) = (
            Hotkey::parse("Ctrl+Alt+Shift+F21").unwrap(),
            Hotkey::parse("Ctrl+Alt+Shift+F22").unwrap(),
        );
        let a = shell();
        let b = shell();
        assert_eq!(a.set_hotkey(Some(mine)), Ok(()));
        assert_eq!(b.set_hotkey(Some(other)), Ok(()));
        assert_eq!(b.set_hotkey(Some(mine)), Err(HotkeyError::Taken));
        assert_eq!(
            a.set_hotkey(Some(other)),
            Err(HotkeyError::Taken),
            "b 換失敗後仍握著原本那組"
        );
        a.set_hotkey(None).unwrap();
        b.set_hotkey(None).unwrap();
    }

    #[test]
    fn a_hotkey_message_becomes_a_quick_event_with_its_time() {
        let s = shell();
        let before = Instant::now();
        s.post_hotkey();
        match s.events.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Quick { at } => assert!(at >= before),
            other => panic!("收到 {other:?}"),
        }
    }

    #[test]
    fn every_menu_row_has_an_icon_and_pausing_flips_the_wording() {
        use windows_sys::Win32::Graphics::Gdi::DeleteObject;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DestroyMenu, GetMenuItemCount, GetMenuItemInfoW, MENUITEMINFOW, MIIM_BITMAP,
            MIIM_STRING,
        };
        for paused in [false, true] {
            let state = MenuState {
                paused,
                cloud: true,
                ..MenuState::default()
            };
            let (pm, bitmaps) = unsafe { imp::build_menu(&state) };
            assert_eq!(unsafe { GetMenuItemCount(pm) }, 9, "7 列＋2 條分隔線");
            assert_eq!(bitmaps.len(), 7, "每一列一個圖示");
            let mut labels = Vec::new();
            for pos in [0u32, 1, 2, 4, 5, 7, 8] {
                let mut buf = [0u16; 64];
                let mut mii: MENUITEMINFOW = unsafe { std::mem::zeroed() };
                mii.cbSize = std::mem::size_of::<MENUITEMINFOW>() as u32;
                mii.fMask = MIIM_BITMAP | MIIM_STRING;
                mii.dwTypeData = buf.as_mut_ptr();
                mii.cch = buf.len() as u32;
                assert_ne!(unsafe { GetMenuItemInfoW(pm, pos, 1, &mut mii) }, 0);
                assert!(!mii.hbmpItem.is_null(), "第 {pos} 列有圖示");
                labels.push(String::from_utf16_lossy(&buf[..mii.cch as usize]));
            }
            assert_eq!(
                labels[4],
                if paused {
                    "繼續同步"
                } else {
                    "暫停同步"
                }
            );
            assert_eq!(&labels[5..], ["檢查更新", "結束"]);
            unsafe {
                DestroyMenu(pm);
                for b in bitmaps {
                    DeleteObject(b);
                }
            }
        }
    }

    #[test]
    fn the_update_row_shows_a_new_version_next_to_its_label() {
        use windows_sys::Win32::Graphics::Gdi::DeleteObject;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DestroyMenu, GetMenuStringW, MF_BYPOSITION,
        };
        let label = |update: Option<&str>| {
            let state = MenuState {
                update: update.map(str::to_string),
                ..MenuState::default()
            };
            let (pm, bitmaps) = unsafe { imp::build_menu(&state) };
            let mut buf = [0u16; 64];
            let n = unsafe { GetMenuStringW(pm, 7, buf.as_mut_ptr(), 64, MF_BYPOSITION) };
            unsafe {
                DestroyMenu(pm);
                for b in bitmaps {
                    DeleteObject(b);
                }
            }
            String::from_utf16_lossy(&buf[..n as usize])
        };
        assert_eq!(label(None), "檢查更新");
        assert_eq!(label(Some("有新版 0.2.0")), "檢查更新	有新版 0.2.0");
    }

    #[test]
    fn stopping_destroys_the_window_and_a_second_stop_is_harmless() {
        use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;
        let mut s = shell();
        assert_ne!(unsafe { IsWindow(s.hwnd() as _) }, 0);
        s.stop();
        assert_eq!(unsafe { IsWindow(s.hwnd() as _) }, 0, "隱藏視窗收掉了");
        s.stop();
    }
}
