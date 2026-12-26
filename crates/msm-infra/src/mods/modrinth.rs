//! Modrinth API 模型、安全來源白名單與模組相依規劃器。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use msm_core::{CoreError, CoreResult, DownloadExpectation, HashAlgorithm, HttpPort};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::fs::SafeFileSystem;
use crate::http::HttpDownloadClient;

/// Modrinth 官方主機白名單。
pub const MODRINTH_ALLOWED_HOSTS: &[&str] = &["api.modrinth.com", "cdn.modrinth.com"];
const MODRINTH_USER_AGENT: &str = "MinecraftServerManager/3.0";
const MAX_API_JSON_BYTES: u64 = 16 * 1024 * 1024;
const MAX_MOD_JAR_BYTES: u64 = 256 * 1024 * 1024;

/// 相依關係類型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DependencyKind {
    Required,
    Optional,
    Incompatible,
    Embedded,
}

/// 單筆相依宣告。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModDependencyRef {
    pub project_id: String,
    #[serde(default)]
    pub version_id: Option<String>,
    pub dependency_type: DependencyKind,
}

/// Modrinth 搜尋結果摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModrinthProjectHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub server_side: String,
}

/// Modrinth 單一檔案下載資訊。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModrinthVersionFile {
    pub filename: String,
    pub url: String,
    pub sha512: Option<String>,
    pub size: u64,
    pub primary: bool,
}

/// Modrinth 專案版本資訊。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModrinthVersionInfo {
    pub id: String,
    #[serde(default)]
    pub project_id: String,
    pub version_number: String,
    pub name: String,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub files: Vec<ModrinthVersionFile>,
    #[serde(default)]
    pub dependencies: Vec<ModDependencyRef>,
}

/// 解析 Modrinth /v2/search 回應 JSON。
pub fn parse_modrinth_search_hits(json: &str) -> CoreResult<Vec<ModrinthProjectHit>> {
    let root: Value = serde_json::from_str(json)
        .map_err(|e| CoreError::http(format!("解析 Modrinth 搜尋結果失敗：{e}")))?;
    let hits = root
        .get("hits")
        .and_then(Value::as_array)
        .ok_or_else(|| CoreError::http("Modrinth 搜尋回應缺少 hits 陣列"))?;
    let mut out = Vec::with_capacity(hits.len());
    for item in hits {
        let Some(project_id) = item.get("project_id").and_then(Value::as_str) else {
            continue;
        };
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or(project_id);
        out.push(ModrinthProjectHit {
            project_id: project_id.to_owned(),
            slug: item
                .get("slug")
                .and_then(Value::as_str)
                .unwrap_or(project_id)
                .to_owned(),
            title: title.to_owned(),
            description: item
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            author: item
                .get("author")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            downloads: item.get("downloads").and_then(Value::as_u64).unwrap_or(0),
            server_side: item
                .get("server_side")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
        });
    }
    Ok(out)
}

