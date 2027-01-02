use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use msm_core::{CoreError, CoreResult};
use msm_domain::LoaderKind;
use serde::{Deserialize, Serialize};

use crate::fs::SafeFileSystem;
use crate::logging::AppLogger;

use super::version_cache_migration::load_and_migrate_unified_builds;

const CACHE_TTL_SECS: u64 = 12 * 60 * 60;
pub(super) const MAX_CACHE_BYTES: u64 = 16 * 1024 * 1024;
const UNIVERSAL_MC_KEY: &str = "*";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedLoaderVersion {
    #[serde(alias = "Version")]
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "Url")]
    pub url: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::deserialize_null_default",
        alias = "Stable"
    )]
    pub stable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "Build")]
    pub build: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "Sha256")]
    pub sha256: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "MinecraftVersion",
        alias = "minecraftVersion"
    )]
    pub minecraft_version: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "JavaMajor",
        alias = "javaMajor"
    )]
    pub java_major: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct UnifiedLoaderBuildsFile {
    #[serde(default = "default_unified_schema_version")]
    pub(super) schema_version: u32,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub(super) universal: BTreeMap<String, ConsolidatedMcBuildBucket>,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub(super) by_mc_version: BTreeMap<String, BTreeMap<String, ConsolidatedMcBuildBucket>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ConsolidatedMcBuildBucket {
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub(super) updated_at_epoch_secs: u64,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub(super) versions: Vec<CachedLoaderVersion>,
}

pub(super) const fn default_unified_schema_version() -> u32 {
    3
}

pub const fn is_universal_loader_builds(loader: LoaderKind) -> bool {
    matches!(loader, LoaderKind::Fabric | LoaderKind::Quilt)
}

#[derive(Debug, Clone)]
struct MemoryCacheEntry {
    expires_at_epoch_secs: u64,
    versions: Vec<CachedLoaderVersion>,
}

type LoaderCacheKey = (PathBuf, LoaderKind, String);

static MEMORY_MC_CACHE: LazyLock<RwLock<HashMap<PathBuf, MemoryCacheEntry>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));
static MEMORY_LOADER_CACHE: LazyLock<RwLock<HashMap<LoaderCacheKey, MemoryCacheEntry>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));
static MEMORY_UNIFIED_CACHE: LazyLock<RwLock<HashMap<PathBuf, UnifiedLoaderBuildsFile>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));
static MC_VERSIONS_FILE_LOCK: LazyLock<std::sync::Mutex<()>> =
    LazyLock::new(|| std::sync::Mutex::new(()));

pub(super) fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs()
}

pub fn compare_version_desc(a: &str, b: &str) -> Ordering {
    if let (Ok(na), Ok(nb)) = (a.trim().parse::<u64>(), b.trim().parse::<u64>()) {
        return nb.cmp(&na);
    }
    match msm_domain::compare_mod_versions(b, a) {
        Ordering::Equal => b.cmp(a),
        other => other,
    }
}

pub(super) fn sort_and_dedup_cached_versions(versions: &mut Vec<CachedLoaderVersion>) {
    let mut seen = HashSet::new();
    versions.retain(|v| {
        let key = v.version.trim().to_ascii_lowercase();
        !key.is_empty() && seen.insert(key)
    });
    versions.sort_unstable_by(|a, b| compare_version_desc(&a.version, &b.version));
}

pub fn is_official_release_version(version: &str) -> bool {
    let v = version.trim();
    if v.is_empty() {
        return false;
    }
    let parts: Vec<&str> = v.split('.').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return false;
    }
    parts
        .iter()
        .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

pub fn has_official_server_jar(version: &str) -> bool {
    let parts: Vec<u32> = version
        .trim()
        .split('.')
        .filter_map(|p| p.parse::<u32>().ok())
        .collect();
    if parts.len() < 2 {
        return false;
    }
    let major = parts[0];
    let minor = parts[1];
    let patch = parts.get(2).copied().unwrap_or(0);
    major > 1 || (major == 1 && (minor > 2 || (minor == 2 && patch >= 5)))
}

