use std::path::{Path, PathBuf};

use msm_core::{CoreError, CoreResult};
use msm_domain::ServerDefaults;
use serde::{Deserialize, Serialize};

use crate::fs::SafeFileSystem;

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
    #[serde(default, alias = "BackupRetentionDays", alias = "backupRetentionDays")]
    pub backup_retention_days: u32,
    #[serde(default = "default_language", alias = "Language", alias = "language")]
    pub language: String,
    #[serde(
        default = "default_sound_effects",
        alias = "SoundEffectsEnabled",
        alias = "soundEffectsEnabled"
    )]
    pub sound_effects_enabled: Option<bool>,
}

fn default_language() -> String {
    "system".to_owned()
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            servers_root: String::new(),
            auto_update_enabled: true,
            window_preferences: WindowPreferences::default(),
            auto_backup_before_start: false,
            backup_retention_count: ServerDefaults::DEFAULT_BACKUP_RETENTION_COUNT,
            backup_retention_days: 0,
            language: default_language(),
            sound_effects_enabled: Some(true),
        }
    }
}

static LAST_SETTINGS_LOAD_WARNING: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn take_settings_load_warning() -> Option<String> {
    LAST_SETTINGS_LOAD_WARNING
        .lock()
        .ok()
        .and_then(|mut g| g.take())
}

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
                    let is_sharing = msg.contains("os error 32");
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
                    last_err.unwrap_or_else(|| CoreError::io("Failed to read user_settings.json"))
                );
            }
        };
        let content = SafeFileSystem::strip_utf8_bom(&raw);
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
                        "user_settings.json is corrupt; falling back to defaults ({})",
                        self.file_path.display()
                    ),
                    &err,
                );
                let backup_note = match SafeFileSystem::preserve_corrupt_file(&self.file_path) {
                    Ok(bad_path) => {
                        format!("original file backed up to {}", bad_path.display())
                    }
                    Err(preserve_err) => {
                        crate::logging::AppLogger::error_with_detail(
                            "settings",
                            "Failed to back up corrupt user_settings.json to .bad",
                            &preserve_err,
                        );
                        format!("backing up to .bad also failed: {preserve_err}")
                    }
                };
                if let Ok(mut guard) = LAST_SETTINGS_LOAD_WARNING.lock() {
                    *guard = Some(format!(
                        "user_settings.json is corrupt and was reset to defaults ({backup_note})."
                    ));
                }
                Ok(UserSettings::default())
            }
        }
    }

    pub fn save(&self, settings: &UserSettings) -> CoreResult<()> {
        let json = serde_json::to_vec_pretty(settings)
            .map_err(|e| CoreError::config(format!("Failed to serialize user settings: {e}")))?;
        SafeFileSystem::write_atomic(&self.file_path, &json)
    }
}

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
        PathBuf::from(format!("{trimmed_end}\\"))
    } else {
        PathBuf::from(trimmed_end)
    }
}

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
