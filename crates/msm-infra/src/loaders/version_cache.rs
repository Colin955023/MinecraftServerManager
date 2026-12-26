//! 版本清單雙層快取（記憶體 + Cache\versions\*_versions_cache.json / loader_builds_cache.json，12 小時 TTL）。
//!
//! 所有載入器的建置版本統一儲存於單一 `loader_builds_cache.json`（schema v3）：
//! - **Fabric / Quilt**：載入器版本通用於所有支援的 Minecraft 版本（1.14+），存放於 `universal` 扁平清單，不依 MC 版本重複分桶。
//! - **Paper / Forge / NeoForge**：依 Minecraft 版本分桶存放於 `by_mc_version`。
//! - 啟動與讀取時若偵測到舊版 `{loader}_builds_cache.json` 或 `loader_builds_{loader}_{mc}.json`，會自動合併排序並清理舊檔。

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

/// 單一快取版本條目（相容於 JSON 陣列格式與舊版 PascalCase／camelCase 欄位）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedLoaderVersion {
    #[serde(alias = "Version")]
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "Url")]
    pub url: Option<String>,
    #[serde(default, alias = "Stable")]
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
    /// 載入器版本類型標註（例如 Forge 的 recommended / latest / recommended+latest，或 NeoForge 的 stable / prerelease）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
}

/// 統一載入器建置版本快取檔結構（loader_builds_cache.json，schema v3）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct UnifiedLoaderBuildsFile {
    #[serde(default = "default_unified_schema_version")]
    pub(super) schema_version: u32,
    /// 通用型載入器（Fabric / Quilt）的扁平版本清單，不依 MC 版本分桶。
    #[serde(default)]
    pub(super) universal: BTreeMap<String, ConsolidatedMcBuildBucket>,
    /// 需依 MC 版本分桶的載入器（Paper / Forge / NeoForge）：loader -> mc_version -> bucket。
    #[serde(default)]
    pub(super) by_mc_version: BTreeMap<String, BTreeMap<String, ConsolidatedMcBuildBucket>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ConsolidatedMcBuildBucket {
    #[serde(default)]
    pub(super) updated_at_epoch_secs: u64,
    #[serde(default)]
    pub(super) versions: Vec<CachedLoaderVersion>,
}

pub(super) const fn default_unified_schema_version() -> u32 {
    3
}

/// 判斷該載入器的建置版本是否跨 Minecraft 版本通用（Fabric / Quilt 通用 1.14+，不需依 MC 版本分桶）。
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

/// 比較兩個版本字串（由新到舊：數字與 FlexVersion 優先，退回字典序）。
pub fn compare_version_desc(a: &str, b: &str) -> Ordering {
    if let (Ok(na), Ok(nb)) = (a.trim().parse::<u64>(), b.trim().parse::<u64>()) {
        return nb.cmp(&na);
    }
    match msm_domain::compare_mod_versions(b, a) {
        Ordering::Equal => b.cmp(a),
        other => other,
    }
}

/// 將版本條目去重並依版本號碼由新到舊排序。
pub(super) fn sort_and_dedup_cached_versions(versions: &mut Vec<CachedLoaderVersion>) {
    let mut seen = HashSet::new();
    versions.retain(|v| {
        let key = v.version.trim().to_ascii_lowercase();
        !key.is_empty() && seen.insert(key)
    });
    versions.sort_unstable_by(|a, b| compare_version_desc(&a.version, &b.version));
}

/// 判斷是否為正式 Minecraft 版本號碼（例如 1.21.4、1.20），排除快照／預發布／RC。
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

/// 官方原版 server.jar 自 1.2.5 起提供下載。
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
    match slug.trim().to_ascii_lowercase().as_str() {
        "paper" => Some(LoaderKind::Paper),
        "vanilla" => Some(LoaderKind::Vanilla),
        "fabric" => Some(LoaderKind::Fabric),
        "quilt" => Some(LoaderKind::Quilt),
        "forge" => Some(LoaderKind::Forge),
        "neoforge" => Some(LoaderKind::NeoForge),
        _ => None,
    }
}

/// 取得指定載入器的 MC 版本快取檔路徑。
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

/// 取得所有載入器共用的單一合併建置版本快取檔路徑（loader_builds_cache.json）。
pub fn unified_loader_builds_cache_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join("loader_builds_cache.json")
}

/// 保留公開 API 相容：統一指向 `loader_builds_cache.json`。
pub fn consolidated_loader_builds_cache_path(cache_dir: &Path, _loader: LoaderKind) -> PathBuf {
    unified_loader_builds_cache_path(cache_dir)
}

/// 判斷磁碟快取檔是否在 12 小時有效期限內。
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

/// 讀取磁碟 JSON 快取；檔案不存在或損毀時回傳空清單並記錄警告。
pub fn load_cached_versions(path: &Path) -> Vec<CachedLoaderVersion> {
    if !path.is_file() {
        return Vec::new();
    }
    match SafeFileSystem::read_bytes_bounded(path, MAX_CACHE_BYTES) {
        Ok(bytes) => {
            let content = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
            if let Ok(mut parsed) = serde_json::from_slice::<Vec<CachedLoaderVersion>>(content) {
                sort_and_dedup_cached_versions(&mut parsed);
                return parsed;
            }
            // 向下相容：舊版 C# 可能以純字串陣列保存版本清單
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
                format!("解析版本快取失敗 ({})：格式不相容", path.display()),
            );
            Vec::new()
        }
        Err(err) => {
            AppLogger::warn(
                "version_cache",
                format!("讀取版本快取失敗 ({})：{err}", path.display()),
            );
            Vec::new()
        }
    }
}