pub(super) fn loader_slug(loader: LoaderKind) -> &'static str {
    match loader {
        LoaderKind::Paper => "paper",
        LoaderKind::Vanilla => "vanilla",
        LoaderKind::Fabric => "fabric",
        LoaderKind::Quilt => "quilt",
        LoaderKind::Forge => "forge",
        LoaderKind::NeoForge => "neoforge",
        LoaderKind::Unknown => "unknown",
    }
}

pub(super) fn loader_from_slug(slug: &str) -> Option<LoaderKind> {
    LoaderKind::parse(slug).filter(|k| *k != LoaderKind::Unknown)
}

pub fn mc_versions_cache_path(cache_dir: &Path, loader: LoaderKind) -> PathBuf {
    let name = match loader {
        LoaderKind::Paper => "paper_mc_versions_cache.json",
        LoaderKind::Vanilla => "mc_versions_cache.json",
        LoaderKind::Fabric => "fabric_versions_cache.json",
        LoaderKind::Quilt => "quilt_versions_cache.json",
        LoaderKind::Forge => "forge_versions_cache.json",
        LoaderKind::NeoForge => "neoforge_versions_cache.json",
        LoaderKind::Unknown => "unknown_versions_cache.json",
    };
    cache_dir.join(name)
}

pub fn unified_loader_builds_cache_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join("loader_builds_cache.json")
}

pub fn is_cache_file_fresh(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    SystemTime::now()
        .duration_since(modified)
        .is_ok_and(|age| age.as_secs() < CACHE_TTL_SECS)
}

pub fn load_cached_versions(path: &Path) -> Vec<CachedLoaderVersion> {
    if !path.is_file() {
        return Vec::new();
    }
    match SafeFileSystem::read_bytes_bounded(path, MAX_CACHE_BYTES) {
        Ok(bytes) => {
            let content = SafeFileSystem::strip_utf8_bom(&bytes);
            if let Ok(mut parsed) = serde_json::from_slice::<Vec<CachedLoaderVersion>>(content) {
                sort_and_dedup_cached_versions(&mut parsed);
                return parsed;
            }
            if let Ok(strings) = serde_json::from_slice::<Vec<String>>(content) {
                let mut converted: Vec<CachedLoaderVersion> = strings
                    .into_iter()
                    .filter(|s| !s.trim().is_empty())
                    .map(|v| CachedLoaderVersion {
                        version: v.trim().to_owned(),
                        url: None,
                        stable: true,
                        build: None,
                        sha256: None,
                        minecraft_version: None,
                        java_major: None,
                        channel: None,
                    })
                    .collect();
                sort_and_dedup_cached_versions(&mut converted);
                return converted;
            }
            AppLogger::warn(
                "version_cache",
                format!(
                    "Failed to parse version cache ({}): incompatible format",
                    path.display()
                ),
            );
            Vec::new()
        }
        Err(err) => {
            AppLogger::warn(
                "version_cache",
                format!("Failed to read version cache ({}): {err}", path.display()),
            );
            Vec::new()
        }
    }
}

pub fn save_cached_versions(path: &Path, versions: &[CachedLoaderVersion]) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        let _ = SafeFileSystem::resolve_stable_directory(parent, true);
    }
    let mut normalized = versions.to_vec();
    sort_and_dedup_cached_versions(&mut normalized);
    let json = serde_json::to_vec(&normalized)
        .map_err(|e| CoreError::config(format!("Failed to serialize version cache: {e}")))?;
    SafeFileSystem::write_atomic(path, &json)
}

static UNIFIED_BUILDS_FILE_LOCK: LazyLock<std::sync::Mutex<()>> =
    LazyLock::new(|| std::sync::Mutex::new(()));

