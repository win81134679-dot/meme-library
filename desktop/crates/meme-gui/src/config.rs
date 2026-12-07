//! 只有這個視窗程式在用的偏好：主題、縮圖大小、快速面板的快捷鍵、雲端儲存桶。存在 `%APPDATA%\梗圖庫\gui.json`，
//! 跟 meme-core 的 `settings.json`（只記庫在哪）分開，命令列與同步伺服器不必認得這些欄位。

use std::path::{Path, PathBuf};

use meme_core::cloud::CloudConfig;
use serde::{Deserialize, Serialize};

pub const FILE: &str = "gui.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];

    pub fn label(self) -> &'static str {
        match self {
            ThemeChoice::System => "跟隨系統",
            ThemeChoice::Light => "淺色",
            ThemeChoice::Dark => "深色",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThumbSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl ThumbSize {
    pub const ALL: [ThumbSize; 3] = [ThumbSize::Small, ThumbSize::Medium, ThumbSize::Large];

    /// 圖牆的目標列高。中＝150，照 `DESIGN.md` 的 `wall-tile`（PLAN M3 寫 160，草圖與設計系統定稿是 150）。
    pub fn row_height(self) -> f32 {
        match self {
            ThumbSize::Small => 116.0,
            ThumbSize::Medium => 150.0,
            ThumbSize::Large => 220.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThumbSize::Small => "小",
            ThumbSize::Medium => "中",
            ThumbSize::Large => "大",
        }
    }
}

/// 回收區放幾天後自動清掉原圖（設定頁「回收區保留」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrashDays {
    Week,
    #[default]
    Month,
    Quarter,
}

impl TrashDays {
    pub const ALL: [TrashDays; 3] = [TrashDays::Week, TrashDays::Month, TrashDays::Quarter];

    pub fn days(self) -> i64 {
        match self {
            TrashDays::Week => 7,
            TrashDays::Month => 30,
            TrashDays::Quarter => 90,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TrashDays::Week => "7 天",
            TrashDays::Month => "30 天",
            TrashDays::Quarter => "90 天",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuiConfig {
    pub theme: ThemeChoice,
    pub thumb_size: ThumbSize,
    /// 叫出快速面板的全域快捷鍵（`"Ctrl+Alt+M"`）。
    pub hotkey: crate::hotkey::Hotkey,
    /// 使用者自己的 S3 相容儲存桶；`None` 是沒開雲端（預設）。
    pub cloud: Option<CloudConfig>,
    /// 按視窗的 X：縮到系統匣（預設）或真的結束。
    pub close_to_tray: bool,
    /// 複製時剪貼簿也放 `CF_HDROP`（指向一份以標題命名的副本），Discord 才貼得出會動的 GIF。
    pub attach_file: bool,
    pub trash_days: TrashDays,
    /// 上次自動檢查更新的時間；一個日曆日最多查一次（`meme_core::update::due`）。
    pub last_update_check: Option<meme_core::model::Time>,
}

impl Default for GuiConfig {
    fn default() -> GuiConfig {
        GuiConfig {
            theme: ThemeChoice::default(),
            thumb_size: ThumbSize::default(),
            hotkey: crate::hotkey::Hotkey::default(),
            cloud: None,
            close_to_tray: true,
            attach_file: true,
            trash_days: TrashDays::default(),
            last_update_check: None,
        }
    }
}

/// 設定檔放哪；`None` 是只放在記憶體（截圖、量測時不碰使用者真的設定）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigFile(Option<PathBuf>);

impl ConfigFile {
    pub fn at(dir: &Path) -> ConfigFile {
        ConfigFile(Some(dir.join(FILE)))
    }

    pub fn memory() -> ConfigFile {
        ConfigFile(None)
    }

    /// 沒有檔是預設值；壞掉的檔也回預設值，並附一句給使用者看的話（不默默蓋掉：下次存檔前它都還在）。
    pub fn load(&self) -> (GuiConfig, Option<String>) {
        let Some(path) = &self.0 else {
            return (GuiConfig::default(), None);
        };
        match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(c) => (c, None),
                Err(e) => (
                    GuiConfig::default(),
                    Some(format!("{} 看不懂（{e}），先用預設值", path.display())),
                ),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (GuiConfig::default(), None),
            Err(e) => (
                GuiConfig::default(),
                Some(format!("讀不到 {}：{e}", path.display())),
            ),
        }
    }

    pub fn save(&self, config: &GuiConfig) -> Result<(), String> {
        let Some(path) = &self.0 else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
        let mut part = path.as_os_str().to_owned();
        part.push(".part");
        std::fs::write(&part, json).map_err(|e| e.to_string())?;
        std::fs::rename(&part, path).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meme_core::cloud::{Addressing, Secret};

    #[test]
    fn saved_config_loads_back_and_missing_is_default() {
        let tmp = tempfile::tempdir().unwrap();
        let file = ConfigFile::at(&tmp.path().join("梗圖庫"));
        assert_eq!(file.load(), (GuiConfig::default(), None));
        let config = GuiConfig {
            theme: ThemeChoice::Dark,
            thumb_size: ThumbSize::Large,
            hotkey: crate::hotkey::Hotkey::parse("Ctrl+Alt+B").unwrap(),
            cloud: Some(CloudConfig {
                endpoint: "https://r2.example.com".into(),
                bucket: "memes".into(),
                region: "auto".into(),
                access_key: "AK".into(),
                secret: Secret::new("s3cr3t"),
                addressing: Addressing::Path,
            }),
            close_to_tray: false,
            attach_file: false,
            trash_days: TrashDays::Week,
            last_update_check: Some(meme_core::model::Time(1_796_572_800_000)),
        };
        file.save(&config).unwrap();
        file.save(&config).unwrap();
        assert_eq!(file.load(), (config, None));
    }

    #[test]
    fn an_old_file_without_a_hotkey_gets_ctrl_alt_m() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(FILE), r#"{"theme":"dark"}"#).unwrap();
        let (config, warning) = ConfigFile::at(tmp.path()).load();
        assert_eq!(warning, None);
        assert_eq!(config.theme, ThemeChoice::Dark);
        assert_eq!(config.hotkey.to_string(), "Ctrl+Alt+M");
        assert!(
            config.close_to_tray && config.attach_file,
            "舊檔沒有的開關照預設開著"
        );
        assert_eq!(config.trash_days.days(), 30);
    }

    #[test]
    fn a_broken_file_falls_back_and_says_so() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(FILE), "{ nope").unwrap();
        let (config, warning) = ConfigFile::at(tmp.path()).load();
        assert_eq!(config, GuiConfig::default());
        assert!(warning.is_some());
    }

    #[test]
    fn memory_config_never_touches_disk() {
        let file = ConfigFile::memory();
        file.save(&GuiConfig::default()).unwrap();
        assert_eq!(file, ConfigFile(None));
    }
}
