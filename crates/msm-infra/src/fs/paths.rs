//! 應用程式執行時標準路徑管理（完全相容既有資料目錄配置）。

use std::env;
use std::path::{Component, Path, PathBuf};

use msm_core::{CoreError, CoreResult};
use msm_domain::APP_NAME;

use crate::fs::SafeFileSystem;

/// 覆寫使用者資料目錄的環境變數名稱。
pub const USER_DATA_ENV_VAR: &str = "MSM_USER_DATA_DIR";

/// 應用程式標準目錄查詢工具。
pub struct RuntimePaths;

impl RuntimePaths {
    /// 取得使用者資料目錄；若 MSM_USER_DATA_DIR 有設定但不是完整絕對路徑則回傳錯誤（絕不退回真實目錄）。
    pub fn user_data_dir() -> CoreResult<PathBuf> {
        let override_raw = env::var(USER_DATA_ENV_VAR).ok();
        let local_app_data = env::var("LOCALAPPDATA").ok();
        let user_profile = env::var("USERPROFILE").ok();
        Self::resolve_user_data_dir(
            override_raw.as_deref(),
            local_app_data.as_deref(),
            user_profile.as_deref(),
        )
    }

    /// 供單元測試與可預測解析使用的純邏輯版本。
    pub fn resolve_user_data_dir(
        override_raw: Option<&str>,
        local_app_data: Option<&str>,
        user_profile: Option<&str>,
    ) -> CoreResult<PathBuf> {
        if let Some(raw) = override_raw
            && !raw.trim().is_empty()
        {
            let trimmed = raw.trim();
            if !is_fully_qualified_windows_path(trimmed) {
                return Err(CoreError::validation(format!(
                    "環境變數 {USER_DATA_ENV_VAR} 須為完整絕對路徑：{raw}"
                )));
            }
            return Ok(PathBuf::from(trimmed));
        }

        let base = if let Some(local) = local_app_data
            && !local.trim().is_empty()
        {
            PathBuf::from(local.trim())
        } else if let Some(profile) = user_profile
            && !profile.trim().is_empty()
        {
            PathBuf::from(profile.trim()).join("AppData").join("Local")
        } else {
            return Err(CoreError::io("無法取得 LOCALAPPDATA 或 USERPROFILE 目錄"));
        };

        Ok(base.join("Programs").join(APP_NAME))
    }

    /// 快取根目錄。
    pub fn cache_dir() -> CoreResult<PathBuf> {
        Ok(Self::user_data_dir()?.join("Cache"))
    }

    /// 版本清單快取目錄（確保安全存在）。
    pub fn version_cache_dir() -> CoreResult<PathBuf> {
        let path = Self::cache_dir()?.join("versions");
        SafeFileSystem::resolve_stable_directory(&path, true)
    }

    /// 載入器安裝器快取目錄（確保安全存在）。
    pub fn installer_cache_dir() -> CoreResult<PathBuf> {
        let path = Self::cache_dir()?.join("installers");
        SafeFileSystem::resolve_stable_directory(&path, true)
    }

    /// 日誌目錄。
    pub fn log_dir() -> CoreResult<PathBuf> {
        Ok(Self::user_data_dir()?.join("Logs"))
    }
}

fn is_fully_qualified_windows_path(raw: &str) -> bool {
    let path = Path::new(raw);
    let mut components = path.components();
    matches!(components.next(), Some(Component::Prefix(_)))
        && matches!(components.next(), Some(Component::RootDir))
}