pub fn read_mc_versions_cache(
    cache_dir: &Path,
    loader: LoaderKind,
    allow_stale: bool,
) -> Option<Vec<CachedLoaderVersion>> {
    let path = mc_versions_cache_path(cache_dir, loader);
    let now = now_epoch_secs();
    if let Ok(guard) = MEMORY_MC_CACHE.read()
        && let Some(entry) = guard.get(&path)
        && (allow_stale || now < entry.expires_at_epoch_secs)
        && !entry.versions.is_empty()
    {
        return Some(entry.versions.clone());
    }

    if path.is_file() && (allow_stale || is_cache_file_fresh(&path)) {
        let loaded = load_cached_versions(&path);
        if !loaded.is_empty() {
            if !allow_stale && let Ok(mut guard) = MEMORY_MC_CACHE.write() {
                guard.insert(
                    path,
                    MemoryCacheEntry {
                        expires_at_epoch_secs: now + CACHE_TTL_SECS,
                        versions: loaded.clone(),
                    },
                );
            }
            return Some(loaded);
        }
    }
    None
}

pub fn write_mc_versions_cache(
    cache_dir: &Path,
    loader: LoaderKind,
    versions: &[CachedLoaderVersion],
) {
    let path = mc_versions_cache_path(cache_dir, loader);
    if !versions.is_empty() {
        let mut sorted = versions.to_vec();
        sort_and_dedup_cached_versions(&mut sorted);
        {
            let _guard = MC_VERSIONS_FILE_LOCK
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Err(err) = save_cached_versions(&path, &sorted) {
                AppLogger::warn(
                    "version_cache",
                    format!("Failed to write version cache ({}): {err}", path.display()),
                );
            }
        }
        if let Ok(mut guard) = MEMORY_MC_CACHE.write() {
            guard.insert(
                path,
                MemoryCacheEntry {
                    expires_at_epoch_secs: now_epoch_secs() + CACHE_TTL_SECS,
                    versions: sorted,
                },
            );
        }
    }
}

pub(super) fn save_unified_builds(path: &Path, data: &UnifiedLoaderBuildsFile) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        let _ = SafeFileSystem::resolve_stable_directory(parent, true);
    }

    let mut universal_out: BTreeMap<String, ConsolidatedMcBuildBucket> = BTreeMap::new();
    for (slug, bucket) in &data.universal {
        let needs_sort = bucket
            .versions
            .iter()
            .any(|v| v.minecraft_version.is_some())
            || bucket.versions.windows(2).any(|w| {
                compare_version_desc(&w[0].version, &w[1].version) != std::cmp::Ordering::Less
            });
        let sorted_versions = if needs_sort {
            let mut v = bucket.versions.clone();
            for item in &mut v {
                item.minecraft_version = None;
            }
            sort_and_dedup_cached_versions(&mut v);
            v
        } else {
            bucket.versions.clone()
        };
        universal_out.insert(
            slug.clone(),
            ConsolidatedMcBuildBucket {
                updated_at_epoch_secs: bucket.updated_at_epoch_secs,
                versions: sorted_versions,
            },
        );
    }

    let mut by_mc_out: BTreeMap<String, BTreeMap<String, ConsolidatedMcBuildBucket>> =
        BTreeMap::new();
    for (slug, mc_map) in &data.by_mc_version {
        let mut ordered_mc: BTreeMap<String, ConsolidatedMcBuildBucket> = BTreeMap::new();
        for (key, bucket) in mc_map {
            let needs_sort = bucket.versions.windows(2).any(|w| {
                compare_version_desc(&w[0].version, &w[1].version) != std::cmp::Ordering::Less
            });
            let sorted_versions = if needs_sort {
                let mut v = bucket.versions.clone();
                sort_and_dedup_cached_versions(&mut v);
                v
            } else {
                bucket.versions.clone()
            };
            ordered_mc.insert(
                key.clone(),
                ConsolidatedMcBuildBucket {
                    updated_at_epoch_secs: bucket.updated_at_epoch_secs,
                    versions: sorted_versions,
                },
            );
        }
        by_mc_out.insert(slug.clone(), ordered_mc);
    }

    let root = UnifiedLoaderBuildsFile {
        schema_version: default_unified_schema_version(),
        universal: universal_out,
        by_mc_version: by_mc_out,
    };
    let json = serde_json::to_vec(&root)
        .map_err(|e| CoreError::config(format!("Failed to serialize unified build cache: {e}")))?;
    SafeFileSystem::write_atomic(path, &json)
}

