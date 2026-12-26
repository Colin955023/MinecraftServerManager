//! 載入器建置快取格式遷移與舊版分散檔整併邏輯。

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, RwLock};
use std::time::UNIX_EPOCH;

use msm_domain::LoaderKind;
use serde::{Deserialize, Serialize};

use crate::fs::SafeFileSystem;
use crate::logging::AppLogger;

use super::version_cache::{
    CachedLoaderVersion, ConsolidatedMcBuildBucket, MAX_CACHE_BYTES, UnifiedLoaderBuildsFile,
    default_unified_schema_version, is_universal_loader_builds, load_cached_versions,
    loader_from_slug, loader_slug, now_epoch_secs, save_unified_builds,
    sort_and_dedup_cached_versions, unified_loader_builds_cache_path,
};

static MIGRATED_CACHE_DIRS: LazyLock<RwLock<HashSet<PathBuf>>> =
    LazyLock::new(|| RwLock::new(HashSet::new()));

/// 舊版單一載入器合併建置快取檔結構（{loader}_builds_cache.json，schema v2，供向下相容升級）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LegacySingleLoaderBuildsFile {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    loader: String,
    #[serde(default)]
    by_mc_version: BTreeMap<String, ConsolidatedMcBuildBucket>,
}

pub(super) fn merge_bucket_into_unified(
    unified: &mut UnifiedLoaderBuildsFile,
    loader: LoaderKind,
    mc_version: Option<&str>,
    mut versions: Vec<CachedLoaderVersion>,
    updated_at_epoch_secs: u64,
) {
    if versions.is_empty() {
        return;
    }
    let slug = loader_slug(loader).to_owned();
    if is_universal_loader_builds(loader) {
        // Fabric / Quilt 跨 MC 版本通用：清除每筆項目的 minecraft_version，全部整併進 universal
        for item in &mut versions {
            item.minecraft_version = None;
        }
        let bucket = unified
            .universal
            .entry(slug)
            .or_insert_with(|| ConsolidatedMcBuildBucket {
                updated_at_epoch_secs,
                versions: Vec::new(),
            });
        bucket.versions.extend(versions);
        sort_and_dedup_cached_versions(&mut bucket.versions);
        bucket.updated_at_epoch_secs = bucket.updated_at_epoch_secs.max(updated_at_epoch_secs);
    } else if let Some(mc) = mc_version.map(str::trim).filter(|s| !s.is_empty()) {
        let by_mc = unified.by_mc_version.entry(slug).or_default();
        let bucket = by_mc
            .entry(mc.to_owned())
            .or_insert_with(|| ConsolidatedMcBuildBucket {
                updated_at_epoch_secs,
                versions: Vec::new(),
            });
        bucket.versions.extend(versions);
        sort_and_dedup_cached_versions(&mut bucket.versions);
        bucket.updated_at_epoch_secs = bucket.updated_at_epoch_secs.max(updated_at_epoch_secs);
    }
}

