//! 伺服器備份、還原、輪替與外部備份目錄嚴格檢查邏輯。

use std::fs;
use std::path::{Path, PathBuf};

use msm_core::{BackupMode, CoreError, CoreResult};
use msm_domain::{ServerConfig, ServerConfigParams};
use msm_infra::config::ServerRegistryStore;
use msm_infra::servers::{BackupResult, ServerBackupService};

use crate::server_pages::require_server_config;

/// 檢查伺服器是否有記錄備份路徑且該目錄內存在至少一個備份檔。
pub fn get_server_backup_files_if_any(
    servers_root: &Path,
    server_name: &str,
) -> Option<(PathBuf, usize)> {
    let store = ServerRegistryStore::new(servers_root);
    let existing = require_server_config(&store, server_name).ok()?;
    let backup_path_str = existing.backup_path().trim();
    if backup_path_str.is_empty() {
        return None;
    }
    let backup_dir = PathBuf::from(backup_path_str);
    if !backup_dir.is_dir() {
        return None;
    }
    let count = ServerBackupService::new(servers_root)
        .list_backups(existing.name().as_str(), &backup_dir)
        .map(|v| v.len())
        .unwrap_or(0);
    if count > 0 {
        Some((backup_dir, count))
    } else {
        None
    }
}

/// 刪除伺服器登記並可選擇連同已記錄的備份資料夾一併刪除。
pub fn delete_server_backups_for(
    servers_root: &Path,
    server_name: &str,
    backup_dir: &Path,
) -> CoreResult<usize> {
    let store = ServerRegistryStore::new(servers_root);
    let name = require_server_config(&store, server_name)
        .map(|c| c.name().as_str().to_owned())
        .unwrap_or_else(|_| server_name.to_owned());
    let safe_dir = msm_infra::SafeFileSystem::resolve_stable_directory(backup_dir, false)?;
    let backups = ServerBackupService::new(servers_root)
        .list_backups(&name, &safe_dir)
        .unwrap_or_default();
    let mut removed = 0usize;
    for target in backups {
        if target.is_file() {
            let label = target
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            fs::remove_file(&target)
                .map_err(|e| CoreError::io(format!("刪除備份檔案失敗 ({label})：{e}")))?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// 解析並嚴格驗證已設定的外部備份目錄；嚴禁任何程式預設路徑或寫入 %LOCALAPPDATA%\Programs\MinecraftServerManager。
pub fn require_configured_backup_dir(
    servers_root: &Path,
    user_data_dir: &Path,
    server_dir: &Path,
    config_backup_path: &str,
) -> CoreResult<PathBuf> {
    let trimmed = config_backup_path.trim();
    if trimmed.is_empty() {
        return Err(CoreError::backup(
            "尚未設定外部備份路徑，請先選擇備份資料夾（不可位於伺服器目錄或程式資料目錄內）",
        ));
    }
    let backup_dir = PathBuf::from(trimmed);
    ServerBackupService::new(servers_root).validate_strict_backup_dir(
        server_dir,
        &backup_dir,
        user_data_dir,
    )
}

/// 驗證並寫入指定伺服器的外部備份路徑（供初次備份彈出視窗詢問使用者後儲存）。
pub fn save_server_backup_path(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
    new_backup_path: &str,
) -> CoreResult<PathBuf> {
    let store = ServerRegistryStore::new(servers_root);
    let existing = require_server_config(&store, server_name)?;
    let validated = require_configured_backup_dir(
        servers_root,
        user_data_dir,
        Path::new(existing.path()),
        new_backup_path,
    )?;
    let updated = ServerConfig::new(ServerConfigParams {
        name: existing.name().clone(),
        minecraft_version: existing.minecraft_version().clone(),
        loader_type: existing.loader_type(),
        loader_version: existing.loader_version().to_owned(),
        memory_max_mb: existing.memory_max_mb(),
        memory_min_mb: existing.memory_min_mb(),
        path: existing.path().to_owned(),
        jvm_args: existing.jvm_args().to_vec(),
        backup_path: validated.to_string_lossy().into_owned(),
        java_path: existing.java_path().to_owned(),
        backup_interval_hours: existing.backup_interval_hours(),
    })?;
    store.set(&updated)?;
    Ok(validated)
}

/// 為指定伺服器建立離線備份並依保留數量輪替。
pub fn create_offline_backup(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
    retention_count: u32,
) -> CoreResult<BackupResult> {
    create_backup_with_mode(
        servers_root,
        user_data_dir,
        server_name,
        retention_count,
        BackupMode::Offline,
    )
}

/// 為執行中伺服器建立即時熱備份（搭配 save-off／save-all flush／save-on，略過鎖定中檔案）。
pub fn create_live_backup(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
    retention_count: u32,
) -> CoreResult<BackupResult> {
    create_backup_with_mode(
        servers_root,
        user_data_dir,
        server_name,
        retention_count,
        BackupMode::Live,
    )
}

fn create_backup_with_mode(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
    retention_count: u32,
    mode: BackupMode,
) -> CoreResult<BackupResult> {
    let store = ServerRegistryStore::new(servers_root);
    let cfg = require_server_config(&store, server_name)?;
    let backup_dir = require_configured_backup_dir(
        servers_root,
        user_data_dir,
        Path::new(cfg.path()),
        cfg.backup_path(),
    )?;
    let service = ServerBackupService::new(servers_root);
    service.create_backup(
        cfg.name().as_str(),
        Path::new(cfg.path()),
        &backup_dir,
        mode,
        Some(retention_count),
    )
}

/// 備份清單單筆摘要（檔名、格式化大小與建立時間 `YYYY/MM/DD hh:mm`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupListEntry {
    pub file_name: String,
    pub size_text: String,
    pub created_text: String,
}

/// 將 `SystemTime` 轉為本機時區 `YYYY/MM/DD hh:mm` 字串（委派 `msm_win32::time_format` 共用實作，支援歷史夏令時間）。
pub fn format_system_time_ymd_hm(time: std::time::SystemTime) -> String {
    msm_win32::format_system_time_ymd_hm(time)
}

/// 列出指定伺服器可用的備份檔名、檔案大小與建立時間（由新到舊）。
pub fn list_server_backup_entries(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
) -> CoreResult<Vec<BackupListEntry>> {
    let store = ServerRegistryStore::new(servers_root);
    let cfg = require_server_config(&store, server_name)?;
    if cfg.backup_path().trim().is_empty() {
        return Ok(Vec::new());
    }
    let backup_dir = require_configured_backup_dir(
        servers_root,
        user_data_dir,
        Path::new(cfg.path()),
        cfg.backup_path(),
    )?;
    let service = ServerBackupService::new(servers_root);
    let files = service.list_backups_with_meta(cfg.name().as_str(), &backup_dir)?;
    Ok(files
        .into_iter()
        .filter_map(|(p, bytes, created)| {
            let file_name = p.file_name().and_then(|s| s.to_str()).map(str::to_owned)?;
            let created_text = created.map(format_system_time_ymd_hm).unwrap_or_default();
            Some(BackupListEntry {
                file_name,
                size_text: msm_infra::servers::format_size_bytes(bytes),
                created_text,
            })
        })
        .collect())
}

/// 列出指定伺服器可用的備份檔名（由新到舊）。
pub fn list_server_backups(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
) -> CoreResult<Vec<String>> {
    let store = ServerRegistryStore::new(servers_root);
    let cfg = require_server_config(&store, server_name)?;
    if cfg.backup_path().trim().is_empty() {
        return Ok(Vec::new());
    }
    let backup_dir = require_configured_backup_dir(
        servers_root,
        user_data_dir,
        Path::new(cfg.path()),
        cfg.backup_path(),
    )?;
    let service = ServerBackupService::new(servers_root);
    let files = service.list_backups(cfg.name().as_str(), &backup_dir)?;
    Ok(files
        .into_iter()
        .filter_map(|p| p.file_name().and_then(|s| s.to_str()).map(str::to_owned))
        .collect())
}

/// 安全還原選定之備份檔（保留現場 logs/ 與 crash-reports/）。
pub fn restore_server_backup(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
    backup_file_name: &str,
) -> CoreResult<()> {
    let store = ServerRegistryStore::new(servers_root);
    let cfg = require_server_config(&store, server_name)?;
    let backup_dir = require_configured_backup_dir(
        servers_root,
        user_data_dir,
        Path::new(cfg.path()),
        cfg.backup_path(),
    )?;
    let service = ServerBackupService::new(servers_root);
    service.restore_backup(
        cfg.name().as_str(),
        backup_file_name,
        &backup_dir,
        Path::new(cfg.path()),
    )
}

/// 刪除指定伺服器的單一備份壓縮檔（禁止路徑逃逸與刪除他服備份）。
pub fn delete_server_backup(
    servers_root: &Path,
    backup_dir: &Path,
    server_name: &str,
    backup_file_name: &str,
) -> CoreResult<()> {
    ServerBackupService::new(servers_root).delete_backup(server_name, backup_file_name, backup_dir)
}
