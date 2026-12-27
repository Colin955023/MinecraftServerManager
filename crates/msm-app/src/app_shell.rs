//! 主視窗外殼狀態管理、設定持久化與導覽頁面定義。

use std::path::{Path, PathBuf};

use msm_core::{CoreResult, RunningServerRegistryPort};
use msm_domain::ServerDefaults;
use msm_infra::{
    RunningServerRegistry, SafeFileSystem, ServerRegistryStore, SettingsManager, UserSettings,
};

use crate::theme::{RgbColor, ThemeMode};

/// Windows 單一執行個體 Named Mutex 名稱。
pub const SINGLE_INSTANCE_MUTEX_NAME: &str = "Local\\MinecraftServerManager_SingleInstance_Mutex";

/// 關閉視窗請求的決策結果（供主視窗標題列關閉與系統 `WM_CLOSE` 共用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseRequestDecision {
    AllowClose,
    BlockShutdownInFlight,
    BlockInitVerification,
    PromptTrialClose,
    PromptRunningServers,
}

/// 依據目前關窗與背景狀態決定應直接放行關閉、阻擋或顯示確認對話框。
///
/// 當使用者已完成停服／試用清理／重啟確認並由程式主動發送 `WM_CLOSE` 時，
/// 必須傳入 `close_confirmed = true`，避免 `on_close_requested` 再次進入確認迴圈。
pub fn decide_close_request(
    close_confirmed: bool,
    shutdown_in_flight: bool,
    has_active_init_verification: bool,
    is_trial_mode: bool,
    has_running_servers: bool,
) -> CloseRequestDecision {
    if close_confirmed {
        return CloseRequestDecision::AllowClose;
    }
    if shutdown_in_flight {
        return CloseRequestDecision::BlockShutdownInFlight;
    }
    if has_active_init_verification {
        return CloseRequestDecision::BlockInitVerification;
    }
    if is_trial_mode {
        return CloseRequestDecision::PromptTrialClose;
    }
    if has_running_servers {
        return CloseRequestDecision::PromptRunningServers;
    }
    CloseRequestDecision::AllowClose
}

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
    trial_dir: Option<PathBuf>,
    official_dir_to_clean: Option<PathBuf>,
}

impl AppShellState {
    /// 初始化外殼狀態：確保資料目錄存在、載入偏好設定並判斷是否需初次設定伺服器根目錄。
    pub fn bootstrap(user_data_dir: &Path) -> CoreResult<Self> {
        let resolved_dir = SafeFileSystem::resolve_stable_directory(user_data_dir, true)?;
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
            trial_dir: None,
            official_dir_to_clean: None,
        };
        if !needs_initial_setup {
            state.refresh_counts();
        }
        Ok(state)
    }

    pub fn needs_initial_setup(&self) -> bool {
        self.needs_initial_setup
    }

    pub fn is_trial_mode(&self) -> bool {
        self.trial_dir.is_some()
    }

    /// 進入隔離試用模式：設定、快取、日誌與伺服器全數放進唯一隨機命名的 `%TEMP%\MinecraftServerManager-Trial-<pid>-<nonce>`。
    /// 若原本的正式資料夾僅含空預設設定且無任何使用者伺服器資料，關閉並選擇清除時可一併清理。
    pub fn enter_trial_mode(&mut self) -> CoreResult<PathBuf> {
        let orig_dir = self.user_data_dir.clone();
        let can_clean_official = is_empty_fresh_official_dir(&orig_dir);
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let trial_root = std::env::temp_dir().join(format!(
            "MinecraftServerManager-Trial-{}-{nonce:x}",
            std::process::id()
        ));
        std::fs::create_dir(&trial_root).map_err(|e| {
            msm_core::CoreError::io(format!(
                "建立試用臨時目錄失敗 ({})：{e}",
                trial_root.display()
            ))
        })?;
        let resolved_trial = SafeFileSystem::resolve_stable_directory(&trial_root, true)?;
        let servers_root =
            SafeFileSystem::resolve_stable_directory(&resolved_trial.join("servers"), true)?;

        let settings_manager = SettingsManager::new(&resolved_trial);
        let settings = UserSettings {
            servers_root: servers_root.to_string_lossy().into_owned(),
            ..UserSettings::default()
        };
        settings_manager.save(&settings)?;

        self.user_data_dir = resolved_trial;
        self.settings_manager = settings_manager;
        self.settings = settings;
        self.needs_initial_setup = false;
        self.trial_dir = Some(self.user_data_dir.clone());
        self.official_dir_to_clean = if can_clean_official {
            Some(orig_dir)
        } else {
            None
        };
        self.refresh_counts();
        Ok(servers_root)
    }

    /// 取得試用模式清理目標路徑（供背景執行緒清理，避免阻塞 UI 執行緒）。
    pub fn trial_cleanup_targets(&self) -> (Option<PathBuf>, Option<PathBuf>) {
        (self.trial_dir.clone(), self.official_dir_to_clean.clone())
    }

    pub fn default_servers_root(&self) -> PathBuf {
        self.user_data_dir.join("servers")
    }

    /// 完成初次啟動伺服器存放路徑設定並寫入 user_settings.json（若非 servers 結尾，自動補上 servers 子資料夾）。
    pub fn complete_initial_setup(&mut self, chosen_root: &Path) -> CoreResult<PathBuf> {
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

    /// 更新並原子儲存強調色（傳入 None 或空字串還原系統預設藍）。
    pub fn set_accent_color(&mut self, hex: Option<&str>) -> CoreResult<Option<String>> {
        let normalized = match hex.map(str::trim).filter(|s| !s.is_empty()) {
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

/// 判斷正式資料夾是否僅含剛啟動時建立的空設定／日誌／快取（無使用者伺服器紀錄）。
/// 清理試用模式臨時目錄與空的正式初始目錄（可於背景執行緒呼叫）。
pub fn cleanup_trial_dirs(
    trial_dir: Option<&std::path::Path>,
    official_dir_to_clean: Option<&std::path::Path>,
) {
    // 先釋放全域日誌檔案控制代碼，否則 Windows 上會因檔案被鎖住導致 remove_dir_all 失敗。
    msm_infra::AppLogger::close_global_for_cleanup();
    if let Some(trial) = trial_dir
        && trial.exists()
        && !msm_win32::fs_handle::is_reparse_point(trial).unwrap_or(true)
        && let Err(err) = std::fs::remove_dir_all(trial)
    {
        eprintln!("清理試用模式暫存目錄失敗 ({})：{err}", trial.display());
    }
    if let Some(official) = official_dir_to_clean
        && is_empty_fresh_official_dir(official)
        && !msm_win32::fs_handle::is_reparse_point(official).unwrap_or(true)
        && let Err(err) = std::fs::remove_dir_all(official)
    {
        eprintln!("清理空的正式初始目錄失敗 ({})：{err}", official.display());
    }
}

fn is_empty_fresh_official_dir(dir: &std::path::Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry_res in entries {
        let Ok(entry) = entry_res else {
            return false;
        };
        let name = entry.file_name();
        let lower = name.to_string_lossy().to_ascii_lowercase();
        let allowed = matches!(
            lower.as_str(),
            "user_settings.json" | "logs" | "cache" | "session.marker"
        );
        if !allowed {
            return false;
        }
    }
    let settings_path = dir.join("user_settings.json");
    if settings_path.is_file() {
        let Ok(loaded) = SettingsManager::new(dir).load() else {
            return false;
        };
        if !loaded.servers_root.trim().is_empty() {
            return false;
        }
    }
    true
}
