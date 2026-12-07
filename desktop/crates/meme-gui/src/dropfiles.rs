//! 把檔案拖進視窗（照 淨機Sweep 的 dropfiles.rs，加上 OLE 的懸停提示）。
//!
//! 兩條路收同一個佇列：
//! - 一般權限時註冊自己的 OLE `IDropTarget`：檔案「拖到上面」就知道有幾個，畫面蓋上「放開就加入 N 張」（桌面-07），放開時收進來。
//! - 以系統管理員身分跑時，檔案總管（一般權限）的 OLE 拖放會被 UIPI 擋掉，所以不註冊 OLE，只收舊式的 `WM_DROPFILES`，
//!   並對它與搬資料用的 `WM_COPYDATA`、`WM_COPYGLOBALDATA` 開放訊息過濾。這條沒有「拖到上面」，所以沒有懸停提示。
//!
//! winit 自己的 OLE 拖放一律關掉（`with_drag_and_drop(false)`），不然兩邊搶同一個視窗的註冊。

use std::path::PathBuf;
use std::sync::Mutex;

static DROPPED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static HOVER: Mutex<Option<Hover>> = Mutex::new(None);

fn queue() -> std::sync::MutexGuard<'static, Vec<PathBuf>> {
    DROPPED.lock().unwrap_or_else(|e| e.into_inner())
}

fn hovering() -> std::sync::MutexGuard<'static, Option<Hover>> {
    HOVER.lock().unwrap_or_else(|e| e.into_inner())
}

/// 拿走到目前為止收到的檔。
pub fn take() -> Vec<PathBuf> {
    std::mem::take(&mut *queue())
}

/// 檔案正拖在視窗上、還沒放開：幾個項目、裡面有沒有資料夾（資料夾放開後才知道裡面幾張圖）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hover {
    pub count: usize,
    pub folders: bool,
}

impl Hover {
    pub fn of(paths: &[PathBuf]) -> Option<Hover> {
        (!paths.is_empty()).then(|| Hover {
            count: paths.len(),
            folders: paths.iter().any(|p| p.is_dir()),
        })
    }

    /// 覆蓋層的大字。
    pub fn headline(self) -> String {
        if self.folders {
            format!("放開就加入這 {} 個項目裡的圖", self.count)
        } else {
            format!("放開就加入 {} 張", self.count)
        }
    }
}

/// 現在有沒有檔案拖在視窗上。
pub fn hover() -> Option<Hover> {
    *hovering()
}