pub fn consolidate_all_legacy_loader_caches(cache_dir: &Path) {
    if !cache_dir.is_dir() {
        return;
    }
    let _ = load_and_migrate_unified_builds(cache_dir);
}

pub fn format_loader_version_display(entry: &CachedLoaderVersion) -> String {
    match entry.channel.as_deref() {
        Some("recommended+latest") => format!("{} (Recommended / Latest)", entry.version),
        Some("recommended") => format!("{} (Recommended)", entry.version),
        Some("latest") => format!("{} (Latest)", entry.version),
        Some("stable") => format!("{} (Stable)", entry.version),
        Some("prerelease") => format!("{} (Pre-release)", entry.version),
        _ => entry.version.clone(),
    }
}

pub fn strip_loader_version_label(display: &str) -> &str {
    let trimmed = display.trim();
    if let Some((ver, _)) = trimmed.split_once('（') {
        ver.trim()
    } else if let Some((ver, _)) = trimmed.split_once(" (") {
        ver.trim()
    } else {
        trimmed
    }
}

fn with_unified_builds_cached<R>(
    cache_dir: &Path,
    f: impl FnOnce(&UnifiedLoaderBuildsFile) -> R,
) -> R {
    let unified_key = PathBuf::from(cache_dir.to_string_lossy().to_ascii_lowercase());
    if let Ok(guard) = MEMORY_UNIFIED_CACHE.read()
        && let Some(cached) = guard.get(&unified_key)
    {
        return f(cached);
    }

    let _file_guard = UNIFIED_BUILDS_FILE_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Ok(guard) = MEMORY_UNIFIED_CACHE.read()
        && let Some(cached) = guard.get(&unified_key)
    {
        return f(cached);
    }
    let data = load_and_migrate_unified_builds(cache_dir);
    let out = f(&data);
    if let Ok(mut guard) = MEMORY_UNIFIED_CACHE.write() {
        guard.insert(unified_key, data);
    }
    out
}

fn lookup_unified_bucket<'a>(
    unified: &'a UnifiedLoaderBuildsFile,
    loader: LoaderKind,
    mc_version: &str,
) -> Option<&'a ConsolidatedMcBuildBucket> {
    let slug = loader_slug(loader);
    if is_universal_loader_builds(loader) {
        unified.universal.get(slug)
    } else {
        unified
            .by_mc_version
            .get(slug)
            .and_then(|m| m.get(mc_version.trim()))
    }
}

pub fn read_loader_build_entries_memory(
    cache_dir: &Path,
    loader: LoaderKind,
    mc_version: &str,
) -> Option<Vec<CachedLoaderVersion>> {
    let mem_mc_key = if is_universal_loader_builds(loader) {
        UNIVERSAL_MC_KEY.to_owned()
    } else {
        mc_version.trim().to_owned()
    };
    let key = (cache_dir.to_path_buf(), loader, mem_mc_key);
    let now = now_epoch_secs();
    if let Ok(guard) = MEMORY_LOADER_CACHE.read()
        && let Some(entry) = guard.get(&key)
        && now < entry.expires_at_epoch_secs
    {
        return Some(entry.versions.clone());
    }

    let fresh_bucket = with_unified_builds_cached(cache_dir, |unified| {
        let bucket = lookup_unified_bucket(unified, loader, mc_version)?;
        if bucket.versions.is_empty()
            || now.saturating_sub(bucket.updated_at_epoch_secs) >= CACHE_TTL_SECS
        {
            return None;
        }
        Some((bucket.updated_at_epoch_secs, bucket.versions.clone()))
    });

    if let Some((updated_at_epoch_secs, mut sorted)) = fresh_bucket {
        sort_and_dedup_cached_versions(&mut sorted);
        if let Ok(mut guard) = MEMORY_LOADER_CACHE.write() {
            guard.insert(
                key,
                MemoryCacheEntry {
                    expires_at_epoch_secs: updated_at_epoch_secs + CACHE_TTL_SECS,
                    versions: sorted.clone(),
                },
            );
        }
        return Some(sorted);
    }
    None
}

