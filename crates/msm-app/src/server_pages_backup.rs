use std::path::{Path, PathBuf};

use msm_core::{BackupMode, CoreError, CoreResult};
use msm_domain::{ServerConfig, ServerConfigParams};
use msm_infra::SafeFileSystem;
use msm_infra::config::ServerRegistryStore;
use msm_infra::servers::{BackupResult, ServerBackupService};

use crate::server_pages::require_server_config;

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
    let count = match ServerBackupService::new(servers_root)
        .list_backups(existing.name().as_str(), &backup_dir)
    {
        Ok(v) => v.len(),
        Err(err) => {
            msm_infra::AppLogger::warn_with_detail(
                "backup",
                format!(
                    "Failed to list backup files for server '{}'",
                    existing.name().as_str()
                ),
                &err,
            );
            0
        }
    };
    if count > 0 {
        Some((backup_dir, count))
    } else {
        None
    }
}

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
    let backups = match ServerBackupService::new(servers_root).list_backups(&name, &safe_dir) {
        Ok(list) => list,
        Err(err) => {
            msm_infra::AppLogger::warn_with_detail(
                "backup",
                format!("Failed to list backups for server '{name}' before deletion"),
                &err,
            );
            return Err(err);
        }
    };
    let mut removed = 0usize;
    let is_en = crate::i18n::is_english_active();
    for target in backups {
        if target.is_file() {
            let label = target
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            SafeFileSystem::remove_file_checked(&target).map_err(|e| {
                CoreError::io(if is_en {
                    format!("Failed to delete backup file ({label}): {e}")
                } else {
                    format!("刪除備份檔案失敗 ({label})：{e}")
                })
            })?;
            removed += 1;
        }
    }
    Ok(removed)
}

pub fn require_configured_backup_dir(
    servers_root: &Path,
    user_data_dir: &Path,
    server_dir: &Path,
    config_backup_path: &str,
) -> CoreResult<PathBuf> {
    let trimmed = config_backup_path.trim();
    if trimmed.is_empty() {
        return Err(CoreError::backup(crate::i18n::tr_active(
            "尚未設定外部備份路徑，請先選擇備份資料夾（不可位於伺服器目錄或程式資料目錄內）",
            "External backup path is not configured. Select a backup folder outside the server and app data directories.",
        )));
    }
    let backup_dir = PathBuf::from(trimmed);
    ServerBackupService::new(servers_root).validate_strict_backup_dir(
        server_dir,
        &backup_dir,
        user_data_dir,
    )
}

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

pub fn create_backup_with_mode(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
    retention_count: u32,
    mode: BackupMode,
) -> CoreResult<BackupResult> {
    create_backup_with_note(
        servers_root,
        user_data_dir,
        server_name,
        retention_count,
        mode,
        None,
    )
}

pub fn create_backup_with_note(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
    retention_count: u32,
    mode: BackupMode,
    note: Option<&str>,
) -> CoreResult<BackupResult> {
    let store = ServerRegistryStore::new(servers_root);
    let cfg = require_server_config(&store, server_name)?;
    let backup_dir = require_configured_backup_dir(
        servers_root,
        user_data_dir,
        Path::new(cfg.path()),
        cfg.backup_path(),
    )?;
    let retention_days = msm_infra::SettingsManager::new(user_data_dir)
        .load()
        .map(|s| s.backup_retention_days)
        .unwrap_or(0);
    let service = ServerBackupService::new(servers_root);
    service.create_backup_with_options(
        cfg.name().as_str(),
        Path::new(cfg.path()),
        &backup_dir,
        mode,
        Some(retention_count),
        retention_days,
        note,
        false,
    )
}

pub fn create_config_backup_with_note(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
    note: Option<&str>,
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
    service.create_backup_with_options(
        cfg.name().as_str(),
        Path::new(cfg.path()),
        &backup_dir,
        BackupMode::Live,
        None,
        0,
        note,
        true,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupListEntry {
    pub file_name: String,
    pub size_text: String,
    pub created_text: String,
}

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
            let created_text = created
                .map(msm_win32::format_system_time_ymd_hm)
                .unwrap_or_default();
            Some(BackupListEntry {
                file_name,
                size_text: msm_infra::servers::format_size_bytes(bytes),
                created_text,
            })
        })
        .collect())
}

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

pub fn delete_server_backup(
    servers_root: &Path,
    backup_dir: &Path,
    server_name: &str,
    backup_file_name: &str,
) -> CoreResult<()> {
    ServerBackupService::new(servers_root).delete_backup(server_name, backup_file_name, backup_dir)
}
