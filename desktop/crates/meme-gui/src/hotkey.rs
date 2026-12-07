//! 全域快捷鍵的組合：設定檔裡的字串（`Ctrl+Alt+M`）、畫面上顯示的樣子（`Ctrl + Alt + M`）、
//! 設定頁按下的鍵（egui）、`RegisterHotKey` 要的修飾鍵旗標與虛擬鍵碼，四種樣子在這裡互轉。
//!
//! 一定要有 Ctrl、Alt 或 Win 其中之一：只用 Shift 或不加修飾鍵的組合會吃掉打字。

use std::fmt;

use eframe::egui;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

/// 能當快捷鍵主鍵的鍵：英文字母、數字、F1–F24、空白。值是 Windows 的虛擬鍵碼。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key(u32);

impl Key {
    pub fn vk(self) -> u32 {
        self.0
    }

    fn from_name(name: &str) -> Option<Key> {
        let upper = name.to_ascii_uppercase();
        let b = upper.as_bytes();
        match b {
            [c @ (b'A'..=b'Z' | b'0'..=b'9')] => Some(Key(u32::from(*c))),
            [b'F', rest @ ..] if !rest.is_empty() => {
                let n: u32 = std::str::from_utf8(rest).ok()?.parse().ok()?;
                (1..=24).contains(&n).then_some(Key(0x70 + n - 1))
            }
            _ if upper == "SPACE" => Some(Key(0x20)),
            _ => None,
        }
    }

    fn name(self) -> String {
        match self.0 {
            0x20 => "Space".into(),
            v @ 0x70..=0x87 => format!("F{}", v - 0x70 + 1),
            v => char::from_u32(v).map(String::from).unwrap_or_default(),
        }
    }

    fn from_egui(key: egui::Key) -> Option<Key> {
        let name = key.name();
        Key::from_name(name).or_else(|| (key == egui::Key::Space).then_some(Key(0x20)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub mods: Mods,
    pub key: Key,
}

impl Default for Hotkey {
    /// `Ctrl+Alt+M`：PLAN M4 定案（`Ctrl+Shift+V` 是 Chrome、Discord 的「貼上純文字」）。
    fn default() -> Hotkey {
        Hotkey {
            mods: Mods {
                ctrl: true,
                alt: true,
                ..Mods::default()
            },
            key: Key(u32::from(b'M')),
        }
    }
}

const MOD_ALT: u32 = 0x1;
const MOD_CONTROL: u32 = 0x2;
const MOD_SHIFT: u32 = 0x4;
const MOD_WIN: u32 = 0x8;
/// 按住不放時不要一直重複觸發。
const MOD_NOREPEAT: u32 = 0x4000;

impl Hotkey {
    /// 設定檔的寫法，例如 `Ctrl+Alt+M`、`Win+Alt+V`、`Ctrl+Shift+F9`（大小寫、空白都不拘）。
    pub fn parse(s: &str) -> Result<Hotkey, String> {
        let mut mods = Mods::default();
        let mut key = None;
        for part in s.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => mods.ctrl = true,
                "alt" => mods.alt = true,
                "shift" => mods.shift = true,
                "win" | "windows" | "super" => mods.win = true,
                _ => {
                    if key.is_some() {
                        return Err(format!("「{s}」有兩個主鍵"));
                    }
                    key = Some(Key::from_name(part).ok_or_else(|| {
                        format!("「{part}」不能當快捷鍵（只能用英文字母、數字、F1–F24、Space）")
                    })?);
                }
            }
        }
        let key = key.ok_or_else(|| format!("「{s}」少了主鍵"))?;
        Hotkey::new(mods, key)
    }

    fn new(mods: Mods, key: Key) -> Result<Hotkey, String> {
        if !(mods.ctrl || mods.alt || mods.win) {
            return Err("快捷鍵要有 Ctrl、Alt 或 Win，不然會吃掉打字".into());
        }
        Ok(Hotkey { mods, key })
    }

    /// 設定頁「按下新的組合」收到的一個按鍵；只按修飾鍵、或這個鍵不能當主鍵時回 `None`。
    pub fn from_egui(key: egui::Key, m: egui::Modifiers) -> Option<Result<Hotkey, String>> {
        let key = Key::from_egui(key)?;
        let mods = Mods {
            ctrl: m.ctrl,
            alt: m.alt,
            shift: m.shift,
            win: false,
        };
        Some(Hotkey::new(mods, key))
    }

    /// `RegisterHotKey` 的 `fsModifiers` 與 `vk`。
    pub fn win32(self) -> (u32, u32) {
        let m = self.mods;
        let flags = [
            (m.alt, MOD_ALT),
            (m.ctrl, MOD_CONTROL),
            (m.shift, MOD_SHIFT),
            (m.win, MOD_WIN),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .fold(MOD_NOREPEAT, |acc, (_, f)| acc | f);
        (flags, self.key.vk())
    }

    fn parts(self) -> Vec<String> {
        let m = self.mods;
        let mut v: Vec<String> = [
            (m.ctrl, "Ctrl"),
            (m.win, "Win"),
            (m.alt, "Alt"),
            (m.shift, "Shift"),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, n)| (*n).to_string())
        .collect();
        v.push(self.key.name());
        v
    }

    /// 畫面上的樣子：`Ctrl + Alt + M`。
    pub fn spaced(self) -> String {
        self.parts().join(" + ")
    }
}

/// 設定檔的樣子：`Ctrl+Alt+M`（系統匣選單也用這個）。
impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.parts().join("+"))
    }
}