pub fn read_loader_build_entries_stale(
    cache_dir: &Path,
    loader: LoaderKind,
    mc_version: &str,
) -> Option<Vec<CachedLoaderVersion>> {
    let mut sorted = with_unified_builds_cached(cache_dir, |unified| {
        let bucket = lookup_unified_bucket(unified, loader, mc_version)?;
        if bucket.versions.is_empty() {
            return None;
        }
        Some(bucket.versions.clone())
    })?;
    sort_and_dedup_cached_versions(&mut sorted);
    Some(sorted)
}

pub fn write_loader_build_entries_memory(
    cache_dir: &Path,
    loader: LoaderKind,
    mc_version: &str,
    raw_entries: &[CachedLoaderVersion],
) {
    let universal = is_universal_loader_builds(loader);
    let mc_trimmed = mc_version.trim();
    let mem_mc_key = if universal {
        UNIVERSAL_MC_KEY.to_owned()
    } else {
        mc_trimmed.to_owned()
    };
    let key = (cache_dir.to_path_buf(), loader, mem_mc_key);
    let mut entries: Vec<CachedLoaderVersion> = raw_entries
        .iter()
        .filter(|e| !e.version.trim().is_empty())
        .cloned()
        .collect();
    for entry in &mut entries {
        entry.version = entry.version.trim().to_owned();
        if universal {
            entry.minecraft_version = None;
        } else if entry.minecraft_version.is_none() && !mc_trimmed.is_empty() {
            entry.minecraft_version = Some(mc_trimmed.to_owned());
        }
    }
    sort_and_dedup_cached_versions(&mut entries);
    if entries.is_empty() {
        return;
    }

    let now = now_epoch_secs();
    let unified_key = PathBuf::from(cache_dir.to_string_lossy().to_ascii_lowercase());
    let _file_guard = UNIFIED_BUILDS_FILE_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut unified = if let Ok(guard) = MEMORY_UNIFIED_CACHE.read()
        && let Some(cached) = guard.get(&unified_key)
    {
        cached.clone()
    } else {
        load_and_migrate_unified_builds(cache_dir)
    };
    let slug = loader_slug(loader).to_owned();
    if universal {
        unified.universal.insert(
            slug,
            ConsolidatedMcBuildBucket {
                updated_at_epoch_secs: now,
                versions: entries.clone(),
            },
        );
    } else {
        unified.by_mc_version.entry(slug).or_default().insert(
            mc_trimmed.to_owned(),
            ConsolidatedMcBuildBucket {
                updated_at_epoch_secs: now,
                versions: entries.clone(),
            },
        );
    }

    let target_path = unified_loader_builds_cache_path(cache_dir);
    if let Err(err) = save_unified_builds(&target_path, &unified) {
        AppLogger::warn(
            "version_cache",
            format!(
                "Failed to write unified loader builds cache ({}): {err}",
                target_path.display()
            ),
        );
    }
    if let Ok(mut guard) = MEMORY_UNIFIED_CACHE.write() {
        guard.insert(unified_key, unified);
    }
    if let Ok(mut guard) = MEMORY_LOADER_CACHE.write() {
        guard.insert(
            key,
            MemoryCacheEntry {
                expires_at_epoch_secs: now + CACHE_TTL_SECS,
                versions: entries,
            },
        );
    }
}
