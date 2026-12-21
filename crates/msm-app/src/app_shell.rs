//! 主視窗外殼狀態管理、設定持久化與導覽頁面定義。

use std::path::PathBuf;

use msm_core::{CoreResult, RunningServerRegistryPort};
use msm_domain::ServerDefaults;
use msm_infra::{
    RunningServerRegistry, SafeFileSystem, ServerRegistryStore, SettingsManager, UserSettings,
};

use crate::theme::{RgbColor, ThemeMode};

/// Windows 單一執行個體 Named Mutex 名稱。
pub const SINGLE_INSTANCE_MUTEX_NAME: &str = "Local\\MinecraftServerManager_SingleInstance_Mutex";

/// 主視窗導覽頁面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavPage {
    Create,
    Manage,
    Mods,
    AboutPreferences,
    Import,
    Monitor,
    Java,
}

impl NavPage {
    pub const fn as_index(self) -> i32 {
        match self {
            Self::Create => 0,
            Self::Manage => 1,
            Self::Mods => 2,
            Self::AboutPreferences => 3,
            Self::Import => 4,
            Self::Monitor => 5,
            Self::Java => 6,
        }
    }

    pub const fn from_index(index: i32) -> Self {
        match index {
            0 => Self::Create,
            1 => Self::Manage,
            2 => Self::Mods,
            3 => Self::AboutPreferences,
            4 => Self::Import,
            5 => Self::Monitor,
            6 => Self::Java,
            _ => Self::Manage,
        }
    }

    pub const fn display_title(self) -> &'static str {
        match self {
            Self::Create => "建立伺服器",
            Self::Manage => "管理伺服器",
            Self::Mods => "模組管理",
            Self::AboutPreferences => "關於與設定",
            Self::Import => "匯入伺服器",
            Self::Monitor => "伺服器監控",
            Self::Java => "Java 管理",
        }
    }
}

/// 右上角通知嚴重等級。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastSeverity {
    Info,
    Success,
    Warning,
    Error,
}

impl ToastSeverity {
    pub const fn as_index(self) -> i32 {
        match self {
            Self::Info => 0,
            Self::Success => 1,
            Self::Warning => 2,
            Self::Error => 3,
        }
    }
}

/// 主視窗核心狀態容器，負責串接設定檔、伺服器清單與行程登記。
pub struct AppShellState {
    user_data_dir: PathBuf,
    settings_manager: SettingsManager,
    settings: UserSettings,
    server_count: usize,
    running_count: usize,
    active_page: NavPage,
    needs_initial_setup: bool,
}

impl AppShellState {
    /// 初始化外殼狀態：確保資料目錄存在、載入偏好設定並判斷是否需初次設定伺服器根目錄。
    pub fn bootstrap(user_data_dir: PathBuf) -> CoreResult<Self> {
        let resolved_dir = SafeFileSystem::resolve_stable_directory(&user_data_dir, true)?;
        let settings_manager = SettingsManager::new(&resolved_dir);
        let settings = settings_manager.load()?;
        let needs_initial_setup = settings.servers_root.trim().is_empty();

        let mut state = Self {
            user_data_dir: resolved_dir,
            settings_manager,
            settings,
            server_count: 0,
            running_count: 0,
            active_page: NavPage::Create,
            needs_initial_setup,
        };
        if !needs_initial_setup {
            state.refresh_counts();
        }
        Ok(state)
    }

    pub fn needs_initial_setup(&self) -> bool {
        self.needs_initial_setup
    }

    pub fn default_servers_root(&self) -> PathBuf {
        self.user_data_dir.join("servers")
    }

    /// 完成初次啟動伺服器存放路徑設定並寫入 user_settings.json（若非 servers 結尾，自動補上 servers 子資料夾）。
    pub fn complete_initial_setup(&mut self, chosen_root: PathBuf) -> CoreResult<PathBuf> {
        let raw = chosen_root.to_string_lossy();
        let trimmed = raw.trim();
        let target = if trimmed.is_empty() {
            self.default_servers_root()
        } else {
            msm_infra::normalize_servers_root_path(trimmed)
        };
        let resolved = SafeFileSystem::resolve_stable_directory(&target, true)?;
        self.settings.servers_root = resolved.to_string_lossy().into_owned();
        self.settings_manager.save(&self.settings)?;
        self.needs_initial_setup = false;
        self.refresh_counts();
        Ok(resolved)
    }

    /// 儲存主視窗尺寸（邏輯 DIP）、位置（實體像素）與最大化狀態。
    pub fn set_main_window_settings(
        &mut self,
        width_dip: i32,
        height_dip: i32,
        x: i32,
        y: i32,
        maximized: bool,
    ) -> CoreResult<()> {
        let mw = &mut self.settings.window_preferences.main_window;
        mw.width = width_dip.max(900);
        mw.height = height_dip.max(600);
        mw.x = Some(x);
        mw.y = Some(y);
        mw.maximized = maximized;
        self.settings_manager.save(&self.settings)
    }

    pub fn user_data_dir(&self) -> &PathBuf {
        &self.user_data_dir
    }

