//! 使用者偏好設定（user_settings.json）相容讀寫與原子儲存。

use std::path::{Path, PathBuf};

use msm_core::{CoreError, CoreResult};
use msm_domain::ServerDefaults;
use serde::{Deserialize, Serialize};

use crate::fs::SafeFileSystem;

/// 主視窗位置與尺寸設定。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MainWindowSettings {
    #[serde(default = "default_window_width", alias = "Width")]
    pub width: i32,
    #[serde(default = "default_window_height", alias = "Height")]
    pub height: i32,
    #[serde(default, alias = "X")]
    pub x: Option<i32>,
    #[serde(default, alias = "Y")]
    pub y: Option<i32>,
    #[serde(
        default,
        alias = "Maximized",
        alias = "IsMaximized",
        alias = "is_maximized"
    )]
    pub maximized: bool,
}

impl Default for MainWindowSettings {
    fn default() -> Self {
        Self {
            width: default_window_width(),
            height: default_window_height(),
            x: None,
            y: None,
            maximized: false,
        }
    }
}

/// 視窗與外觀偏好。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowPreferences {
    #[serde(default, alias = "MainWindow", alias = "mainWindow")]
    pub main_window: MainWindowSettings,
    #[serde(
        default = "default_theme_mode",
        alias = "ThemeMode",
        alias = "themeMode",
        alias = "theme"
    )]
    pub theme_mode: String,
    #[serde(
        default,
        alias = "CustomAccentColor",
        alias = "customAccentColor",
        alias = "accent_color"
    )]
    pub custom_accent_color: Option<String>,
    #[serde(default, alias = "UiScale", alias = "uiScale")]
    pub ui_scale: Option<u32>,
}

impl Default for WindowPreferences {
    fn default() -> Self {
        Self {
            main_window: MainWindowSettings::default(),
            theme_mode: default_theme_mode(),
            custom_accent_color: None,
            ui_scale: None,
        }
    }
}

/// 使用者設定檔結構（欄位名稱完全維持 snake_case 相容格式）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserSettings {
    #[serde(default, alias = "ServersRoot", alias = "serversRoot")]
    pub servers_root: String,
    #[serde(
        default = "default_true",
        alias = "AutoUpdateEnabled",
        alias = "autoUpdateEnabled"
    )]
    pub auto_update_enabled: bool,
    #[serde(default, alias = "WindowPreferences", alias = "windowPreferences")]
    pub window_preferences: WindowPreferences,
    #[serde(
        default,
        alias = "AutoBackupBeforeStart",
        alias = "autoBackupBeforeStart"
    )]
    pub auto_backup_before_start: bool,
    #[serde(
        default = "default_backup_retention",
        alias = "BackupRetentionCount",
        alias = "backupRetentionCount"
    )]
    pub backup_retention_count: u32,
    #[serde(
        default = "default_sound_effects",
        alias = "SoundEffectsEnabled",
        alias = "soundEffectsEnabled"
    )]
    pub sound_effects_enabled: Option<bool>,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            servers_root: String::new(),
            auto_update_enabled: true,
            window_preferences: WindowPreferences::default(),
            auto_backup_before_start: false,
            backup_retention_count: ServerDefaults::DEFAULT_BACKUP_RETENTION_COUNT,
            sound_effects_enabled: Some(true),
        }
    }
}

static LAST_SETTINGS_LOAD_WARNING: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// 取出最近一次讀取 `user_settings.json` 損毀復原的警告訊息（供 UI 顯示通知）。
pub fn take_settings_load_warning() -> Option<String> {
    LAST_SETTINGS_LOAD_WARNING
        .lock()
        .ok()
        .and_then(|mut g| g.take())
}

/// user_settings.json 讀寫管理器（原子寫入，損毀時先另存 .bad）。
pub struct SettingsManager {
    file_path: PathBuf,
}

impl SettingsManager {
    pub const FILE_NAME: &'static str = "user_settings.json";

    pub fn new(user_data_dir: &Path) -> Self {
        Self {
            file_path: user_data_dir.join(Self::FILE_NAME),
        }
    }

    pub fn file_path(&self) -> &Path {
        &self.file_path
    }

