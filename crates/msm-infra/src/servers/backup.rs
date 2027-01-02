use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use msm_core::{BackupMode, CoreError, CoreResult, ZipWriteSummary};
use msm_domain::ServerDefaults;
use msm_win32::{SleepInhibitor, clear_readonly_attribute, get_disk_free_space_bytes};

use crate::fs::{SafeFileSystem, SafeZipArchive};

#[derive(Debug, Clone)]
pub struct BackupResult {
    pub archive_path: PathBuf,
    pub file_name: String,
    pub summary: ZipWriteSummary,
    pub critical_skipped: Vec<String>,
}

pub struct ServerBackupService {
    servers_root: PathBuf,
}

impl ServerBackupService {
    pub fn new(servers_root: &Path) -> Self {
        Self {
            servers_root: servers_root.to_path_buf(),
        }
    }

    pub fn validate_external_backup_dir(
        server_dir: &Path,
        backup_dir: &Path,
    ) -> CoreResult<PathBuf> {
        if backup_dir.as_os_str().is_empty() {
            return Err(CoreError::backup(
                "Backup destination path is not specified. Backups must be stored in an external folder outside the server directory.",
            ));
        }
        let stable_server = SafeFileSystem::resolve_stable_directory(server_dir, false)?;
        let stable_backup = SafeFileSystem::resolve_stable_directory(backup_dir, true)?;
        if SafeFileSystem::is_same_or_descendant(&stable_backup, &stable_server) {
            return Err(CoreError::backup(
                "Backup directory must be an external folder outside the server directory",
            ));
        }
        Ok(stable_backup)
    }

    pub fn validate_outside_servers_root(
        &self,
        server_dir: &Path,
        backup_dir: &Path,
    ) -> CoreResult<PathBuf> {
        let stable_backup = Self::validate_external_backup_dir(server_dir, backup_dir)?;
        let root_check = if self.servers_root.exists() {
            SafeFileSystem::resolve_stable_directory(&self.servers_root, false).map_err(|err| {
                CoreError::backup(format!(
                    "Failed to verify servers root safety ({}): {err}",
                    self.servers_root.display()
                ))
            })?
        } else {
            crate::fs::safe_fs::normalize_absolute(&self.servers_root)?
        };
        if SafeFileSystem::is_same_or_descendant(&stable_backup, &root_check) {
            return Err(CoreError::backup(
                "Backup path cannot be inside the servers root directory (servers/) or its subdirectories; choose another location",
            ));
        }
        Ok(stable_backup)
    }

    pub fn validate_strict_backup_dir(
        &self,
        server_dir: &Path,
        backup_dir: &Path,
        app_data_dir: &Path,
    ) -> CoreResult<PathBuf> {
        let stable_backup = self.validate_outside_servers_root(server_dir, backup_dir)?;
        if !app_data_dir.as_os_str().is_empty() {
            let app_check = if app_data_dir.exists() {
                SafeFileSystem::resolve_stable_directory(app_data_dir, false).map_err(|err| {
                    CoreError::backup(format!(
                        "Failed to verify app data directory safety ({}): {err}",
                        app_data_dir.display()
                    ))
                })?
            } else {
                crate::fs::safe_fs::normalize_absolute(app_data_dir)?
            };
            if SafeFileSystem::is_same_or_descendant(&stable_backup, &app_check) {
                return Err(CoreError::backup(
                    r"Backup path must not be inside the app data directory (%LOCALAPPDATA%\Programs\MinecraftServerManager); choose an external drive or folder",
                ));
            }
        }
        Ok(stable_backup)
    }

    pub fn create_backup(
        &self,
        server_name: &str,
        server_dir: &Path,
        backup_dir: &Path,
        mode: BackupMode,
        retention_count: Option<u32>,
    ) -> CoreResult<BackupResult> {
        self.create_backup_with_retention_days(
            server_name,
            server_dir,
            backup_dir,
            mode,
            retention_count,
            0,
        )
    }

