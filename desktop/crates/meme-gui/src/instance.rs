//! 只開一個梗圖庫：具名 mutex 是「有一個在跑」的記號（安裝程式的 `AppMutex` 也看它），
//! 第二個行程找到第一個的隱藏視窗（`tray::CLASS`），把要做的事（顯示主視窗或叫出快速面板）投過去就結束。
//! 用的是一般視窗訊息，不用系統管理員權限。

use std::time::{Duration, Instant};

use crate::tray::Request;

/// 安裝程式的 `AppMutex` 用這個名字偵測程式開著（`CLAUDE.md`〈安裝程式的固定字串〉，發佈後不能改）。
pub const MUTEX_NAME: &str = "meme-gui-single-instance";
/// 第一個行程剛掛上 mutex、隱藏視窗還沒開好時，第二個行程最多等這麼久。
const FIND_FOR: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claim {
    /// 這是第一個：照常開視窗。
    First,
    /// 已經轉給開著的那一個，這個行程可以結束了。
    Forwarded,
    /// 有記號但找不到它的視窗（剛當掉、或還在開）：照常開，只是不再開第二個同步伺服器。
    Orphaned,
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW,
        RegisterWindowMessageW,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// 掛上記號；已經有一個時回 `false`。控制代碼留到行程結束由系統收回。
    fn mark_running() -> bool {
        let name = wide(MUTEX_NAME);
        // SAFETY: 名字以 0 結尾。
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            h.is_null() || GetLastError() != ERROR_ALREADY_EXISTS
        }
    }

    pub fn find(class: &str) -> Option<HWND> {
        let class = wide(class);
        let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
        (!hwnd.is_null()).then_some(hwnd)
    }

    /// 把要求投給那個視窗；先讓它有權把面板叫到前景（不然 Windows 只會讓工作列閃一下）。
    pub fn post(hwnd: HWND, request: Request) -> bool {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            AllowSetForegroundWindow(pid);
            let msg = RegisterWindowMessageW(wide(crate::tray::ACTIVATE_MESSAGE).as_ptr());
            PostMessageW(hwnd, msg, request as usize, 0) != 0
        }
    }

    pub fn claim(class: &str, request: Option<Request>) -> Claim {
        if mark_running() {
            return Claim::First;
        }
        let deadline = Instant::now() + FIND_FOR;
        loop {
            if let Some(hwnd) = find(class) {
                return match request {
                    Some(r) if !post(hwnd, r) => Claim::Orphaned,
                    _ => Claim::Forwarded,
                };
            }
            if Instant::now() >= deadline {
                return Claim::Orphaned;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// `request` 是 `None` 時（`--tray` 第二次開）只確認有一個在跑，什麼都不轉。
#[cfg(windows)]
pub fn claim(request: Option<Request>) -> Claim {
    imp::claim(crate::tray::CLASS, request)
}

#[cfg(not(windows))]
pub fn claim(_request: Option<Request>) -> Claim {
    let _ = (MUTEX_NAME, FIND_FOR, Instant::now());
    Claim::First
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;
    use crate::tray::{Event, Options, start};

    #[test]
    fn a_request_posted_to_the_running_window_arrives_as_an_event() {
        let class = format!("meme-gui-shell-instance-test-{}", std::process::id());
        let shell = start(Options {
            class: class.clone(),
            icon: false,
            panel_title: "沒有這個視窗".into(),
            offscreen: true,
            ctx: None,
            panel_viewport: None,
        })
        .unwrap();
        let hwnd = imp::find(&class).expect("找得到隱藏視窗");
        assert!(imp::post(hwnd, Request::ShowMain));
        assert!(imp::post(hwnd, Request::Quick));
        let got: Vec<Event> = (0..2)
            .map(|_| shell.events.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        assert_eq!(got[0], Event::ShowMain);
        assert!(matches!(got[1], Event::Quick { .. }));
        assert!(imp::find("meme-gui-shell-沒有這個類別").is_none());
    }
}
