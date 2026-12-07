//! `settings.json`：記庫放在哪。換資料夾只改這一個檔。
//! 預設位置是 `%APPDATA%\梗圖庫\settings.json`，但讀寫都吃明確的路徑，測試用暫存資料夾。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const APP_DIR: &str = "梗圖庫";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub library: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("讀寫 {}：{source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{} 的內容不對：{source}", path.display())]
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
}

/// `%APPDATA%\梗圖庫\settings.json`。
pub fn default_settings_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join(APP_DIR).join("settings.json"))
}

/// `%USERPROFILE%\Documents\梗圖庫\`（在每週備份的範圍內）。
pub fn default_library_dir() -> Option<PathBuf> {
    Some(dirs::document_dir()?.join(APP_DIR))
}

impl Settings {
    /// 檔案不存在回 `None`（第一次用）；存在但壞了是錯誤，不默默換成預設值。
    pub fn load(path: &Path) -> Result<Option<Settings>, SettingsError> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(SettingsError::Io {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|source| SettingsError::Json {
                path: path.to_path_buf(),
                source,
            })
    }

    /// 先寫 `.part` 再改名：寫到一半當掉不會留下半個檔。
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        let io = |source| SettingsError::Io {
            path: path.to_path_buf(),
            source,
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|source| SettingsError::Json {
            path: path.to_path_buf(),
            source,
        })?;
        let mut part = path.as_os_str().to_owned();
        part.push(".part");
        std::fs::write(&part, json).map_err(io)?;
        std::fs::rename(&part, path).map_err(io)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_none_and_saved_settings_load_back() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("梗圖庫").join("settings.json");
        assert_eq!(Settings::load(&path).unwrap(), None);
        let s = Settings {
            library: PathBuf::from(r"D:\圖\梗圖庫"),
        };
        s.save(&path).unwrap();
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), Some(s));
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(
            names,
            vec![std::ffi::OsString::from("settings.json")],
            "不留 .part"
        );
    }

    #[test]
    fn broken_file_is_an_error_not_a_silent_default() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert!(matches!(
            Settings::load(&path),
            Err(SettingsError::Json { .. })
        ));
    }
}