/// 載入統一建置快取 `loader_builds_cache.json`，並自動遷移舊版 `{loader}_builds_cache.json` 與 `loader_builds_{loader}_{mc}.json`。
pub(super) fn load_and_migrate_unified_builds(cache_dir: &Path) -> UnifiedLoaderBuildsFile {
    let target_path = unified_loader_builds_cache_path(cache_dir);
    let mut unified = if target_path.is_file() {
        match SafeFileSystem::read_bytes_bounded(&target_path, MAX_CACHE_BYTES) {
            Ok(raw) => {
                let content = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw);
                serde_json::from_slice::<UnifiedLoaderBuildsFile>(content).unwrap_or_else(|err| {
                    AppLogger::warn(
                        "version_cache",
                        format!(
                            "解析統一建置快取失敗 ({})，將重新初始化：{err}",
                            target_path.display()
                        ),
                    );
                    UnifiedLoaderBuildsFile {
                        schema_version: default_unified_schema_version(),
                        universal: BTreeMap::new(),
                        by_mc_version: BTreeMap::new(),
                    }
                })
            }
            Err(err) => {
                AppLogger::warn(
                    "version_cache",
                    format!("讀取統一建置快取失敗 ({})：{err}", target_path.display()),
                );
                UnifiedLoaderBuildsFile {
                    schema_version: default_unified_schema_version(),
                    universal: BTreeMap::new(),
                    by_mc_version: BTreeMap::new(),
                }
            }
        }
    } else {
        UnifiedLoaderBuildsFile {
            schema_version: default_unified_schema_version(),
            universal: BTreeMap::new(),
            by_mc_version: BTreeMap::new(),
        }
    };

    // 若 unified 內曾錯誤存在 by_mc_version["fabric"|"quilt"]，順手攤平回 universal
    let mut dirty = false;
    for universal_slug in ["fabric", "quilt"] {
        if let Some(old_map) = unified.by_mc_version.remove(universal_slug)
            && let Some(loader) = loader_from_slug(universal_slug)
        {
            for (_, bucket) in old_map {
                merge_bucket_into_unified(
                    &mut unified,
                    loader,
                    None,
                    bucket.versions,
                    bucket.updated_at_epoch_secs,
                );
            }
            dirty = true;
        }
    }

    // 行程級一次性遷移檢查：已掃描過的快取目錄直接跳過 read_dir（O(1)）
    let already_migrated = MIGRATED_CACHE_DIRS
        .read()
        .is_ok_and(|g| g.contains(cache_dir));
    let mut legacy_paths: Vec<PathBuf> = Vec::new();
    let mut migrated_files = 0usize;
    if !already_migrated && let Ok(entries) = fs::read_dir(cache_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() || path == target_path {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();

            // 形式 A：舊版 schema v2 單載入器檔 {loader}_builds_cache.json（排除目標 loader_builds_cache.json）
            if lower.ends_with("_builds_cache.json") && lower != "loader_builds_cache.json" {
                let slug = lower.trim_end_matches("_builds_cache.json");
                if let Some(loader) = loader_from_slug(slug) {
                    match SafeFileSystem::read_bytes_bounded(&path, MAX_CACHE_BYTES) {
                        Ok(raw) => {
                            let content = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw);
                            match serde_json::from_slice::<LegacySingleLoaderBuildsFile>(content) {
                                Ok(legacy) => {
                                    for (mc_key, bucket) in legacy.by_mc_version {
                                        merge_bucket_into_unified(
                                            &mut unified,
                                            loader,
                                            Some(&mc_key),
                                            bucket.versions,
                                            bucket.updated_at_epoch_secs,
                                        );
                                    }
                                    migrated_files += 1;
                                    dirty = true;
                                    legacy_paths.push(path);
                                }
                                Err(err) => {
                                    AppLogger::warn_with_detail(
                                        "version_cache",
                                        format!(
                                            "舊版快取檔解析失敗，已保留未刪除 ({})",
                                            path.display()
                                        ),
                                        &err,
                                    );
                                }
                            }
                        }
                        Err(err) => {
                            AppLogger::warn_with_detail(
                                "version_cache",
                                format!("讀取舊版快取檔失敗，已保留未刪除 ({})", path.display()),
                                &err,
                            );
                        }
                    }
                }
                continue;
            }

            // 形式 B：更早期分散檔 loader_builds_{loader}_{mc}.json
            if lower.starts_with("loader_builds_") && lower.ends_with(".json") {
                let inner = &lower["loader_builds_".len()..lower.len() - ".json".len()];
                if let Some((slug, mc_key)) = inner.split_once('_')
                    && let Some(loader) = loader_from_slug(slug)
                {
                    let loaded = load_cached_versions(&path);
                    let file_epoch = fs::metadata(&path)
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map_or_else(now_epoch_secs, |d| d.as_secs());
                    if !loaded.is_empty() {
                        merge_bucket_into_unified(
                            &mut unified,
                            loader,
                            Some(mc_key),
                            loaded,
                            file_epoch,
                        );
                        migrated_files += 1;
                        dirty = true;
                        legacy_paths.push(path);
                    } else {
                        AppLogger::warn(
                            "version_cache",
                            format!(
                                "舊版分散快取檔內容為空或無法解析，已保留未刪除 ({})",
                                path.display()
                            ),
                        );
                    }
                }
            }
        }
    }

    if dirty {
        if let Err(err) = save_unified_builds(&target_path, &unified) {
            AppLogger::warn(
                "version_cache",
                format!(
                    "整併載入器建置快取寫入失敗 ({})：{err}",
                    target_path.display()
                ),
            );
        } else {
            for old_path in &legacy_paths {
                if let Err(err) = fs::remove_file(old_path) {
                    AppLogger::warn(
                        "version_cache",
                        format!("清理舊版快取檔失敗 ({})：{err}", old_path.display()),
                    );
                }
            }
            if migrated_files > 0 {
                AppLogger::info(
                    "version_cache",
                    format!(
                        "已自動將 {migrated_files} 份舊版載入器建置快取整併至單一檔案（Fabric/Quilt 已改為跨 MC 通用清單）：{}",
                        target_path.display()
                    ),
                );
            }
        }
    }

    if !already_migrated && let Ok(mut guard) = MIGRATED_CACHE_DIRS.write() {
        guard.insert(cache_dir.to_path_buf());
    }
    unified
}