    pub fn create_backup_with_retention_days(
        &self,
        server_name: &str,
        server_dir: &Path,
        backup_dir: &Path,
        mode: BackupMode,
        retention_count: Option<u32>,
        retention_days: u32,
    ) -> CoreResult<BackupResult> {
        self.create_backup_with_options(
            server_name,
            server_dir,
            backup_dir,
            mode,
            retention_count,
            retention_days,
            None,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_backup_with_options(
        &self,
        server_name: &str,
        server_dir: &Path,
        backup_dir: &Path,
        mode: BackupMode,
        retention_count: Option<u32>,
        retention_days: u32,
        note: Option<&str>,
        config_only: bool,
    ) -> CoreResult<BackupResult> {
        let _sleep_guard = SleepInhibitor::acquire();
        let stable_server = SafeFileSystem::resolve_stable_directory(server_dir, false)?;
        let stable_backup = self.validate_outside_servers_root(&stable_server, backup_dir)?;

        let (backup_entries, estimated_bytes) = if config_only {
            SafeZipArchive::enumerate_config_backup_entries(&stable_server)?
        } else {
            SafeZipArchive::enumerate_backup_entries(&stable_server)?
        };
        if config_only && backup_entries.is_empty() {
            return Err(CoreError::backup(
                "No server configuration files found to back up (e.g. server.properties, ops.json, config/)",
            ));
        }
        match get_disk_free_space_bytes(&stable_backup) {
            Ok(free_bytes) if free_bytes < estimated_bytes => {
                let need_mb = estimated_bytes.div_ceil(1024 * 1024);
                let free_mb = free_bytes / (1024 * 1024);
                return Err(CoreError::backup(format!(
                    "Insufficient free disk space on target drive (requires ~{need_mb} MB, only {free_mb} MB available); backup aborted"
                )));
            }
            Ok(_) => {}
            Err(err) => {
                crate::AppLogger::warn_with_detail(
                    "backup",
                    format!(
                        "Failed to query available disk space for backup ({}); skipping pre-check",
                        stable_backup.display()
                    ),
                    &err,
                );
            }
        }

        let file_name = build_backup_file_name_with_note(server_name, note, config_only);
        let archive_path = stable_backup.join(&file_name);
        let skip_locked = matches!(mode, BackupMode::Live);

        let summary = SafeZipArchive::create_backup_archive_from_entries(
            &backup_entries,
            &archive_path,
            skip_locked,
        )?;
        let critical_skipped: Vec<String> = summary
            .skipped_locked_files
            .iter()
            .filter(|p| is_critical_backup_relative_path(p))
            .cloned()
            .collect();
        if !critical_skipped.is_empty() {
            crate::AppLogger::warn(
                "backup",
                format!(
                    "Live backup for server '{server_name}' skipped {} critical file(s): {}",
                    critical_skipped.len(),
                    critical_skipped.join(", ")
                ),
            );
        }

        if config_only {
            // Exclude config-only backups from full backup rotation to avoid pruning full world backups.
        } else if !critical_skipped.is_empty() {
            crate::AppLogger::warn(
                "backup",
                format!(
                    "Live backup for server '{server_name}' skipped critical files; skipping old backup rotation to avoid losing complete backups"
                ),
            );
        } else if let Some(limit) = retention_count {
            let keep = limit.max(ServerDefaults::MIN_BACKUP_RETENTION_COUNT) as usize;
            self.prune_old_backups_with_days(server_name, &stable_backup, keep, retention_days)?;
        }

        Ok(BackupResult {
            archive_path,
            file_name,
            summary,
            critical_skipped,
        })
    }

    pub fn list_backups_with_meta(
        &self,
        server_name: &str,
        backup_dir: &Path,
    ) -> CoreResult<Vec<(PathBuf, u64, Option<SystemTime>)>> {
        if !backup_dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut files: Vec<(PathBuf, u64, Option<SystemTime>, Option<u64>)> = Vec::new();
        for entry in fs::read_dir(backup_dir)
            .map_err(|e| CoreError::backup(format!("Failed to read backup directory: {e}")))?
        {
            let entry = entry
                .map_err(|e| CoreError::backup(format!("Failed to enumerate backup files: {e}")))?;
            let path = entry.path();
            let meta = entry.metadata().ok();
            if !meta.as_ref().is_some_and(fs::Metadata::is_file) {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if is_backup_file_for_server(server_name, name) {
                let bytes = meta.as_ref().map_or(0, fs::Metadata::len);
                let created = meta
                    .as_ref()
                    .and_then(|m| m.created().or_else(|_| m.modified()).ok());
                let name_ts = parse_backup_timestamp_key(server_name, name);
                files.push((path, bytes, created, name_ts));
            }
        }
        files.sort_unstable_by(|(pa, _, ta, na), (pb, _, tb, nb)| {
            nb.cmp(na)
                .then_with(|| tb.cmp(ta))
                .then_with(|| pb.file_name().cmp(&pa.file_name()))
        });
        Ok(files.into_iter().map(|(p, b, c, _)| (p, b, c)).collect())
    }

    pub fn list_backups(&self, server_name: &str, backup_dir: &Path) -> CoreResult<Vec<PathBuf>> {
        Ok(self
            .list_backups_with_meta(server_name, backup_dir)?
            .into_iter()
            .map(|(p, _, _)| p)
            .collect())
    }

    pub fn delete_backup(
        &self,
        server_name: &str,
        backup_file_name: &str,
        backup_dir: &Path,
    ) -> CoreResult<()> {
        let safe_name = SafeFileSystem::sanitize_single_file_name(backup_file_name)
            .map_err(|_| CoreError::backup("Invalid backup filename or illegal path characters"))?;
        if !is_backup_file_for_server(server_name, &safe_name) {
            return Err(CoreError::backup(
                "Backup filename does not belong to this server or has an invalid extension",
            ));
        }
        let stable_backup = SafeFileSystem::resolve_stable_directory(backup_dir, false)?;
        let target = SafeFileSystem::resolve_under_root(&stable_backup, &safe_name)?;
        if !target.is_file() {
            return Err(CoreError::backup(format!(
                "Backup file not found: {safe_name}"
            )));
        }
        if msm_win32::is_reparse_point(&target).unwrap_or(true) {
            return Err(CoreError::backup(format!(
                "Refusing to delete symlink or invalid backup file: {safe_name}"
            )));
        }
        clear_readonly_attribute(&target);
        fs::remove_file(&target)
            .map_err(|e| CoreError::backup(format!("Failed to delete backup: {e}")))?;
        Ok(())
    }

    pub fn restore_backup(
        &self,
        server_name: &str,
        backup_file_name: &str,
        backup_dir: &Path,
        server_dir: &Path,
    ) -> CoreResult<()> {
        let _sleep_guard = SleepInhibitor::acquire();
        if backup_dir.as_os_str().is_empty() {
            return Err(CoreError::backup(
                "Backup folder path is not specified. Backups must be stored in an external folder outside the server directory.",
            ));
        }
        let backup_file_name = SafeFileSystem::sanitize_single_file_name(backup_file_name)
            .map_err(|_| CoreError::backup("Backup filename cannot contain path separators"))?;
        if !is_backup_file_for_server(server_name, &backup_file_name) {
            return Err(CoreError::backup(format!(
                "Refusing to restore backup belonging to a different server: {backup_file_name}"
            )));
        }

        let stable_root = SafeFileSystem::resolve_stable_directory(&self.servers_root, true)?;
        let stable_backup = SafeFileSystem::resolve_stable_directory(backup_dir, false)?;
        let backup_path = stable_backup.join(&backup_file_name);
        if !backup_path.is_file() {
            return Err(CoreError::backup(format!(
                "Backup file not found: {backup_file_name}"
            )));
        }

        let server_existed = server_dir.is_dir();
        let stable_server = SafeFileSystem::resolve_stable_directory(server_dir, true)?;
        let work_parent = stable_server.parent().unwrap_or(&stable_root);

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let staging_dir = work_parent.join(format!(
            "{}restore-staging-{nonce}",
            ServerDefaults::INTERNAL_PREFIX
        ));
        let rollback_dir = work_parent.join(format!(
            "{}restore-rollback-{nonce}",
            ServerDefaults::INTERNAL_PREFIX
        ));
        if is_config_only_backup_file(server_name, &backup_file_name) {
            return restore_config_only_backup(
                &backup_path,
                &stable_server,
                &staging_dir,
                &rollback_dir,
            );
        }
        let preserved_dir = work_parent.join(format!(
            "{}restore-logs-{nonce}",
            ServerDefaults::INTERNAL_PREFIX
        ));
        let mut snapshot_started = false;
        let mut staging_move_started = false;
        let mut has_preserved = false;
        let mut diag_preserve_failed = false;

        let result = (|| -> CoreResult<()> {
            clear_readonly_recursive(&stable_server);
            for diag in [ServerDefaults::LOGS_DIR, ServerDefaults::CRASH_REPORTS_DIR] {
                let src = stable_server.join(diag);
                if src.is_dir() {
                    let dst = preserved_dir.join(diag);
                    SafeFileSystem::copy_tree_bounded(&src, &dst, 100_000, 64)?;
                    has_preserved = true;
                }
            }

            SafeZipArchive::extract_to_directory(&backup_path, &staging_dir)?;

            SafeFileSystem::resolve_stable_directory(&rollback_dir, true)?;
            snapshot_started = true;
            move_children(
                &stable_server,
                &rollback_dir,
                Some(ServerDefaults::BACKUPS_DIR),
            )?;

            staging_move_started = true;
            move_children(
                &staging_dir,
                &stable_server,
                Some(ServerDefaults::BACKUPS_DIR),
            )?;

            if has_preserved
                && let Err(err) = merge_preserved_diagnostics(&preserved_dir, &stable_server)
            {
                diag_preserve_failed = true;
                return Err(err);
            }
            Ok(())
        })();

        let work = RestoreWorkContext {
            stable_server: &stable_server,
            server_existed,
            staging_dir: &staging_dir,
            rollback_dir: &rollback_dir,
            preserved_dir: &preserved_dir,
            snapshot_started,
            staging_move_started,
            diag_preserve_failed,
        };
        cleanup_and_rollback_restore(&result, &work);

        result
    }

    pub fn prune_old_backups_with_days(
        &self,
        server_name: &str,
        backup_dir: &Path,
        keep_count: usize,
        keep_days: u32,
    ) -> CoreResult<()> {
        let backups: Vec<PathBuf> = self
            .list_backups(server_name, backup_dir)?
            .into_iter()
            .filter(|p| {
                p.file_name()
                    .and_then(|s| s.to_str())
                    .is_none_or(|name| !is_config_only_backup_file(server_name, name))
            })
            .collect();
        let now = std::time::SystemTime::now();
        let max_age = if keep_days > 0 {
            Some(std::time::Duration::from_secs(
                u64::from(keep_days) * 86_400,
            ))
        } else {
            None
        };
        for (idx, old) in backups.into_iter().enumerate() {
            let over_count = idx >= keep_count;
            let over_days = max_age.is_some_and(|limit| {
                fs::metadata(&old)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| now.duration_since(t).ok())
                    .is_some_and(|age| age > limit)
            });
            if over_count || over_days {
                clear_readonly_attribute(&old);
                if let Err(err) = fs::remove_file(&old) {
                    crate::AppLogger::warn_with_detail(
                        "backup",
                        format!("Failed to prune old backup ({})", old.display()),
                        &err,
                    );
                }
            }
        }
        Ok(())
    }
}

fn is_backup_file_for_server(server_name: &str, file_name: &str) -> bool {
    parse_backup_timestamp_key(server_name, file_name).is_some() || {
        let prefix = format!("{server_name}_backup_");
        let lower = file_name.to_ascii_lowercase();
        let prefix_lower = prefix.to_ascii_lowercase();
        lower
            .strip_prefix(&prefix_lower)
            .and_then(|rest| rest.strip_suffix(".zip"))
            .is_some_and(|stem| {
                let bytes = stem.as_bytes();
                bytes.len() >= 8
                    && bytes[..8].iter().all(u8::is_ascii_digit)
                    && !stem.contains("_backup_")
            })
    }
}

fn parse_backup_timestamp_key(server_name: &str, file_name: &str) -> Option<u64> {
    let prefix = format!("{server_name}_backup_").to_ascii_lowercase();
    let lower = file_name.to_ascii_lowercase();
    let stem = lower.strip_prefix(&prefix)?.strip_suffix(".zip")?;
    let parts: Vec<&str> = stem.split('_').collect();
    if parts.len() >= 3
        && parts[0].len() == 8
        && parts[0].bytes().all(|b| b.is_ascii_digit())
        && parts[1].len() == 6
        && parts[1].bytes().all(|b| b.is_ascii_digit())
        && parts[2].len() == 6
        && parts[2].bytes().all(|b| b.is_ascii_hexdigit())
    {
        let date = parts[0].parse::<u64>().ok()?;
        let time = parts[1].parse::<u64>().ok()?;
        Some(date.saturating_mul(1_000_000).saturating_add(time))
    } else {
        None
    }
}

fn is_config_only_backup_file(server_name: &str, file_name: &str) -> bool {
    let prefix = format!("{server_name}_backup_").to_ascii_lowercase();
    let lower = file_name.to_ascii_lowercase();
    let Some(stem) = lower
        .strip_prefix(&prefix)
        .and_then(|s| s.strip_suffix(".zip"))
    else {
        return false;
    };
    let parts: Vec<&str> = stem.split('_').collect();
    parts.len() >= 4 && parts[3] == "cfg"
}

fn sanitize_backup_note(note: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in note.trim().chars() {
        let allowed = ch.is_alphanumeric() || ch == '-';
        if allowed {
            if ch == '-' {
                if !prev_dash && !out.is_empty() {
                    out.push('-');
                    prev_dash = true;
                }
            } else {
                out.push(ch);
                prev_dash = false;
            }
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.chars().count() >= 24 {
            break;
        }
    }
    out.trim_matches('-').to_owned()
}

fn build_backup_file_name_with_note(
    server_name: &str,
    note: Option<&str>,
    config_only: bool,
) -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = dur.as_secs();
    let (year, month, day, hour, minute, second) = unix_secs_to_utc_ymdhms(secs);
    let hex6 = (dur.subsec_nanos() ^ (secs as u32).wrapping_mul(2654435761)) & 0x00FF_FFFF;
    let mut stem = format!(
        "{server_name}_backup_{year:04}{month:02}{day:02}_{hour:02}{minute:02}{second:02}_{hex6:06x}"
    );
    if config_only {
        stem.push_str("_cfg");
    }
    if let Some(raw_note) = note {
        let safe_note = sanitize_backup_note(raw_note);
        if !safe_note.is_empty() {
            stem.push('_');
            stem.push_str(&safe_note);
        }
    }
    format!("{stem}.zip")
}

fn unix_secs_to_utc_ymdhms(secs: u64) -> (i64, i64, i64, u32, u32, u32) {
    let days = (secs / 86_400) as i64;
    let rem = (secs % 86_400) as u32;
    let (year, month, day) = msm_win32::time_format::civil_from_days(days);
    (year, month, day, rem / 3_600, (rem % 3_600) / 60, rem % 60)
}

fn is_critical_backup_relative_path(relative_path: &str) -> bool {
    let normalized = relative_path.replace('\\', "/");
    let trimmed = normalized.trim_start_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    let file_name = lower.rsplit('/').next().unwrap_or("");
    let is_world_critical = file_name == "level.dat"
        || file_name == "level.dat_old"
        || (file_name.ends_with(".mca") && lower.contains("/region/"));
    if lower.starts_with(&format!("{}/", ServerDefaults::LIBRARIES_DIR)) || is_world_critical {
        return true;
    }
    file_name.ends_with(".jar")
        || file_name == ServerDefaults::EULA_FILE
        || file_name == ServerDefaults::SERVER_PROPERTIES_FILE
        || file_name == ServerDefaults::START_SERVER_BAT_FILE
        || file_name == ServerDefaults::RUN_BAT_FILE
        || file_name == ServerDefaults::USER_JVM_ARGS_FILE
        || file_name == "win_args.txt"
}

fn clear_readonly_recursive(dir: &Path) {
    if let Ok(entries) = SafeFileSystem::enumerate_tree_bounded(dir, 100_000, 64) {
        for entry in entries {
            if entry.is_reparse_point {
                continue;
            }
            clear_readonly_attribute(&entry.full_path);
        }
    }
}

struct RestoreWorkContext<'a> {
    stable_server: &'a Path,
    server_existed: bool,
    staging_dir: &'a Path,
    rollback_dir: &'a Path,
    preserved_dir: &'a Path,
    snapshot_started: bool,
    staging_move_started: bool,
    diag_preserve_failed: bool,
}

fn restore_config_only_backup(
    backup_path: &Path,
    stable_server: &Path,
    staging_dir: &Path,
    rollback_dir: &Path,
) -> CoreResult<()> {
    let mut overwritten_rel: Vec<PathBuf> = Vec::new();
    let mut created_rel: Vec<PathBuf> = Vec::new();

    let result = (|| -> CoreResult<()> {
        SafeZipArchive::extract_to_directory(backup_path, staging_dir)?;
        let entries = SafeFileSystem::enumerate_tree_bounded(staging_dir, 100_000, 64)?;
        clear_readonly_recursive(stable_server);
        for entry in entries {
            if entry.is_reparse_point || entry.is_dir {
                continue;
            }
            let rel = &entry.relative_path;
            let rel_str = rel
                .to_str()
                .ok_or_else(|| CoreError::backup("Config backup path contains invalid UTF-8"))?;
            let dst = SafeFileSystem::resolve_under_root(stable_server, rel_str)?;
            if let Some(parent) = dst.parent() {
                SafeFileSystem::resolve_stable_directory(parent, true)?;
            }
            if dst.is_file() {
                if msm_win32::is_reparse_point(&dst).unwrap_or(true) {
                    return Err(CoreError::backup(format!(
                        "Refusing to overwrite symlink or reparse point: {}",
                        rel.display()
                    )));
                }
                let bak = rollback_dir.join(rel);
                if let Some(bak_parent) = bak.parent() {
                    SafeFileSystem::resolve_stable_directory(bak_parent, true)?;
                }
                fs::copy(&dst, &bak).map_err(|err| {
                    CoreError::backup(format!(
                        "Failed to back up existing config file ({}): {err}",
                        rel.display()
                    ))
                })?;
                overwritten_rel.push(rel.clone());
            } else if dst.exists() {
                return Err(CoreError::backup(format!(
                    "Target path is not a regular file; refusing to overwrite: {}",
                    rel.display()
                )));
            } else {
                created_rel.push(rel.clone());
            }
            clear_readonly_attribute(&dst);
            fs::copy(&entry.full_path, &dst).map_err(|err| {
                CoreError::backup(format!(
                    "Failed to restore config file ({}): {err}",
                    rel.display()
                ))
            })?;
        }
        Ok(())
    })();

    let mut rollback_ok = true;
    if result.is_err() {
        for rel in &created_rel {
            let dst = stable_server.join(rel);
            if dst.is_file() && fs::remove_file(&dst).is_err() {
                rollback_ok = false;
            }
        }
        for rel in &overwritten_rel {
            let bak = rollback_dir.join(rel);
            let dst = stable_server.join(rel);
            if bak.is_file() {
                clear_readonly_attribute(&dst);
                if fs::copy(&bak, &dst).is_err() {
                    rollback_ok = false;
                }
            }
        }
        if !rollback_ok {
            crate::AppLogger::error(
                "backup",
                format!(
                    "Incomplete rollback after config restore failure; preserving snapshot directory for manual recovery: {}",
                    rollback_dir.display()
                ),
            );
        }
    }

    if staging_dir.exists()
        && let Err(err) = fs::remove_dir_all(staging_dir)
    {
        crate::AppLogger::warn_with_detail(
            "backup",
            format!(
                "Failed to clean up config restore staging directory ({})",
                staging_dir.display()
            ),
            &err,
        );
    }
    if rollback_ok
        && rollback_dir.exists()
        && let Err(err) = fs::remove_dir_all(rollback_dir)
    {
        crate::AppLogger::warn_with_detail(
            "backup",
            format!(
                "Failed to clean up config restore snapshot directory ({})",
                rollback_dir.display()
            ),
            &err,
        );
    }
    result
}

fn cleanup_and_rollback_restore(result: &CoreResult<()>, work: &RestoreWorkContext<'_>) {
    let stable_server = work.stable_server;
    let server_existed = work.server_existed;
    let staging_dir = work.staging_dir;
    let rollback_dir = work.rollback_dir;
    let preserved_dir = work.preserved_dir;
    let snapshot_started = work.snapshot_started;
    let staging_move_started = work.staging_move_started;
    let diag_preserve_failed = work.diag_preserve_failed;
    let mut rollback_succeeded = true;
    if result.is_err() && snapshot_started && !diag_preserve_failed {
        if staging_move_started {
            remove_restored_leftovers(stable_server);
        }
        if move_children(
            rollback_dir,
            stable_server,
            Some(ServerDefaults::BACKUPS_DIR),
        )
        .is_err()
        {
            rollback_succeeded = false;
            crate::AppLogger::error(
                "backup",
                format!(
                    "Failed to restore live files after restore failure; preserving snapshot directory for manual recovery: {}",
                    rollback_dir.display()
                ),
            );
        }
    }

    let rollback_empty = !rollback_dir.is_dir()
        || fs::read_dir(rollback_dir)
            .map(|mut d| d.next().is_none())
            .unwrap_or(false);
    if rollback_succeeded && (!snapshot_started || rollback_empty || result.is_ok()) {
        if rollback_dir.exists()
            && let Err(err) = fs::remove_dir_all(rollback_dir)
        {
            crate::AppLogger::warn_with_detail(
                "backup",
                format!(
                    "Failed to clean up restore rollback directory ({})",
                    rollback_dir.display()
                ),
                &err,
            );
        }
        if result.is_err()
            && !server_existed
            && stable_server.is_dir()
            && fs::read_dir(stable_server)
                .map(|mut d| d.next().is_none())
                .unwrap_or(false)
            && let Err(err) = fs::remove_dir(stable_server)
        {
            crate::AppLogger::warn_with_detail(
                "backup",
                format!(
                    "Failed to clean up empty server directory ({})",
                    stable_server.display()
                ),
                &err,
            );
        }
    } else if rollback_dir.is_dir() && result.is_err() {
        crate::AppLogger::error(
            "backup",
            format!(
                "Restore snapshot directory still contains files; preserving for manual inspection: {}",
                rollback_dir.display()
            ),
        );
    }
    if staging_dir.exists()
        && let Err(err) = fs::remove_dir_all(staging_dir)
    {
        crate::AppLogger::warn_with_detail(
            "backup",
            format!(
                "Failed to clean up restore extraction staging directory ({})",
                staging_dir.display()
            ),
            &err,
        );
    }
    if !diag_preserve_failed
        && preserved_dir.exists()
        && let Err(err) = fs::remove_dir_all(preserved_dir)
    {
        crate::AppLogger::warn_with_detail(
            "backup",
            format!(
                "Failed to clean up diagnostic log staging directory ({})",
                preserved_dir.display()
            ),
            &err,
        );
    }
}

fn remove_restored_leftovers(server_dir: &Path) {
    let Ok(entries) = fs::read_dir(server_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name
            .to_string_lossy()
            .eq_ignore_ascii_case(ServerDefaults::BACKUPS_DIR)
        {
            continue;
        }
        let path = entry.path();
        clear_readonly_attribute(&path);
        if path.is_dir() {
            clear_readonly_recursive(&path);
            let _ = fs::remove_dir_all(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
}

fn merge_preserved_diagnostics(preserved_dir: &Path, server_dir: &Path) -> CoreResult<()> {
    let crash_src = preserved_dir.join(ServerDefaults::CRASH_REPORTS_DIR);
    if crash_src.is_dir() {
        merge_missing_files(
            &crash_src,
            &server_dir.join(ServerDefaults::CRASH_REPORTS_DIR),
            false,
        )?;
    }
    let logs_src = preserved_dir.join(ServerDefaults::LOGS_DIR);
    if logs_src.is_dir() {
        merge_missing_files(&logs_src, &server_dir.join(ServerDefaults::LOGS_DIR), true)?;
    }
    Ok(())
}

fn merge_missing_files(
    source_dir: &Path,
    target_dir: &Path,
    preserve_latest_log_conflict: bool,
) -> CoreResult<()> {
    SafeFileSystem::resolve_stable_directory(target_dir, true)?;
    let entries = SafeFileSystem::enumerate_tree_bounded(source_dir, 100_000, 64)?;
    let mut copy_failures = 0usize;
    for entry in entries {
        if entry.is_reparse_point {
            continue;
        }
        let dst = target_dir.join(&entry.relative_path);
        if entry.is_dir {
            SafeFileSystem::resolve_stable_directory(&dst, true)?;
            continue;
        }
        if let Some(parent) = dst.parent() {
            SafeFileSystem::resolve_stable_directory(parent, true)?;
        }
        if !dst.exists() {
            if let Err(err) = fs::copy(&entry.full_path, &dst) {
                copy_failures += 1;
                crate::AppLogger::warn(
                    "backup",
                    format!(
                        "Failed to restore log file after rollback ({}): {err}",
                        dst.display()
                    ),
                );
            }
        } else if preserve_latest_log_conflict
            && dst
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(ServerDefaults::LATEST_LOG_FILE))
        {
            let parent = dst.parent().unwrap_or(target_dir);
            let mut pre_restore = parent.join("latest.log.pre-restore");
            let src_has_pre_restore = entry
                .full_path
                .parent()
                .is_some_and(|p| p.join("latest.log.pre-restore").exists());
            if pre_restore.exists() || src_has_pre_restore {
                let dur = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default();
                let (y, m, d, h, min, s) = unix_secs_to_utc_ymdhms(dur.as_secs());
                pre_restore = parent.join(format!(
                    "latest.log.pre-restore-{y:04}{m:02}{d:02}_{h:02}{min:02}{s:02}"
                ));
                if pre_restore.exists() {
                    pre_restore = parent.join(format!(
                        "latest.log.pre-restore-{y:04}{m:02}{d:02}_{h:02}{min:02}{s:02}_{:09}",
                        dur.subsec_nanos()
                    ));
                }
            }
            if pre_restore.exists() {
                copy_failures += 1;
                crate::AppLogger::warn(
                    "backup",
                    format!(
                        "Target file already exists when preserving pre-restore latest.log ({})",
                        pre_restore.display()
                    ),
                );
            } else if let Err(err) = fs::copy(&entry.full_path, &pre_restore) {
                copy_failures += 1;
                crate::AppLogger::warn(
                    "backup",
                    format!(
                        "Failed to preserve pre-restore latest.log backup ({}): {err}",
                        pre_restore.display()
                    ),
                );
            }
        }
    }
    if copy_failures > 0 {
        return Err(CoreError::backup(format!(
            "Restore completed, but {copy_failures} diagnostic file(s) failed to copy back; keeping staging directory: {}",
            source_dir.display()
        )));
    }
    Ok(())
}

fn move_children(src: &Path, dst: &Path, skip_name: Option<&str>) -> CoreResult<()> {
    SafeFileSystem::resolve_stable_directory(dst, true)?;
    for entry in fs::read_dir(src).map_err(|e| {
        CoreError::backup(format!("Failed to read directory {}: {e}", src.display()))
    })? {
        let entry =
            entry.map_err(|e| CoreError::backup(format!("Failed to enumerate entry: {e}")))?;
        let name = entry.file_name();
        if let Some(skip) = skip_name
            && name.to_string_lossy().eq_ignore_ascii_case(skip)
        {
            continue;
        }
        let from = entry.path();
        clear_readonly_attribute(&from);
        let to = dst.join(&name);
        if to.exists() {
            clear_readonly_attribute(&to);
            let remove_res = if to.is_dir() {
                clear_readonly_recursive(&to);
                fs::remove_dir_all(&to)
            } else {
                fs::remove_file(&to)
            };
            if let Err(err) = remove_res {
                crate::AppLogger::warn_with_detail(
                    "backup",
                    format!("Failed to clean up target before move: {}", to.display()),
                    &err,
                );
                return Err(CoreError::backup(format!(
                    "Failed to clean up existing target {} before move (it may be in use): {err}",
                    to.display()
                )));
            }
        }
        fs::rename(&from, &to).map_err(|e| {
            CoreError::backup(format!(
                "Failed to move {} to {} (verify disk state and recover manually if target existed): {e}",
                from.display(),
                to.display()
            ))
        })?;
    }
    Ok(())
}