#[cfg(windows)]
mod win {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicIsize, Ordering};

    use eframe::egui;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Memory::{GHND, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows_sys::Win32::UI::Shell::{
        DROPFILES, DefSubclassProc, DragAcceptFiles, DragFinish, DragQueryFileW, HDROP,
        SetWindowSubclass,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ChangeWindowMessageFilterEx, MSGFLT_ALLOW, PostMessageW, WM_COPYDATA, WM_DROPFILES,
    };

    use super::Route;

    const WM_COPYGLOBALDATA: u32 = 0x0049;
    const SUBCLASS_ID: usize = 0x4D45_4D45;

    static CTX: OnceLock<egui::Context> = OnceLock::new();
    static HWND_: AtomicIsize = AtomicIsize::new(0);

    /// 視窗建好後呼叫一次。拿不到視窗代號就沒有拖放，其他功能照常。
    /// 回傳哪一條路收檔（`Ole` 才有懸停提示）。
    pub fn install(cc: &eframe::CreationContext<'_>) -> Route {
        let Ok(handle) = cc.window_handle() else {
            return Route::None;
        };
        let RawWindowHandle::Win32(w) = handle.as_raw() else {
            return Route::None;
        };
        let hwnd = w.hwnd.get() as HWND;
        let _ = CTX.set(cc.egui_ctx.clone());
        HWND_.store(hwnd as isize, Ordering::Relaxed);
        // SAFETY: hwnd 是 eframe 剛建好的主視窗；子類別程序與這幾個 API 都只在這個視窗的執行緒上用。
        unsafe {
            for msg in [WM_DROPFILES, WM_COPYDATA, WM_COPYGLOBALDATA] {
                ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, std::ptr::null_mut());
            }
            if SetWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID, 0) == 0 {
                return Route::None;
            }
            DragAcceptFiles(hwnd, 1);
        }
        if !elevated() && super::ole::register(hwnd as isize) {
            Route::Ole
        } else {
            Route::DropFiles
        }
    }

    /// 這個行程是不是以系統管理員身分（提高權限）在跑。
    fn elevated() -> bool {
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
        use windows_sys::Win32::Security::{
            GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
        };
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let mut token: HANDLE = std::ptr::null_mut();
        let mut info = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        // SAFETY: 查自己行程的權杖，用完關掉；查不到就當成提高權限（走比較保守的 WM_DROPFILES）。
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return true;
            }
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                (&mut info as *mut TOKEN_ELEVATION).cast(),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut len,
            );
            CloseHandle(token);
            ok == 0 || info.TokenIsElevated != 0
        }
    }

    pub(super) fn repaint() {
        if let Some(ctx) = CTX.get() {
            ctx.request_repaint();
        }
    }

    /// `HDROP`（剪貼簿或拖放資料裡的檔案清單）裡的路徑。
    pub(super) fn paths(hdrop: *mut core::ffi::c_void) -> Vec<PathBuf> {
        // SAFETY: 呼叫端給的是有效、已鎖定或系統交來的 HDROP。
        unsafe { query(hdrop as HDROP) }
    }

    unsafe extern "system" fn subclass(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if msg == WM_DROPFILES {
            let hdrop = wparam as HDROP;
            // SAFETY: WM_DROPFILES 的 wparam 就是系統交給我們的 HDROP，用完 DragFinish 釋放。
            let paths = unsafe { query(hdrop) };
            unsafe { DragFinish(hdrop) };
            super::queue().extend(paths);
            if let Some(ctx) = CTX.get() {
                ctx.request_repaint();
            }
            return 0;
        }
        // SAFETY: 其他訊息照原樣交回預設的處理。
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    unsafe fn query(hdrop: HDROP) -> Vec<PathBuf> {
        // SAFETY: 照 DragQueryFileW 的約定先問長度再配緩衝。
        let count = unsafe { DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0) };
        (0..count)
            .filter_map(|i| {
                let len = unsafe { DragQueryFileW(hdrop, i, std::ptr::null_mut(), 0) };
                let mut buf = vec![0u16; len as usize + 1];
                let got = unsafe { DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32) }
                    as usize;
                (got > 0).then(|| PathBuf::from(OsString::from_wide(&buf[..got])))
            })
            .collect()
    }

    /// 測試與截圖用：自己組一個 HDROP 投遞 `WM_DROPFILES` 給自己的視窗，走的是跟檔案總管拖進來同一條收檔路徑。
    pub fn simulate(paths: &[&Path]) -> bool {
        let hwnd = HWND_.load(Ordering::Relaxed) as HWND;
        if hwnd.is_null() || paths.is_empty() {
            return false;
        }
        let mut wide: Vec<u16> = Vec::new();
        for p in paths {
            wide.extend(p.as_os_str().encode_wide());
            wide.push(0);
        }
        wide.push(0);
        let header = std::mem::size_of::<DROPFILES>();
        // SAFETY: 配一塊 GHND 記憶體寫 DROPFILES 標頭＋以兩個 0 結尾的寬字元路徑串，交給視窗後由 DragFinish 釋放。
        unsafe {
            let mem = GlobalAlloc(GHND, header + wide.len() * 2);
            if mem.is_null() {
                return false;
            }
            let p = GlobalLock(mem) as *mut u8;
            if p.is_null() {
                return false;
            }
            let df = p as *mut DROPFILES;
            (*df).pFiles = header as u32;
            (*df).fWide = 1;
            std::ptr::copy_nonoverlapping(
                wide.as_ptr() as *const u8,
                p.add(header),
                wide.len() * 2,
            );
            GlobalUnlock(mem);
            PostMessageW(hwnd, WM_DROPFILES, mem as WPARAM, 0) != 0
        }
    }
}

/// 拖放走哪一條路。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// OLE `IDropTarget`：有懸停提示。
    Ole,
    /// 只有 `WM_DROPFILES`（以系統管理員身分跑、或 OLE 註冊不起來）：放開才知道。
    DropFiles,
    None,
}

#[cfg(windows)]
mod ole {
    use std::path::PathBuf;

