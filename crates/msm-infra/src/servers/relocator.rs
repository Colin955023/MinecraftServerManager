//! 伺服器根目錄遷移（防重疊路徑檢查、批次搬移並同步更新 servers.json 與 user_settings.json）。

use std::fs;
use std::path::Path;

use msm_core::{CoreError, CoreResult, ServerRegistryPort};
use msm_win32::fs_handle::strip_extended_length_prefix;

use crate::config::{
    ServerRegistryStore, SettingsManager, normalize_exact_servers_root_path,
    normalize_servers_root_path,
};
use crate::fs::SafeFileSystem;

/// 伺服器根目錄遷移器。
pub struct ServersRootRelocator;

impl ServersRootRelocator {
    /// 檢查新舊根目錄是否合法、是否重疊或互為父子目錄（目標路徑若非 servers 結尾會先自動補上）。
    pub fn validate_target(old_root: &Path, new_root: &Path) -> CoreResult<()> {
        let exact_old = normalize_exact_servers_root_path(&old_root.to_string_lossy());
        let normalized_new = normalize_servers_root_path(&new_root.to_string_lossy());
        if normalized_new.as_os_str().is_empty() {
            return Err(CoreError::validation("新伺服器根目錄不可為空"));
        }
        if normalized_new.is_file() {
            return Err(CoreError::validation("目標路徑已存在且為檔案"));
        }
        let old_norm = strip_extended_length_prefix(&exact_old.to_string_lossy())
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase();
        let new_norm = strip_extended_length_prefix(&normalized_new.to_string_lossy())
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase();
        if old_norm == new_norm {
            return Err(CoreError::validation("新伺服器根目錄不可與原目錄相同"));
        }
        if !exact_old.as_os_str().is_empty() {
            if SafeFileSystem::is_strict_descendant(&normalized_new, &exact_old) {
                return Err(CoreError::validation("新伺服器根目錄不可位於原目錄內部"));
            }
            if SafeFileSystem::is_strict_descendant(&exact_old, &normalized_new) {
                return Err(CoreError::validation("新伺服器根目錄不可包含原目錄"));
            }
        }
        Ok(())
    }

    /// 搬移所有已登記伺服器至新根目錄（若目標結尾非 servers 自動建立並使用 servers 子資料夾），
    /// 並同步更新 servers.json 與 user_settings.json。
    pub fn relocate(user_data_dir: &Path, old_root: &Path, new_root: &Path) -> CoreResult<usize> {
        let exact_old = normalize_exact_servers_root_path(&old_root.to_string_lossy());
        let normalized_new = normalize_servers_root_path(&new_root.to_string_lossy());
        Self::validate_target(&exact_old, &normalized_new)?;
        if normalized_new.is_dir() {
            let mut entries = fs::read_dir(&normalized_new)
                .map_err(|e| CoreError::io(format!("讀取目標目錄失敗：{e}")))?;
            if entries.next().is_some() {
                return Err(CoreError::validation("目標資料夾不是空的，無法遷移資料"));
            }
        }
        let stable_old = SafeFileSystem::resolve_stable_directory(&exact_old, false)?;
        let stable_new = SafeFileSystem::resolve_stable_directory(&normalized_new, true)?;

        // 先讀取並驗證 user_settings.json，避免搬移目錄後載入失敗導致狀態分裂。
        let settings_mgr = SettingsManager::new(user_data_dir);
        let mut settings = settings_mgr.load()?;

        let old_store = ServerRegistryStore::new(&stable_old);
        let raw_registry_count = raw_registry_entry_count(old_store.file_path());
        let servers = old_store.get_all()?;
        let new_store = ServerRegistryStore::new(&stable_new);

        let mut moved_pairs: Vec<(std::path::PathBuf, std::path::PathBuf)> = Vec::new();
        let new_registry_path = stable_new.join(msm_domain::ServerDefaults::REGISTRY_FILE);
        let mut moved = 0usize;
        for cfg in servers {
            let src_dir = Path::new(cfg.path());
            let dst_dir = stable_new.join(cfg.name().as_str());
            if src_dir.is_dir() {
                if msm_win32::is_reparse_point(src_dir).unwrap_or(true) {
                    rollback_moved_dirs(&moved_pairs, Some(&new_registry_path));
                    return Err(CoreError::validation(format!(
                        "拒絕遷移符號連結或 Junction 伺服器目錄：{}",
                        src_dir.display()
                    )));
                }
                if dst_dir.exists() {
                    rollback_moved_dirs(&moved_pairs, Some(&new_registry_path));
                    return Err(CoreError::validation(format!(
                        "目標伺服器目錄已存在，中止遷移：{}",
                        dst_dir.display()
                    )));
                }
                if let Err(err) = move_directory_fallback(src_dir, &dst_dir) {
                    rollback_moved_dirs(&moved_pairs, Some(&new_registry_path));
                    return Err(err);
                }
                moved_pairs.push((src_dir.to_path_buf(), dst_dir.clone()));
            }
            let updated = cfg.with_path(dst_dir.to_string_lossy().into_owned());
            if let Err(err) = new_store.set(&updated) {
                rollback_moved_dirs(&moved_pairs, Some(&new_registry_path));
                return Err(err);
            }
            moved += 1;
        }

        settings.servers_root = stable_new.to_string_lossy().into_owned();
        if let Err(err) = settings_mgr.save(&settings) {
            rollback_moved_dirs(&moved_pairs, Some(&new_registry_path));
            return Err(err);
        }

        // 遷移完成後：僅在原始 servers.json 筆數與已遷移筆數一致且無其他檔案時，才刪除舊 servers.json 與原目錄。
        let has_unmigrated_entries = raw_registry_count.is_some_and(|raw_n| raw_n > moved);
        cleanup_old_servers_root_if_empty(&stable_old, has_unmigrated_entries);

        Ok(moved)
    }
}