/// 以原子寫入儲存版本快取 JSON（寫入前自動去重並依版本由新到舊排序）。
pub fn save_cached_versions(path: &Path, versions: &[CachedLoaderVersion]) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        let _ = SafeFileSystem::resolve_stable_directory(parent, true);
    }
    let mut normalized = versions.to_vec();
    sort_and_dedup_cached_versions(&mut normalized);
    let json = serde_json::to_vec(&normalized)
        .map_err(|e| CoreError::config(format!("序列化版本快取失敗：{e}")))?;
    SafeFileSystem::write_atomic(path, &json)
}

static UNIFIED_BUILDS_FILE_LOCK: LazyLock<std::sync::Mutex<()>> =
    LazyLock::new(|| std::sync::Mutex::new(()));

/// 讀取指定載入器的 MC 版本快取（記憶體 → 磁碟）；allow_stale 為 true 時即使過期也回傳。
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

/// 寫入指定載入器的 MC 版本快取（同步更新記憶體與磁碟）。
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
                    format!("寫入版本快取失敗 ({})：{err}", path.display()),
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
        .map_err(|e| CoreError::config(format!("序列化統一建置快取失敗：{e}")))?;
    SafeFileSystem::write_atomic(path, &json)
}

/// 啟動時批次掃描並整合所有載入器的舊版分散建置快取檔至單一 `loader_builds_cache.json`。
pub fn consolidate_all_legacy_loader_caches(cache_dir: &Path) {
    if !cache_dir.is_dir() {
        return;
    }
    let _ = load_and_migrate_unified_builds(cache_dir);
}

/// 依 `channel` 標註格式化 UI 下拉選單顯示文字（例如 `47.2.0（建議）`、`66.1.13（建議／最新）`）。
pub fn format_loader_version_display(entry: &CachedLoaderVersion) -> String {
    match entry.channel.as_deref() {
        Some("recommended+latest") => format!("{}（建議／最新）", entry.version),
        Some("recommended") => format!("{}（建議）", entry.version),
        Some("latest") => format!("{}（最新）", entry.version),
        Some("stable") => format!("{}（穩定）", entry.version),
        Some("prerelease") => format!("{}（預發行）", entry.version),
        _ => entry.version.clone(),
    }
}

/// 去除 UI 下拉選單顯示文字的 `（...）` 標籤，還原為純載入器版本號碼。
pub fn strip_loader_version_label(display: &str) -> &str {
    let trimmed = display.trim();
    if let Some((ver, _)) = trimmed.split_once('（') {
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
    // 取得鎖後再次確認，避免多執行緒重複讀取與寫入整份統一快取。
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

/// 讀取指定 (loader, mc_version) 的載入器建置版本快取條目（含 `channel` 與 `stable` 標註）。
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

/// 讀取指定 (loader, mc_version) 的載入器建置版本磁碟快取條目（允許過期，不寫回記憶體快取，供離線／遠端失敗備援）。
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

/// 讀取指定 (loader, mc_version) 的載入器建置版本快取（記憶體 → 統一磁碟 JSON）。
/// Fabric 與 Quilt 為跨 MC 通用清單，會忽略 `mc_version` 直接命中通用快取。
pub fn read_loader_versions_memory(
    cache_dir: &Path,
    loader: LoaderKind,
    mc_version: &str,
) -> Option<Vec<String>> {
    read_loader_build_entries_memory(cache_dir, loader, mc_version)
        .map(|items| items.into_iter().map(|v| v.version).collect())
}

/// 寫入指定 (loader, mc_version) 的載入器建置版本快取（記憶體 + 統一磁碟 JSON）。
/// Fabric 與 Quilt 統一寫入 `universal`，不依 MC 版本重複儲存。
pub fn write_loader_versions_memory(
    cache_dir: &Path,
    loader: LoaderKind,
    mc_version: &str,
    versions: &[String],
) {
    let universal = is_universal_loader_builds(loader);
    let mc_trimmed = mc_version.trim();
    let entries: Vec<CachedLoaderVersion> = versions
        .iter()
        .filter(|v| !v.trim().is_empty())
        .map(|v| CachedLoaderVersion {
            version: v.trim().to_owned(),
            url: None,
            stable: true,
            build: None,
            sha256: None,
            minecraft_version: (!universal && !mc_trimmed.is_empty())
                .then(|| mc_trimmed.to_owned()),
            java_major: None,
            channel: None,
        })
        .collect();
    write_loader_build_entries_memory(cache_dir, loader, mc_version, &entries);
}

/// 寫入含 `stable`／`channel` 標註的載入器建置版本快取（記憶體 + 統一磁碟 JSON）。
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
                "寫入統一載入器建置快取失敗 ({})：{err}",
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
