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

pub(super) fn load_and_migrate_unified_builds(cache_dir: &Path) -> UnifiedLoaderBuildsFile {
    let target_path = unified_loader_builds_cache_path(cache_dir);
    let mut unified = load_unified_or_default(&target_path);

    let mut dirty = flatten_universal_buckets(&mut unified);

    let already_migrated = MIGRATED_CACHE_DIRS
        .read()
        .is_ok_and(|g| g.contains(cache_dir));
    let (migrated_files, legacy_paths) = if already_migrated {
        (0, Vec::new())
    } else {
        migrate_legacy_files_in_dir(cache_dir, &target_path, &mut unified)
    };
    if migrated_files > 0 {
        dirty = true;
    }

    if dirty {
        persist_and_cleanup_migrated(&target_path, &unified, &legacy_paths, migrated_files);
    }

    if !already_migrated && let Ok(mut guard) = MIGRATED_CACHE_DIRS.write() {
        guard.insert(cache_dir.to_path_buf());
    }
    unified
}

fn empty_unified_builds() -> UnifiedLoaderBuildsFile {
    UnifiedLoaderBuildsFile {
        schema_version: default_unified_schema_version(),
        universal: BTreeMap::new(),
        by_mc_version: BTreeMap::new(),
    }
}

fn load_unified_or_default(target_path: &Path) -> UnifiedLoaderBuildsFile {
    if !target_path.is_file() {
        return empty_unified_builds();
    }
    match SafeFileSystem::read_bytes_bounded(target_path, MAX_CACHE_BYTES) {
        Ok(raw) => {
            let content = SafeFileSystem::strip_utf8_bom(&raw);
            serde_json::from_slice::<UnifiedLoaderBuildsFile>(content).unwrap_or_else(|err| {
                AppLogger::warn(
                    "version_cache",
                    format!(
                        "Failed to parse unified builds cache ({}); reinitializing: {err}",
                        target_path.display()
                    ),
                );
                empty_unified_builds()
            })
        }
        Err(err) => {
            AppLogger::warn(
                "version_cache",
                format!(
                    "Failed to read unified builds cache ({}): {err}",
                    target_path.display()
                ),
            );
            empty_unified_builds()
        }
    }
}

fn flatten_universal_buckets(unified: &mut UnifiedLoaderBuildsFile) -> bool {
    let mut dirty = false;
    for universal_slug in ["fabric", "quilt"] {
        if let Some(old_map) = unified.by_mc_version.remove(universal_slug)
            && let Some(loader) = loader_from_slug(universal_slug)
        {
            for (_, bucket) in old_map {
                merge_bucket_into_unified(
                    unified,
                    loader,
                    None,
                    bucket.versions,
                    bucket.updated_at_epoch_secs,
                );
            }
            dirty = true;
        }
    }
    dirty
}

fn migrate_legacy_files_in_dir(
    cache_dir: &Path,
    target_path: &Path,
    unified: &mut UnifiedLoaderBuildsFile,
) -> (usize, Vec<PathBuf>) {
    let mut legacy_paths: Vec<PathBuf> = Vec::new();
    let mut migrated_files = 0usize;
    let Ok(entries) = fs::read_dir(cache_dir) else {
        return (0, legacy_paths);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || path == target_path {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();

        if lower.ends_with("_builds_cache.json") && lower != "loader_builds_cache.json" {
            let slug = lower.trim_end_matches("_builds_cache.json");
            if let Some(loader) = loader_from_slug(slug) {
                match SafeFileSystem::read_bytes_bounded(&path, MAX_CACHE_BYTES) {
                    Ok(raw) => {
                        let content = SafeFileSystem::strip_utf8_bom(&raw);
                        match serde_json::from_slice::<LegacySingleLoaderBuildsFile>(content) {
                            Ok(legacy) => {
                                for (mc_key, bucket) in legacy.by_mc_version {
                                    merge_bucket_into_unified(
                                        unified,
                                        loader,
                                        Some(&mc_key),
                                        bucket.versions,
                                        bucket.updated_at_epoch_secs,
                                    );
                                }
                                migrated_files += 1;
                                legacy_paths.push(path);
                            }
                            Err(err) => {
                                AppLogger::warn_with_detail(
                                    "version_cache",
                                    format!(
                                        "Failed to parse legacy cache file; keeping original ({})",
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
                            format!(
                                "Failed to read legacy cache file; keeping original ({})",
                                path.display()
                            ),
                            &err,
                        );
                    }
                }
            }
            continue;
        }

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
                    merge_bucket_into_unified(unified, loader, Some(mc_key), loaded, file_epoch);
                    migrated_files += 1;
                    legacy_paths.push(path);
                } else {
                    AppLogger::warn(
                        "version_cache",
                        format!(
                            "Legacy split cache file is empty or unreadable; keeping original ({})",
                            path.display()
                        ),
                    );
                }
            }
        }
    }
    (migrated_files, legacy_paths)
}

fn persist_and_cleanup_migrated(
    target_path: &Path,
    unified: &UnifiedLoaderBuildsFile,
    legacy_paths: &[PathBuf],
    migrated_files: usize,
) {
    if let Err(err) = save_unified_builds(target_path, unified) {
        AppLogger::warn(
            "version_cache",
            format!(
                "Failed to write consolidated loader builds cache ({}): {err}",
                target_path.display()
            ),
        );
        return;
    }
    for old_path in legacy_paths {
        if let Err(err) = fs::remove_file(old_path) {
            AppLogger::warn(
                "version_cache",
                format!(
                    "Failed to remove legacy cache file ({}): {err}",
                    old_path.display()
                ),
            );
        }
    }
    if migrated_files > 0 {
        AppLogger::info(
            "version_cache",
            format!(
                "Consolidated {migrated_files} legacy loader build caches into unified file (Fabric/Quilt shared across MC versions): {}",
                target_path.display()
            ),
        );
    }
}