fn raw_registry_entry_count(registry_path: &Path) -> Option<usize> {
    if !registry_path.is_file() {
        return Some(0);
    }
    let bytes = SafeFileSystem::read_bytes_bounded(registry_path, 16 * 1024 * 1024).ok()?;
    let map: std::collections::BTreeMap<String, serde::de::IgnoredAny> =
        serde_json::from_slice(&bytes).ok()?;
    Some(map.len())
}

fn cleanup_old_servers_root_if_empty(old_root: &Path, has_unmigrated_entries: bool) {
    if has_unmigrated_entries {
        crate::logging::AppLogger::warn(
            "relocator",
            format!(
                "原 servers.json 含未遷移或無法解析的條目，已保留舊清單檔以防資料遺失：{}",
                old_root.display()
            ),
        );
        return;
    }
    let Ok(entries) = fs::read_dir(old_root) else {
        return;
    };
    let registry_name = msm_domain::ServerDefaults::REGISTRY_FILE;
    let legacy_registry_name = msm_domain::ServerDefaults::LEGACY_REGISTRY_FILE;
    let mut has_other_entries = false;
    let mut registry_paths = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if path.is_file()
            && (name.eq_ignore_ascii_case(registry_name)
                || name.eq_ignore_ascii_case(legacy_registry_name)
                || name.eq_ignore_ascii_case("server_config.json"))
        {
            registry_paths.push(path);
        } else {
            has_other_entries = true;
            break;
        }
    }
    if has_other_entries {
        crate::logging::AppLogger::info(
            "relocator",
            format!(
                "原伺服器根目錄仍有未登記檔案或資料夾，已保留：{}",
                old_root.display()
            ),
        );
        return;
    }
    for reg in registry_paths {
        SafeFileSystem::try_delete_file(&reg);
    }
    match fs::remove_dir(old_root) {
        Ok(()) => crate::logging::AppLogger::info(
            "relocator",
            format!("已刪除空的原伺服器根目錄：{}", old_root.display()),
        ),
        Err(err) => crate::logging::AppLogger::warn_with_detail(
            "relocator",
            format!("移除原伺服器根目錄失敗：{}", old_root.display()),
            &err,
        ),
    }
}

fn rollback_moved_dirs(
    moved_pairs: &[(std::path::PathBuf, std::path::PathBuf)],
    new_registry_path: Option<&Path>,
) {
    if let Some(reg_path) = new_registry_path
        && reg_path.is_file()
    {
        SafeFileSystem::try_delete_file(reg_path);
    }
    for (src_dir, dst_dir) in moved_pairs.iter().rev() {
        if let Err(err) = move_directory_fallback(dst_dir, src_dir) {
            crate::logging::AppLogger::warn(
                "relocator",
                format!(
                    "遷移失敗回復搬移失敗（{} -> {}）：{err}",
                    dst_dir.display(),
                    src_dir.display()
                ),
            );
        }
    }
}

fn move_directory_fallback(src: &Path, dst: &Path) -> CoreResult<()> {
    if msm_win32::is_reparse_point(src).unwrap_or(true) {
        return Err(CoreError::validation(format!(
            "拒絕搬移符號連結或 Junction 目錄：{}",
            src.display()
        )));
    }
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    let entries = SafeFileSystem::enumerate_tree_bounded(src, 100_000, 64)?;
    if entries.iter().any(|e| e.is_reparse_point) {
        return Err(CoreError::validation(format!(
            "跨磁碟遷移中止：來源目錄包含符號連結或 Junction：{}",
            src.display()
        )));
    }
    if let Err(err) = SafeFileSystem::copy_tree_bounded(src, dst, 100_000, 64) {
        if dst.exists()
            && let Err(clean_err) = fs::remove_dir_all(dst)
        {
            crate::logging::AppLogger::warn_with_detail(
                "relocator",
                format!("清理跨磁碟遷移失敗之半套目標目錄失敗 ({})", dst.display()),
                &clean_err,
            );
        }
        return Err(err);
    }
    fs::remove_dir_all(src).map_err(|e| CoreError::io(format!("移除舊目錄失敗：{e}")))?;
    Ok(())
}
