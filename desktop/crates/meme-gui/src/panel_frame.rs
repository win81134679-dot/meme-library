//! 快速面板視窗的外框：視窗跟面板一樣大、整個都是工作區，圓角與陰影交給系統畫，沒有 DWM 的邊框線。
//!
//! egui-winit 對無邊框視窗一律開 winit 的 undecorated shadow：視窗保留 `WS_CAPTION`，DWM 沿整個視窗矩形畫陰影
//! 與 1px 邊框，winit 還在 `WM_NCCALCSIZE` 把工作區往下推 1px，頂端那 1px 非工作區由 DWM 塗標題列顏色。
//! 以前視窗比面板大一圈（陰影由 egui 畫在透明邊距裡），使用者看到的就是面板外面那個框。
//!
//! 現在：視窗＝面板；接手面板視窗的 `WM_NCCALCSIZE` 讓整個視窗都是工作區（拿掉頂端那 1px），
//! 改用 `DwmExtendFrameIntoClientArea` 留住系統陰影（延伸進來的那 1px 框被不透明的面板蓋住）；
//! Windows 11 再要 DWM 圓角、拿掉邊框線。Windows 10 沒有這兩個屬性：直角加系統陰影。

use eframe::egui::Color32;

/// 上一次套用時的樣子；底色或視窗大小（換到不同縮放的螢幕）變了才重套。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Applied {
    bg: Color32,
    size: (i32, i32),
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMWCP_ROUND, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
    };
    use windows_sys::Win32::Graphics::Gdi::{RDW_INTERNALPAINT, RDW_INVALIDATE, RedrawWindow};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Controls::MARGINS;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, EnumThreadWindows, GWLP_WNDPROC, GetWindowLongPtrW, GetWindowRect,
        GetWindowTextW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SetWindowLongPtrW, SetWindowPos, WM_NCCALCSIZE, WNDPROC,
    };

    /// winit 原本的視窗程序；面板視窗只有一個。
    static ORIGINAL: AtomicIsize = AtomicIsize::new(0);

    unsafe extern "system" fn panel_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_NCCALCSIZE && wparam != 0 {
            return 0;
        }
        let original: WNDPROC = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed)) };
        unsafe { CallWindowProcW(original, hwnd, msg, wparam, lparam) }
    }

    /// 這條執行緒（畫面執行緒，winit 在這裡開所有視窗）上標題相符的視窗。
    fn find(title: &str) -> Option<HWND> {
        struct Search {
            title: Vec<u16>,
            found: HWND,
        }
        unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> windows_sys::core::BOOL {
            let search = unsafe { &mut *(lparam as *mut Search) };
            let mut buf = [0u16; 128];
            let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
            if usize::try_from(n).is_ok_and(|n| buf[..n] == *search.title) {
                search.found = hwnd;
                return 0;
            }
            1
        }
        let mut search = Search {
            title: title.encode_utf16().collect(),
            found: std::ptr::null_mut(),
        };
        unsafe {
            EnumThreadWindows(
                GetCurrentThreadId(),
                Some(each),
                &mut search as *mut Search as LPARAM,
            )
        };
        (!search.found.is_null()).then_some(search.found)
    }

    fn set(hwnd: HWND, attribute: i32, value: u32) -> i32 {
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute as u32,
                (&value as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        }
    }

    fn colorref(c: Color32) -> u32 {
        u32::from(c.r()) | (u32::from(c.g()) << 8) | (u32::from(c.b()) << 16)
    }

    pub fn invalidate(title: &str) {
        if let Some(hwnd) = find(title) {
            unsafe {
                RedrawWindow(
                    hwnd,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    RDW_INVALIDATE | RDW_INTERNALPAINT,
                )
            };
        }
    }

    pub fn sync(title: &str, bg: Color32, last: &mut Option<Applied>) {
        let Some(hwnd) = find(title) else {
            return;
        };
        let mut r: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetWindowRect(hwnd, &mut r) };
        let size = (r.right - r.left, r.bottom - r.top);
        if last.is_some_and(|a| (a.bg, a.size) == (bg, size)) {
            return;
        }
        let proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = panel_proc;
        let ours = proc as usize as isize;
        unsafe {
            if GetWindowLongPtrW(hwnd, GWLP_WNDPROC) != ours {
                ORIGINAL.store(
                    SetWindowLongPtrW(hwnd, GWLP_WNDPROC, ours),
                    Ordering::Relaxed,
                );
            }
        }
        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 1,
            cyBottomHeight: 0,
        };
        let extend = unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) };
        let corner = set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32);
        let border = set(hwnd, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
        // 延伸進工作區的那 1px 框萬一透出來，也是面板的顏色。
        let caption = set(hwnd, DWMWA_CAPTION_COLOR, colorref(bg));
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        println!(
            "quick panel frame size={}x{} extend=0x{extend:08X} corner=0x{corner:08X} border=0x{border:08X} caption=0x{caption:08X}",
            size.0, size.1
        );
        *last = Some(Applied { bg, size });
    }
}

/// 面板每次叫出來時要它整個重畫。面板由系統匣執行緒直接顯示、隱藏（winit 與 eframe 不知情），
/// debug 版 `--bench quick` 量到：某一輪收起後再顯示，eframe 的 `request_redraw` 再也等不到 `WM_PAINT`，面板一格都不再畫；
/// 把視窗標成失效，系統一定會送 `WM_PAINT`。
#[cfg(windows)]
pub fn invalidate(title: &str) {
    imp::invalidate(title);
}

#[cfg(not(windows))]
pub fn invalidate(_title: &str) {}

/// 找到面板視窗就照 `bg`（面板底色）套外框；找不到（還沒開好）下一格再試。
#[cfg(windows)]
pub fn sync(title: &str, bg: Color32, last: &mut Option<Applied>) {
    imp::sync(title, bg, last);
}

#[cfg(not(windows))]
pub fn sync(_title: &str, _bg: Color32, _last: &mut Option<Applied>) {}