    /// 讀取設定；檔案不存在回傳預設值，JSON 損毀時另存 .bad 備份後回傳預設值。
    /// 若遇短暫共用違規（例如重新啟動瞬間 os error 32）則有界退避重試。
    pub fn load(&self) -> CoreResult<UserSettings> {
        if !self.file_path.exists() {
            return Ok(UserSettings::default());
        }
        let mut last_err = None;
        let mut raw = None;
        for attempt in 0..8u64 {
            match SafeFileSystem::read_bytes_bounded(&self.file_path, 1024 * 1024) {
                Ok(bytes) => {
                    raw = Some(bytes);
                    break;
                }
                Err(err) => {
                    let msg = err.to_string();
                    let is_sharing = msg.contains("os error 32") || msg.contains("另一個程序使用");
                    if !is_sharing || attempt == 7 {
                        last_err = Some(err);
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50 + attempt * 20));
                }
            }
        }
        let raw = match raw {
            Some(bytes) => bytes,
            None => {
                return Err(
                    last_err.unwrap_or_else(|| CoreError::io("讀取 user_settings.json 失敗"))
                );
            }
        };
        let content = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw);
        match serde_json::from_slice::<UserSettings>(content) {
            Ok(mut settings) => {
                settings.backup_retention_count = settings.backup_retention_count.clamp(
                    ServerDefaults::MIN_BACKUP_RETENTION_COUNT,
                    ServerDefaults::MAX_BACKUP_RETENTION_COUNT,
                );
                Ok(settings)
            }
            Err(err) => {
                crate::logging::AppLogger::error_with_detail(
                    "settings",
                    format!(
                        "user_settings.json 格式損毀，已退回預設設定 ({})",
                        self.file_path.display()
                    ),
                    &err,
                );
                let backup_note = match SafeFileSystem::preserve_corrupt_file(&self.file_path) {
                    Ok(bad_path) => {
                        format!("原檔已備份至 {}", bad_path.display())
                    }
                    Err(preserve_err) => {
                        crate::logging::AppLogger::error_with_detail(
                            "settings",
                            "備份損毀的 user_settings.json 為 .bad 失敗",
                            &preserve_err,
                        );
                        format!("且備份 .bad 失敗：{preserve_err}")
                    }
                };
                if let Ok(mut guard) = LAST_SETTINGS_LOAD_WARNING.lock() {
                    *guard = Some(format!(
                        "user_settings.json 損毀無法解析，已重設為預設設定（{backup_note}）。"
                    ));
                }
                Ok(UserSettings::default())
            }
        }
    }

    /// 原子寫入設定檔（UTF-8 無 BOM，美化縮排）。
    pub fn save(&self, settings: &UserSettings) -> CoreResult<()> {
        let json = serde_json::to_vec_pretty(settings)
            .map_err(|e| CoreError::config(format!("序列化使用者設定失敗：{e}")))?;
        SafeFileSystem::write_atomic(&self.file_path, &json)
    }
}

/// 正規化精確的伺服器根目錄路徑（去除前後空白、解析為絕對路徑並移除結尾分隔符）。
pub fn normalize_exact_servers_root_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return PathBuf::new();
    }
    let normalized = trimmed.replace('/', "\\");
    let candidate = Path::new(&normalized);
    let abs = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(candidate)
    } else {
        candidate.to_path_buf()
    };
    let s = abs.to_string_lossy();
    let trimmed_end = s.trim_end_matches('\\');
    if trimmed_end.is_empty() {
        abs
    } else if trimmed_end.len() == 2 && trimmed_end.as_bytes()[1] == b':' {
        // 磁碟根目錄例如 "D:" 需保留結尾反斜線，避免成為相對路徑
        PathBuf::from(format!("{trimmed_end}\\"))
    } else {
        PathBuf::from(trimmed_end)
    }
}

/// 正規化伺服器存放主目錄（比照既有行為：若結尾資料夾名稱不是 servers，自動補上 servers 子資料夾）。
pub fn normalize_servers_root_path(raw: &str) -> PathBuf {
    let exact = normalize_exact_servers_root_path(raw);
    if exact.as_os_str().is_empty() {
        return exact;
    }
    let is_already_servers = exact
        .file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("servers"));
    if is_already_servers {
        exact
    } else {
        exact.join("servers")
    }
}

const fn default_window_width() -> i32 {
    1350
}

const fn default_window_height() -> i32 {
    820
}

fn default_theme_mode() -> String {
    "system".to_owned()
}

const fn default_true() -> bool {
    true
}

const fn default_sound_effects() -> Option<bool> {
    Some(true)
}

const fn default_backup_retention() -> u32 {
    ServerDefaults::DEFAULT_BACKUP_RETENTION_COUNT
}
