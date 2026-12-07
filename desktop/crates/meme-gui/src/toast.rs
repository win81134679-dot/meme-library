//! Windows 通知（toast），來源識別是 AUMID `app.memelib`（`CLAUDE.md`〈安裝程式的固定字串〉）。
//!
//! 來源的機碼 `HKCU\Software\Classes\AppUserModelId\app.memelib` 由安裝程式寫，程式只讀不寫；
//! 沒有這個機碼（開發版、沒裝過）就回 `false`，呼叫端改用系統匣氣球，不報錯。

pub const AUMID: &str = "app.memelib";

/// 通知 XML 裡的文字要跳脫。
pub fn xml(title: &str, body: &str) -> String {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        esc(title),
        esc(body)
    )
}

/// 安裝程式（`installer\meme.iss` 的 `VerbKey`）與開發用 `tools\安裝右鍵選單.ps1` 寫的右鍵「加入梗圖庫」。
pub const VERB_KEY: &str = r"Software\Classes\SystemFileAssociations\image\shell\MemeLibAdd";

/// 只讀：這個機碼在不在（HKCU；`all_users` 時也看 HKLM）。
#[cfg(windows)]
fn key_exists(path: &str, all_users: bool) -> bool {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW,
    };
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let roots: &[HKEY] = if all_users {
        &[HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
    } else {
        &[HKEY_CURRENT_USER]
    };
    roots.iter().any(|&root| {
        let mut key: HKEY = std::ptr::null_mut();
        // SAFETY: 路徑以 0 結尾；只開來讀，打開了就關掉。
        unsafe {
            if RegOpenKeyExW(root, wide.as_ptr(), 0, KEY_READ, &mut key) != 0 {
                return false;
            }
            RegCloseKey(key);
        }
        true
    })
}

#[cfg(windows)]
pub fn registered() -> bool {
    key_exists(&format!(r"Software\Classes\AppUserModelId\{AUMID}"), false)
}

/// 設定頁「關於」：檔案總管右鍵「加入梗圖庫」有沒有裝（一般權限裝在 HKCU，`/ALLUSERS` 裝在 HKLM）。
#[cfg(windows)]
pub fn context_menu_installed() -> bool {
    key_exists(VERB_KEY, true)
}

#[cfg(not(windows))]
pub fn context_menu_installed() -> bool {
    false
}

/// 發一則通知；來源沒登記或系統不給發就回 `false`（呼叫端改用氣球）。
#[cfg(windows)]
pub fn show(title: &str, body: &str) -> bool {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::core::HSTRING;
    if !registered() {
        return false;
    }
    let shown = (|| -> windows::core::Result<()> {
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml(title, body)))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&toast)
    })();
    shown.is_ok()
}

#[cfg(not(windows))]
pub fn show(_title: &str, _body: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_escaped_into_the_toast_xml() {
        let x = xml("快捷鍵 <Ctrl+Alt+M>", "A & B \"引號\"");
        assert!(x.contains("<text>快捷鍵 &lt;Ctrl+Alt+M&gt;</text>"));
        assert!(x.contains("<text>A &amp; B &quot;引號&quot;</text>"));
        assert!(x.starts_with("<toast>") && x.ends_with("</toast>"));
    }
}