    use windows::Win32::Foundation::{HWND, POINTL};
    use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
    use windows::Win32::System::Ole::{
        CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl,
        OleInitialize, RegisterDragDrop, ReleaseStgMedium,
    };
    use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
    use windows::core::{Ref, implement};

    #[implement(IDropTarget)]
    struct Target;

    /// 拖放資料裡的檔案清單（沒有檔案、或給的不是檔案就是空的）。
    fn paths_of(data: &IDataObject) -> Vec<PathBuf> {
        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        // SAFETY: 照 IDataObject::GetData 的約定取 HGLOBAL 型的 CF_HDROP，用完 ReleaseStgMedium 還回去。
        unsafe {
            let Ok(mut medium) = data.GetData(&format) else {
                return Vec::new();
            };
            let paths = super::win::paths(medium.u.hGlobal.0);
            ReleaseStgMedium(&mut medium);
            paths
        }
    }

    fn set_effect(effect: *mut DROPEFFECT, on: bool) {
        if !effect.is_null() {
            // SAFETY: OLE 給的輸出參數。
            unsafe { *effect = if on { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        }
    }

    impl IDropTarget_Impl for Target_Impl {
        fn DragEnter(
            &self,
            data: Ref<IDataObject>,
            _keys: MODIFIERKEYS_FLAGS,
            _pt: &POINTL,
            effect: *mut DROPEFFECT,
        ) -> windows::core::Result<()> {
            let hover = data.as_ref().and_then(|d| super::Hover::of(&paths_of(d)));
            *super::hovering() = hover;
            set_effect(effect, hover.is_some());
            super::win::repaint();
            Ok(())
        }

        fn DragOver(
            &self,
            _keys: MODIFIERKEYS_FLAGS,
            _pt: &POINTL,
            effect: *mut DROPEFFECT,
        ) -> windows::core::Result<()> {
            set_effect(effect, super::hovering().is_some());
            Ok(())
        }

        fn DragLeave(&self) -> windows::core::Result<()> {
            *super::hovering() = None;
            super::win::repaint();
            Ok(())
        }

        fn Drop(
            &self,
            data: Ref<IDataObject>,
            _keys: MODIFIERKEYS_FLAGS,
            _pt: &POINTL,
            effect: *mut DROPEFFECT,
        ) -> windows::core::Result<()> {
            let paths = data.as_ref().map(paths_of).unwrap_or_default();
            set_effect(effect, !paths.is_empty());
            *super::hovering() = None;
            super::queue().extend(paths);
            super::win::repaint();
            Ok(())
        }
    }

    /// 在主視窗註冊 OLE 拖放目標。OLE 在這條執行緒開不起來（已經是別的 COM 模式）就回 `false`，退回 `WM_DROPFILES`。
    pub fn register(hwnd: isize) -> bool {
        // SAFETY: 在建視窗的那條執行緒（畫面執行緒）上初始化 OLE 並註冊；視窗關掉時 OLE 自己撤銷。
        unsafe {
            if OleInitialize(None).is_err() {
                return false;
            }
            let target: IDropTarget = Target.into();
            RegisterDragDrop(HWND(hwnd as _), &target).is_ok()
        }
    }
}

#[cfg(windows)]
pub use win::{install, simulate};

#[cfg(not(windows))]
pub fn install(_cc: &eframe::CreationContext<'_>) -> Route {
    Route::None
}

#[cfg(not(windows))]
pub fn simulate(_paths: &[&std::path::Path]) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hovering_files_or_folders_reads_like_the_mockup() {
        let tmp = tempfile::tempdir().unwrap();
        let files: Vec<PathBuf> = (0..5)
            .map(|i| tmp.path().join(format!("{i}.png")))
            .collect();
        assert_eq!(
            Hover::of(&files).map(Hover::headline).as_deref(),
            Some("放開就加入 5 張")
        );
        let mixed = vec![files[0].clone(), tmp.path().to_path_buf()];
        assert_eq!(
            Hover::of(&mixed).map(Hover::headline).as_deref(),
            Some("放開就加入這 2 個項目裡的圖"),
            "有資料夾時不知道幾張"
        );
        assert_eq!(Hover::of(&[]), None, "拖來的不是檔案就沒有提示");
    }
}