/// 從單一 Modrinth 版本 JSON 物件解析 `ModrinthVersionInfo`。
pub fn parse_modrinth_version_value(item: &Value) -> Option<ModrinthVersionInfo> {
    let id = item.get("id").and_then(Value::as_str)?;
    let files: Vec<ModrinthVersionFile> = item
        .get("files")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|f| {
                    let filename = f.get("filename")?.as_str()?.to_owned();
                    let url = f.get("url")?.as_str()?.to_owned();
                    let sha512 = f
                        .get("hashes")
                        .and_then(|h| h.get("sha512"))
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    Some(ModrinthVersionFile {
                        filename,
                        url,
                        sha512,
                        size: f.get("size").and_then(Value::as_u64).unwrap_or(0),
                        primary: f.get("primary").and_then(Value::as_bool).unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    if files.is_empty() {
        return None;
    }
    Some(ModrinthVersionInfo {
        id: id.to_owned(),
        project_id: item
            .get("project_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        version_number: item
            .get("version_number")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        name: item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        game_versions: item
            .get("game_versions")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        loaders: item
            .get("loaders")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        files,
        dependencies: item
            .get("dependencies")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|d| {
                        let project_id = d.get("project_id")?.as_str()?.to_owned();
                        let kind = match d.get("dependency_type")?.as_str()? {
                            "required" => DependencyKind::Required,
                            "optional" => DependencyKind::Optional,
                            "incompatible" => DependencyKind::Incompatible,
                            "embedded" => DependencyKind::Embedded,
                            _ => return None,
                        };
                        let version_id = d
                            .get("version_id")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned);
                        Some(ModDependencyRef {
                            project_id,
                            version_id,
                            dependency_type: kind,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
    })
}

/// 解析 Modrinth /v2/project/{id}/version 回應 JSON。
pub fn parse_modrinth_versions(json: &str) -> CoreResult<Vec<ModrinthVersionInfo>> {
    let items: Vec<Value> = serde_json::from_str(json)
        .map_err(|e| CoreError::http(format!("解析 Modrinth 版本清單失敗：{e}")))?;
    Ok(items
        .iter()
        .filter_map(parse_modrinth_version_value)
        .collect())
}

/// URL query 元件編碼（複用 `url::form_urlencoded`，空白統一轉為 `%20`）。
fn encode_query_component(raw: &str) -> String {
    url::form_urlencoded::byte_serialize(raw.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

/// Modrinth 專案分頁搜尋請求參數。
pub struct ModrinthSearchRequest<'a> {
    pub query: &'a str,
    pub loader_slug: &'a str,
    pub mc_version: &'a str,
    pub project_type: &'a str,
    pub sort_index: &'a str,
    pub offset: usize,
    pub limit: usize,
}

/// 統一產生 Modrinth API 查詢用的載入器清單（`quilt` 同時相容 `fabric`，安裝／版本選擇與更新檢查共用同一規則）。
pub fn effective_loaders_for_query(loader_slug: &str) -> Vec<&'static str> {
    match loader_slug.trim().to_ascii_lowercase().as_str() {
        "" => Vec::new(),
        "quilt" => vec!["quilt", "fabric"],
        "fabric" => vec!["fabric"],
        "forge" => vec!["forge"],
        "neoforge" => vec!["neoforge"],
        "paper" => vec!["paper"],
        "spigot" => vec!["spigot"],
        "purpur" => vec!["purpur"],
        "velocity" => vec!["velocity"],
        "waterfall" => vec!["waterfall"],
        "bungeecord" => vec!["bungeecord"],
        _ => Vec::new(),
    }
}

/// 建立 Modrinth `/v2/search` facets JSON：展開 Quilt 相容 Fabric，並使用官方 `environment` 排除純用戶端／純單人專案。
pub fn build_modrinth_search_facets(
    loader_slug: &str,
    mc_version: &str,
    project_type: &str,
) -> String {
    let mut facets: Vec<Vec<String>> = Vec::new();
    if !project_type.trim().is_empty() {
        facets.push(vec![format!("project_type:{}", project_type.trim())]);
    }
    let loaders = effective_loaders_for_query(loader_slug);
    if !loaders.is_empty() {
        facets.push(loaders.iter().map(|l| format!("categories:{l}")).collect());
    } else if !loader_slug.trim().is_empty() {
        facets.push(vec![format!(
            "categories:{}",
            loader_slug.trim().to_ascii_lowercase()
        )]);
    }
    if !mc_version.trim().is_empty() {
        facets.push(vec![format!("versions:{}", mc_version.trim())]);
    }
    // 排除官方標記僅限用戶端／單人模式的專案，降低誤裝純用戶端模組至伺服器的風險。
    if matches!(project_type.trim(), "" | "mod" | "modpack") {
        facets.push(vec!["environment!=client_only".to_owned()]);
        facets.push(vec!["environment!=singleplayer_only".to_owned()]);
    }
    serde_json::to_string(&facets).unwrap_or_else(|_| "[]".to_owned())
}

/// 判斷模組版本更新是否屬於跨主版本升級（跳過 `mc1.20.1-` / `1.20.1-` 等 MC 版本前綴後比較首段主版號）。
pub fn detect_major_version_jump(current: &str, latest: &str) -> bool {
    let (Some(cur_maj), Some(lat_maj)) = (
        extract_mod_major_version(current),
        extract_mod_major_version(latest),
    ) else {
        return false;
    };
    lat_maj > cur_maj
}

fn extract_mod_major_version(raw: &str) -> Option<u64> {
    let cleaned = raw
        .trim()
        .trim_start_matches(['v', 'V'])
        .split('+')
        .next()
        .unwrap_or("")
        .trim();
    // 先拆出所有 `-` / `_` 區段，略過明顯是 Minecraft 版本前綴（例如 `1.20.1`、`mc1.20.1`、`forge`、`neoforge`、`fabric`）。
    let parts: Vec<&str> = cleaned
        .split(['-', '_'])
        .filter(|s| !s.is_empty())
        .collect();
    let candidate = if parts.len() >= 2 {
        parts
            .iter()
            .copied()
            .find(|p| {
                let lower = p.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "forge" | "neoforge" | "fabric" | "quilt" | "mc" | "release" | "beta" | "alpha"
                ) || lower.starts_with("mc1.")
                    || lower.starts_with("mc26.")
                {
                    return false;
                }
                if (lower.starts_with("1.") && lower.matches('.').count() >= 1)
                    && lower
                        .split('.')
                        .nth(1)
                        .and_then(|m| m.parse::<u32>().ok())
                        .is_some_and(|m| m >= 16)
                    && parts.iter().any(|other| {
                        *other != *p
                            && other.chars().next().is_some_and(|c| c.is_ascii_digit())
                            && !other.to_ascii_lowercase().starts_with("mc")
                    })
                {
                    return false;
                }
                p.chars().next().is_some_and(|c| c.is_ascii_digit())
            })
            .or_else(|| parts.first().copied())?
    } else {
        cleaned
    };
    let head = candidate.split('.').next()?;
    let digits: String = head.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u64>().ok()
}

static PROJECT_TITLE_CACHE: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, String>>,
> = std::sync::OnceLock::new();
static PROJECT_SERVER_SIDE_CACHE: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, String>>,
> = std::sync::OnceLock::new();

fn project_title_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, String>> {
    PROJECT_TITLE_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn project_server_side_cache()
-> &'static std::sync::Mutex<std::collections::HashMap<String, String>> {
    PROJECT_SERVER_SIDE_CACHE
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

const PROJECT_TITLE_CACHE_MAX_ENTRIES: usize = 1024;
const PROJECT_VERSIONS_CACHE_TTL: Duration = Duration::from_secs(300);
const PROJECT_VERSIONS_CACHE_MAX_ENTRIES: usize = 256;
const VERSION_BY_ID_CACHE_MAX_ENTRIES: usize = 512;

type ProjectVersionsCacheMap = std::collections::HashMap<
    (String, String, String),
    (std::time::Instant, std::sync::Arc<Vec<ModrinthVersionInfo>>),
>;
type VersionByIdCacheMap =
    std::collections::HashMap<String, (std::time::Instant, std::sync::Arc<ModrinthVersionInfo>)>;

static PROJECT_VERSIONS_CACHE: std::sync::OnceLock<std::sync::Mutex<ProjectVersionsCacheMap>> =
    std::sync::OnceLock::new();
static VERSION_BY_ID_CACHE: std::sync::OnceLock<std::sync::Mutex<VersionByIdCacheMap>> =
    std::sync::OnceLock::new();

fn project_versions_cache() -> &'static std::sync::Mutex<ProjectVersionsCacheMap> {
    PROJECT_VERSIONS_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn version_by_id_cache() -> &'static std::sync::Mutex<VersionByIdCacheMap> {
    VERSION_BY_ID_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Modrinth 線上搜尋與下載驗證用戶端。
pub struct ModrinthClient {
    http: HttpDownloadClient,
}

impl ModrinthClient {
    pub fn new() -> CoreResult<Self> {
        Ok(Self {
            http: HttpDownloadClient::new(MODRINTH_USER_AGENT, Duration::from_secs(30))?,
        })
    }

    /// 搜尋符合載入器、Minecraft 版本與伺服器環境相容性的模組／外掛。
    pub fn search_projects(
        &self,
        query: &str,
        loader_slug: &str,
        mc_version: &str,
        project_type: &str,
        limit: usize,
    ) -> CoreResult<Vec<ModrinthProjectHit>> {
        let facets_json = build_modrinth_search_facets(loader_slug, mc_version, project_type);
        let clamped_limit = limit.clamp(1, 30);
        let url = format!(
            "https://api.modrinth.com/v2/search?query={}&facets={}&limit={clamped_limit}",
            encode_query_component(query.trim()),
            encode_query_component(&facets_json),
        );
        let text = self
            .http
            .get_text(&url, MODRINTH_ALLOWED_HOSTS, MAX_API_JSON_BYTES)?;
        Ok(parse_modrinth_search_hits(&text)?
            .into_iter()
            .filter(|h| !h.server_side.eq_ignore_ascii_case("unsupported"))
            .collect())
    }

    /// 取得專案符合指定載入器與 MC 版本的版本清單（以 `Arc` 共享快取，避免鎖內深複製整份清單）。
    pub fn get_project_versions_shared(
        &self,
        project_id: &str,
        loader_slug: &str,
        mc_version: &str,
    ) -> CoreResult<std::sync::Arc<Vec<ModrinthVersionInfo>>> {
        let effective = effective_loaders_for_query(loader_slug);
        let loaders_key = if !effective.is_empty() {
            effective.join(",")
        } else {
            loader_slug.trim().to_ascii_lowercase()
        };
        let cache_key = (
            project_id.trim().to_ascii_lowercase(),
            loaders_key,
            mc_version.trim().to_owned(),
        );
        if let Ok(guard) = project_versions_cache().lock()
            && let Some((ts, cached)) = guard.get(&cache_key)
            && ts.elapsed() < PROJECT_VERSIONS_CACHE_TTL
        {
            return Ok(std::sync::Arc::clone(cached));
        }

        let loaders_json = if !effective.is_empty() {
            serde_json::to_string(&effective).unwrap_or_else(|_| "[]".to_owned())
        } else {
            serde_json::to_string(&[loader_slug.trim().to_ascii_lowercase()])
                .unwrap_or_else(|_| "[]".to_owned())
        };
        let game_versions_json =
            serde_json::to_string(&[mc_version.trim()]).unwrap_or_else(|_| "[]".to_owned());
        let url = format!(
            "https://api.modrinth.com/v2/project/{}/version?loaders={}&game_versions={}",
            encode_query_component(project_id.trim()),
            encode_query_component(&loaders_json),
            encode_query_component(&game_versions_json),
        );
        let text = self
            .http
            .get_text(&url, MODRINTH_ALLOWED_HOSTS, MAX_API_JSON_BYTES)?;
        let versions = std::sync::Arc::new(parse_modrinth_versions(&text)?);
        if let Ok(mut guard) = project_versions_cache().lock() {
            if guard.len() >= PROJECT_VERSIONS_CACHE_MAX_ENTRIES {
                let now = std::time::Instant::now();
                guard.retain(|_, (ts, _)| {
                    now.saturating_duration_since(*ts) < PROJECT_VERSIONS_CACHE_TTL
                });
                if guard.len() >= PROJECT_VERSIONS_CACHE_MAX_ENTRIES
                    && let Some(oldest_key) = guard
                        .iter()
                        .min_by_key(|(_, (ts, _))| *ts)
                        .map(|(k, _)| k.clone())
                {
                    guard.remove(&oldest_key);
                }
            }
            guard.insert(
                cache_key,
                (std::time::Instant::now(), std::sync::Arc::clone(&versions)),
            );
        }
        Ok(versions)
    }

    /// 取得專案符合指定載入器與 MC 版本的版本清單（含 5 分鐘短期記憶體快取，鎖外執行 HTTP）。
    pub fn get_project_versions(
        &self,
        project_id: &str,
        loader_slug: &str,
        mc_version: &str,
    ) -> CoreResult<Vec<ModrinthVersionInfo>> {
        self.get_project_versions_shared(project_id, loader_slug, mc_version)
            .map(|arc| (*arc).clone())
    }

    /// 批次查詢 Modrinth 專案名稱（`project_id -> title`，具全域記憶體快取與去重，每批最多 50 筆）。
    pub fn resolve_project_titles(
        &self,
        project_ids: &[String],
    ) -> std::collections::HashMap<String, String> {
        let mut result = std::collections::HashMap::new();
        let mut missing = Vec::new();
        let mut seen = std::collections::HashSet::new();

        let mut normalized_keys = Vec::new();
        for raw_id in project_ids {
            let trimmed = raw_id.trim();
            if trimmed.is_empty() {
                continue;
            }
            let key = trimmed.to_ascii_lowercase();
            if !seen.insert(key.clone()) {
                continue;
            }
            normalized_keys.push((key, trimmed.to_owned()));
        }
        // 僅在鎖內查詢與複製命中項目，避免整份複製 PROJECT_TITLE_CACHE
        if let Ok(guard) = project_title_cache().lock() {
            for (key, orig) in normalized_keys {
                if let Some(title) = guard.get(&key) {
                    result.insert(key, title.clone());
                } else {
                    missing.push(orig);
                }
            }
        } else {
            missing.extend(normalized_keys.into_iter().map(|(_, orig)| orig));
        }

        if missing.is_empty() {
            return result;
        }

        for chunk in missing.chunks(50) {
            let ids_json = serde_json::to_string(chunk).unwrap_or_else(|_| "[]".to_owned());
            let url = format!(
                "https://api.modrinth.com/v2/projects?ids={}",
                encode_query_component(&ids_json)
            );
            match self
                .http
                .get_text(&url, MODRINTH_ALLOWED_HOSTS, MAX_API_JSON_BYTES)
            {
                Ok(body) => match serde_json::from_str::<Vec<Value>>(&body) {
                    Ok(items) => {
                        let mut updates = Vec::new();
                        let mut side_updates = Vec::new();
                        for item in items {
                            let Some(pid) = item.get("id").and_then(Value::as_str) else {
                                continue;
                            };
                            let key = pid.to_ascii_lowercase();
                            if let Some(side) = item
                                .get("server_side")
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                side_updates.push((key.clone(), side.to_ascii_lowercase()));
                            }
                            let Some(title) = item
                                .get("title")
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            else {
                                continue;
                            };
                            result.insert(key.clone(), title.to_owned());
                            updates.push((key, title.to_owned()));
                        }
                        if !side_updates.is_empty()
                            && let Ok(mut guard) = project_server_side_cache().lock()
                        {
                            for (k, v) in side_updates {
                                if !guard.contains_key(&k)
                                    && guard.len() >= PROJECT_TITLE_CACHE_MAX_ENTRIES
                                    && let Some(evict_key) = guard.keys().next().cloned()
                                {
                                    guard.remove(&evict_key);
                                }
                                guard.insert(k, v);
                            }
                        }
                        if !updates.is_empty()
                            && let Ok(mut guard) = project_title_cache().lock()
                        {
                            for (k, v) in updates {
                                if !guard.contains_key(&k)
                                    && guard.len() >= PROJECT_TITLE_CACHE_MAX_ENTRIES
                                    && let Some(evict_key) = guard.keys().next().cloned()
                                {
                                    guard.remove(&evict_key);
                                }
                                guard.insert(k, v);
                            }
                        }
                    }
                    Err(err) => {
                        crate::logging::AppLogger::warn_with_detail(
                            "modrinth",
                            "解析 Modrinth /v2/projects 回應 JSON 失敗",
                            &err,
                        );
                    }
                },
                Err(err) => {
                    crate::logging::AppLogger::warn_with_detail(
                        "modrinth",
                        "批次查詢 Modrinth 專案名稱失敗",
                        &err,
                    );
                }
            }
        }
        result
    }

    /// 批次讀取已快取或向 Modrinth 補查專案 `server_side` 屬性（供佇列／指定 ID 加入時警示純用戶端專案）。
    pub fn resolve_project_server_sides(
        &self,
        project_ids: &[String],
    ) -> std::collections::HashMap<String, String> {
        let mut out = std::collections::HashMap::new();
        let mut missing = Vec::new();
        let mut seen = HashSet::new();
        if let Ok(guard) = project_server_side_cache().lock() {
            for raw in project_ids {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let key = trimmed.to_ascii_lowercase();
                if !seen.insert(key.clone()) {
                    continue;
                }
                if let Some(side) = guard.get(&key) {
                    out.insert(key, side.clone());
                } else {
                    missing.push(trimmed.to_owned());
                }
            }
        }
        if !missing.is_empty() {
            let _ = self.resolve_project_titles(&missing);
            if let Ok(guard) = project_server_side_cache().lock() {
                for raw in missing {
                    let key = raw.to_ascii_lowercase();
                    if let Some(side) = guard.get(&key) {
                        out.insert(key, side.clone());
                    }
                }
            }
        }
        out
    }

    /// 批次以 SHA-512 反查本機 JAR 對應的 Modrinth 版本與專案資訊（POST /v2/version_files）。
    pub fn lookup_versions_by_sha512(
        &self,
        hashes: &[String],
    ) -> CoreResult<std::collections::HashMap<String, ModrinthVersionInfo>> {
        let mut out = std::collections::HashMap::new();
        if hashes.is_empty() {
            return Ok(out);
        }
        for chunk in hashes.chunks(50) {
            let payload = serde_json::json!({
                "hashes": chunk,
                "algorithm": "sha512",
            });
            let body = self.http.post_json_text(
                "https://api.modrinth.com/v2/version_files",
                &payload.to_string(),
                MODRINTH_ALLOWED_HOSTS,
                MAX_API_JSON_BYTES,
            )?;
            let map: std::collections::HashMap<String, Value> = serde_json::from_str(&body)
                .map_err(|e| CoreError::http(format!("解析 Modrinth 雜湊反查回應失敗：{e}")))?;
            for (hash, val) in map {
                if let Some(ver) = parse_modrinth_version_value(&val) {
                    out.insert(hash.to_ascii_lowercase(), ver);
                }
            }
        }
        Ok(out)
    }

    /// 下載 Modrinth 檔案至目標目錄（驗證 SHA-512 與單一檔名安全檢查）。
    pub fn download_version_file(
        &self,
        file: &ModrinthVersionFile,
        content_dir: &Path,
    ) -> CoreResult<PathBuf> {
        let safe_name = SafeFileSystem::sanitize_single_file_name(&file.filename)?;
        let stable_dir = SafeFileSystem::resolve_stable_directory(content_dir, true)?;
        let dest = stable_dir.join(&safe_name);
        let Some(sha512) = file
            .sha512
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Err(CoreError::http(format!(
                "Modrinth 檔案缺少 SHA-512 雜湊，拒絕不安全下載：{}",
                file.filename
            )));
        };
        self.http.download_verified(
            &file.url,
            &dest,
            MODRINTH_ALLOWED_HOSTS,
            &DownloadExpectation {
                algorithm: HashAlgorithm::Sha512,
                expected_hex: sha512.to_owned(),
                max_bytes: MAX_MOD_JAR_BYTES,
            },
        )?;
        Ok(dest)
    }
    /// 批次依 version_id 查詢 Modrinth 版本資訊（`GET /v2/versions?ids=[...]`，具 5 分鐘 `Arc` 快取，每批上限 50 筆）。
    pub fn get_versions_by_ids_cached(
        &self,
        version_ids: &[String],
    ) -> CoreResult<std::collections::HashMap<String, std::sync::Arc<ModrinthVersionInfo>>> {
        let mut out = std::collections::HashMap::new();
        let mut missing = Vec::new();
        let mut seen = HashSet::new();
        let mut normalized = Vec::new();
        for raw in version_ids {
            let trimmed = raw.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
                normalized.push(trimmed.to_owned());
            }
        }
        if let Ok(guard) = version_by_id_cache().lock() {
            for id in normalized {
                if let Some((ts, cached)) = guard.get(&id)
                    && ts.elapsed() < PROJECT_VERSIONS_CACHE_TTL
                {
                    out.insert(id, std::sync::Arc::clone(cached));
                } else {
                    missing.push(id);
                }
            }
        } else {
            missing = normalized;
        }
        for chunk in missing.chunks(50) {
            let ids_json = serde_json::to_string(chunk).unwrap_or_else(|_| "[]".to_owned());
            let url = format!(
                "https://api.modrinth.com/v2/versions?ids={}",
                encode_query_component(&ids_json)
            );
            let body = self
                .http
                .get_text(&url, MODRINTH_ALLOWED_HOSTS, MAX_API_JSON_BYTES)?;
            let parsed = parse_modrinth_versions(&body)?;
            if let Ok(mut guard) = version_by_id_cache().lock() {
                if guard.len() + parsed.len() >= VERSION_BY_ID_CACHE_MAX_ENTRIES {
                    let now = std::time::Instant::now();
                    guard.retain(|_, (ts, _)| {
                        now.saturating_duration_since(*ts) < PROJECT_VERSIONS_CACHE_TTL
                    });
                }
                let now = std::time::Instant::now();
                for ver in parsed {
                    let arc = std::sync::Arc::new(ver);
                    if guard.len() < VERSION_BY_ID_CACHE_MAX_ENTRIES {
                        guard.insert(arc.id.clone(), (now, std::sync::Arc::clone(&arc)));
                    }
                    out.insert(arc.id.clone(), arc);
                }
            } else {
                for ver in parsed {
                    let arc = std::sync::Arc::new(ver);
                    out.insert(arc.id.clone(), arc);
                }
            }
        }
        Ok(out)
    }

    /// 依排序索引與分頁位移搜尋 Modrinth 專案（sort_index: relevance / downloads / updated / newest）。
    pub fn search_projects_paged(
        &self,
        req: &ModrinthSearchRequest<'_>,
    ) -> CoreResult<Vec<ModrinthProjectHit>> {
        let ModrinthSearchRequest {
            query,
            loader_slug,
            mc_version,
            project_type,
            sort_index,
            offset,
            limit,
        } = *req;
        let facets_json = build_modrinth_search_facets(loader_slug, mc_version, project_type);
        let sort = match sort_index {
            "downloads" | "updated" | "newest" => sort_index,
            _ => "relevance",
        };
        let url = format!(
            "https://api.modrinth.com/v2/search?query={}&index={sort}&offset={offset}&limit={}&facets={}",
            encode_query_component(query.trim()),
            limit.clamp(1, 50),
            encode_query_component(&facets_json)
        );
        let body = self
            .http
            .get_text(&url, MODRINTH_ALLOWED_HOSTS, MAX_API_JSON_BYTES)?;
        Ok(parse_modrinth_search_hits(&body)?
            .into_iter()
            .filter(|h| !h.server_side.eq_ignore_ascii_case("unsupported"))
            .collect())
    }

    /// 批次以 SHA-512 查詢 Modrinth 最新相容版本（POST /v2/version_files/update）。
    pub fn check_updates_by_sha512(
        &self,
        hashes: &[String],
        loader_slug: &str,
        mc_version: &str,
    ) -> CoreResult<std::collections::HashMap<String, ModrinthVersionInfo>> {
        let mut out = std::collections::HashMap::new();
        if hashes.is_empty() {
            return Ok(out);
        }
        let loaders = effective_loaders_for_query(loader_slug);
        let game_versions: Vec<&str> = if mc_version.trim().is_empty() {
            Vec::new()
        } else {
            vec![mc_version.trim()]
        };
        for chunk in hashes.chunks(50) {
            let payload = serde_json::json!({
                "hashes": chunk,
                "algorithm": "sha512",
                "loaders": loaders,
                "game_versions": game_versions,
            });
            let body = self.http.post_json_text(
                "https://api.modrinth.com/v2/version_files/update",
                &payload.to_string(),
                MODRINTH_ALLOWED_HOSTS,
                MAX_API_JSON_BYTES,
            )?;
            let map: serde_json::Map<String, Value> = serde_json::from_str(&body)
                .map_err(|e| CoreError::http(format!("解析 Modrinth 更新回應失敗：{e}")))?;
            for (hash_key, val) in map {
                if let Some(ver) = parse_modrinth_version_value(&val) {
                    out.insert(hash_key.to_ascii_lowercase(), ver);
                }
            }
        }
        Ok(out)
    }

    /// 多層遞迴解析 required 相依模組（防循環參照、不分大小寫去重、優先採用 `dep.version_id` 釘選版本，最多遞迴 max_depth 層）。
    pub fn resolve_required_dependencies_recursive(
        &self,
        root_project_id: &str,
        root_version: &ModrinthVersionInfo,
        loader_slug: &str,
        mc_version: &str,
        max_depth: usize,
    ) -> Vec<(String, ModrinthVersionInfo)> {
        let mut visited: HashSet<String> = HashSet::new();
        self.resolve_required_dependencies_recursive_bounded(
            root_project_id,
            root_version,
            loader_slug,
            mc_version,
            max_depth,
            64,
            &mut visited,
            &|| false,
        )
    }

    /// 具共用 `visited`、總節點上限 `max_nodes` 與提早取消回呼的多層遞迴相依解析。
    #[allow(clippy::too_many_arguments)]
    pub fn resolve_required_dependencies_recursive_bounded(
        &self,
        root_project_id: &str,
        root_version: &ModrinthVersionInfo,
        loader_slug: &str,
        mc_version: &str,
        max_depth: usize,
        max_nodes: usize,
        visited: &mut HashSet<String>,
        should_cancel: &dyn Fn() -> bool,
    ) -> Vec<(String, ModrinthVersionInfo)> {
        visited.insert(root_project_id.to_ascii_lowercase());
        let mut resolved = Vec::new();
        let mut frontier: Vec<(String, Option<String>, usize)> = root_version
            .dependencies
            .iter()
            .filter(|d| d.dependency_type == DependencyKind::Required)
            .map(|d| (d.project_id.clone(), d.version_id.clone(), 1))
            .collect();

        // 先批次抓取前緣中帶有釘選 version_id 的版本資訊，避免逐一拉取整份專案歷史版本清單。
        let mut pinned_cache: std::collections::HashMap<
            String,
            std::sync::Arc<ModrinthVersionInfo>,
        > = std::collections::HashMap::new();
        let initial_pinned: Vec<String> = frontier
            .iter()
            .filter_map(|(_, vid, _)| {
                vid.as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
            .collect();
        if !initial_pinned.is_empty()
            && !should_cancel()
            && let Ok(fetched) = self.get_versions_by_ids_cached(&initial_pinned)
        {
            pinned_cache.extend(fetched);
        }

        while let Some((dep_id, pinned_ver_id, depth)) = frontier.pop() {
            if should_cancel() || resolved.len() >= max_nodes {
                break;
            }
            let dep_key = dep_id.to_ascii_lowercase();
            if depth > max_depth || !visited.insert(dep_key) {
                continue;
            }
            let trimmed_vid = pinned_ver_id
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty());
            let best_opt: Option<ModrinthVersionInfo> = if let Some(vid) = trimmed_vid {
                if let Some(hit) = pinned_cache.get(vid) {
                    Some((**hit).clone())
                } else {
                    let by_id = match self.get_versions_by_ids_cached(&[vid.to_owned()]) {
                        Ok(fetched) => fetched.get(vid).cloned(),
                        Err(err) => {
                            crate::logging::AppLogger::warn_with_detail(
                                "modrinth_deps",
                                format!(
                                    "查詢指定依賴版本 {vid}（專案 {dep_id}）失敗，改查相容清單"
                                ),
                                &err,
                            );
                            None
                        }
                    };
                    if let Some(hit) = by_id {
                        pinned_cache.insert(vid.to_owned(), std::sync::Arc::clone(&hit));
                        Some((*hit).clone())
                    } else {
                        match self.get_project_versions_shared(&dep_id, loader_slug, mc_version) {
                            Ok(versions) => versions
                                .iter()
                                .find(|v| v.id == vid)
                                .cloned()
                                .or_else(|| versions.first().cloned()),
                            Err(err) => {
                                crate::logging::AppLogger::warn_with_detail(
                                    "modrinth_deps",
                                    format!("查詢遞移依賴 {dep_id} 相容版本失敗"),
                                    &err,
                                );
                                None
                            }
                        }
                    }
                }
            } else {
                match self.get_project_versions_shared(&dep_id, loader_slug, mc_version) {
                    Ok(versions) => versions.first().cloned(),
                    Err(err) => {
                        crate::logging::AppLogger::warn_with_detail(
                            "modrinth_deps",
                            format!("查詢遞移依賴 {dep_id} 相容版本失敗"),
                            &err,
                        );
                        None
                    }
                }
            };
            if let Some(best) = best_opt {
                if depth < max_depth && resolved.len() + 1 < max_nodes {
                    let mut next_pinned = Vec::new();
                    for sub in &best.dependencies {
                        let sub_key = sub.project_id.to_ascii_lowercase();
                        if sub.dependency_type == DependencyKind::Required
                            && !visited.contains(&sub_key)
                        {
                            if let Some(ref sv) = sub.version_id
                                && !sv.trim().is_empty()
                                && !pinned_cache.contains_key(sv.trim())
                            {
                                next_pinned.push(sv.trim().to_owned());
                            }
                            frontier.push((
                                sub.project_id.clone(),
                                sub.version_id.clone(),
                                depth + 1,
                            ));
                        }
                    }
                    if !next_pinned.is_empty()
                        && !should_cancel()
                        && let Ok(fetched) = self.get_versions_by_ids_cached(&next_pinned)
                    {
                        pinned_cache.extend(fetched);
                    }
                }
                resolved.push((dep_id, best));
            }
        }
        resolved
    }
}

/// 相依規劃結果。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DependencyPlan {
    pub required_to_install: Vec<String>,
    pub optional_suggestions: Vec<String>,
    pub conflicts: Vec<String>,
}

/// 模組安裝相依規劃器。
pub struct ModDependencyPlanner;

impl ModDependencyPlanner {
    /// 依據已安裝專案清單與目標版本相依宣告，計算必裝、選裝與衝突清單。
    pub fn plan(
        installed_project_ids: &[String],
        dependencies: &[ModDependencyRef],
    ) -> DependencyPlan {
        let installed: HashSet<String> = installed_project_ids
            .iter()
            .map(|id| id.to_ascii_lowercase())
            .collect();
        let mut plan = DependencyPlan::default();
        let mut seen_req = HashSet::new();
        let mut seen_opt = HashSet::new();

        for dep in dependencies {
            let key = dep.project_id.to_ascii_lowercase();
            match dep.dependency_type {
                DependencyKind::Required => {
                    if !installed.contains(&key) && seen_req.insert(key) {
                        plan.required_to_install.push(dep.project_id.clone());
                    }
                }
                DependencyKind::Optional => {
                    if !installed.contains(&key) && seen_opt.insert(key) {
                        plan.optional_suggestions.push(dep.project_id.clone());
                    }
                }
                DependencyKind::Incompatible => {
                    if installed.contains(&key) {
                        plan.conflicts.push(dep.project_id.clone());
                    }
                }
                DependencyKind::Embedded => {}
            }
        }
        plan
    }
}