impl serde::Serialize for Hotkey {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> serde::Deserialize<'de> for Hotkey {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Hotkey, D::Error> {
        let s = String::deserialize(d)?;
        Hotkey::parse(&s).map_err(serde::de::Error::custom)
    }
}

/// 快捷鍵現在的狀態，設定頁與通知照它說話。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// 還沒試著註冊（截圖、量測不搶使用者的按鍵）。
    Off,
    Registered(Hotkey),
    /// 別的常駐程式已經註冊了同一組。
    Taken(Hotkey),
    Failed(Hotkey, String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_ctrl_alt_m_and_reads_back_from_its_own_text() {
        let k = Hotkey::default();
        assert_eq!(k.to_string(), "Ctrl+Alt+M");
        assert_eq!(k.spaced(), "Ctrl + Alt + M");
        assert_eq!(Hotkey::parse("Ctrl+Alt+M"), Ok(k));
        assert_eq!(Hotkey::parse(" ctrl + ALT + m "), Ok(k));
        assert_eq!(k.win32(), (0x4000 | 0x2 | 0x1, 0x4D));
    }

    #[test]
    fn function_keys_space_digits_and_win_parse() {
        let f9 = Hotkey::parse("Ctrl+Shift+F9").unwrap();
        assert_eq!(f9.win32(), (0x4000 | 0x2 | 0x4, 0x78));
        assert_eq!(f9.to_string(), "Ctrl+Shift+F9");
        let f24 = Hotkey::parse("Alt+F24").unwrap();
        assert_eq!(f24.win32().1, 0x87);
        assert_eq!(
            Hotkey::parse("Win+Alt+V").unwrap().win32().0,
            0x4000 | 0x8 | 0x1
        );
        assert_eq!(
            Hotkey::parse("Win+Alt+V").unwrap().spaced(),
            "Win + Alt + V"
        );
        assert_eq!(Hotkey::parse("Ctrl+Space").unwrap().win32().1, 0x20);
        assert_eq!(Hotkey::parse("Alt+1").unwrap().win32().1, 0x31);
    }

    #[test]
    fn combos_that_would_eat_typing_or_make_no_sense_are_refused() {
        for bad in [
            "M",
            "Shift+M",
            "Ctrl+Alt",
            "Ctrl+M+N",
            "Ctrl+F25",
            "Ctrl+F0",
            "Ctrl+Enter",
            "",
        ] {
            assert!(Hotkey::parse(bad).is_err(), "{bad} 應該不能用");
        }
    }

    #[test]
    fn pressed_keys_become_combos() {
        let ctrl_alt = egui::Modifiers {
            ctrl: true,
            alt: true,
            ..Default::default()
        };
        assert_eq!(
            Hotkey::from_egui(egui::Key::B, ctrl_alt),
            Some(Ok(Hotkey::parse("Ctrl+Alt+B").unwrap()))
        );
        assert_eq!(
            Hotkey::from_egui(egui::Key::F12, ctrl_alt),
            Some(Ok(Hotkey::parse("Ctrl+Alt+F12").unwrap()))
        );
        assert!(matches!(
            Hotkey::from_egui(egui::Key::B, egui::Modifiers::SHIFT),
            Some(Err(_))
        ));
        assert_eq!(Hotkey::from_egui(egui::Key::Escape, ctrl_alt), None);
    }

    #[test]
    fn config_text_round_trips_and_garbage_is_an_error() {
        let k = Hotkey::parse("Ctrl+Alt+B").unwrap();
        let json = serde_json::to_string(&k).unwrap();
        assert_eq!(json, "\"Ctrl+Alt+B\"");
        assert_eq!(serde_json::from_str::<Hotkey>(&json).unwrap(), k);
        assert!(serde_json::from_str::<Hotkey>("\"Shift+B\"").is_err());
    }
}