    pub fn settings(&self) -> &UserSettings {
        &self.settings
    }

    pub fn servers_root_path(&self) -> PathBuf {
        PathBuf::from(&self.settings.servers_root)
    }

    pub fn server_count(&self) -> usize {
        self.server_count
    }

    pub fn running_count(&self) -> usize {
        self.running_count
    }

    pub fn active_page(&self) -> NavPage {
        self.active_page
    }

    pub fn set_active_page(&mut self, page: NavPage) {
        self.active_page = page;
    }

    pub fn sound_effects_enabled(&self) -> bool {
        self.settings.sound_effects_enabled.unwrap_or(true)
    }

    pub fn set_cached_counts(&mut self, server_count: usize, running_count: usize) {
        self.server_count = server_count;
        self.running_count = running_count;
    }

    /// 重新讀取伺服器清單與執行中行程登記數量（讀取失敗時記錄警告，不阻斷介面啟動）。
    pub fn refresh_counts(&mut self) {
        if self.settings.servers_root.trim().is_empty() {
            self.server_count = 0;
        } else {
            let root = self.servers_root_path();
            let store = ServerRegistryStore::new(&root);
            match store.snapshot() {
                Ok(map) => self.server_count = map.len(),
                Err(err) => {
                    msm_infra::AppLogger::warn("shell", format!("讀取伺服器清單失敗：{err}"));
                    self.server_count = 0;
                }
            }
        }

        let running = RunningServerRegistry::with_win32(&self.user_data_dir);
        match running.find_orphans() {
            Ok(items) => self.running_count = items.len(),
            Err(err) => {
                msm_infra::AppLogger::warn("shell", format!("讀取執行中登記失敗：{err}"));
                self.running_count = 0;
            }
        }
    }

    /// 更新並原子儲存主題模式（system / dark / light）。
    pub fn set_theme_mode(&mut self, mode: ThemeMode) -> CoreResult<()> {
        self.settings.window_preferences.theme_mode = mode.as_setting_str().to_owned();
        self.settings_manager.save(&self.settings)
    }

    /// 取得介面縮放倍率百分比（`None` 代表跟隨系統）。
    pub fn ui_scale(&self) -> Option<u32> {
        self.settings.window_preferences.ui_scale
    }

    /// 更新並原子儲存介面縮放倍率百分比（`None` 代表跟隨系統）。
    pub fn set_ui_scale(&mut self, percent: Option<u32>) -> CoreResult<()> {
        let normalized = match percent {
            Some(90 | 100 | 110 | 125 | 150) => percent,
            _ => None,
        };
        self.settings.window_preferences.ui_scale = normalized;
        self.settings_manager.save(&self.settings)
    }

    /// 更新並原子儲存強調色（傳入 None 或空字串恢復系統預設藍）。
    pub fn set_accent_color(&mut self, hex: Option<String>) -> CoreResult<Option<String>> {
        let normalized = match hex.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => {
                let parsed = RgbColor::parse_hex(raw).ok_or_else(|| {
                    msm_core::CoreError::validation(format!("無效的色碼格式：{raw}"))
                })?;
                Some(parsed.to_hex())
            }
            None => None,
        };
        self.settings.window_preferences.custom_accent_color = normalized.clone();
        self.settings_manager.save(&self.settings)?;
        Ok(normalized)
    }

    /// 重新從磁碟載入設定（例如根目錄遷移後同步 servers_root）。
    pub fn reload_settings(&mut self) -> CoreResult<()> {
        let mut settings = self.settings_manager.load()?;
        if settings.servers_root.trim().is_empty() {
            settings.servers_root = self.default_servers_root().to_string_lossy().into_owned();
        }
        self.settings = settings;
        self.refresh_counts();
        Ok(())
    }

    /// 更新並原子儲存系統音效開關。
    pub fn set_sound_effects(&mut self, enabled: bool) -> CoreResult<()> {
        self.settings.sound_effects_enabled = Some(enabled);
        self.settings_manager.save(&self.settings)
    }

    /// 更新並原子儲存自動檢查更新開關。
    pub fn set_auto_update_enabled(&mut self, enabled: bool) -> CoreResult<()> {
        self.settings.auto_update_enabled = enabled;
        self.settings_manager.save(&self.settings)
    }

    /// 更新並原子儲存啟動前自動備份開關。
    pub fn set_auto_backup_before_start(&mut self, enabled: bool) -> CoreResult<()> {
        self.settings.auto_backup_before_start = enabled;
        self.settings_manager.save(&self.settings)
    }

    /// 更新並原子儲存備份保留份數（自動夾限於合法範圍）。
    pub fn set_backup_retention_count(&mut self, count: u32) -> CoreResult<u32> {
        let clamped = count.clamp(
            ServerDefaults::MIN_BACKUP_RETENTION_COUNT,
            ServerDefaults::MAX_BACKUP_RETENTION_COUNT,
        );
        self.settings.backup_retention_count = clamped;
        self.settings_manager.save(&self.settings)?;
        Ok(clamped)
    }
}
