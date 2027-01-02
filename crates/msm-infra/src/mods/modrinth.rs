use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use msm_core::{CoreError, CoreResult, DownloadExpectation, HashAlgorithm, HttpPort};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::fs::SafeFileSystem;
use crate::http::HttpDownloadClient;

pub const MODRINTH_ALLOWED_HOSTS: &[&str] = &["api.modrinth.com", "cdn.modrinth.com"];
const MODRINTH_USER_AGENT: &str = "MinecraftServerManager/3.0";
const MAX_API_JSON_BYTES: u64 = 16 * 1024 * 1024;
const MAX_MOD_JAR_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DependencyKind {
    Required,
    Optional,
    Incompatible,
    Embedded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModDependencyRef {
    pub project_id: String,
    #[serde(default)]
    pub version_id: Option<String>,
    pub dependency_type: DependencyKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModrinthProjectHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub author: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub downloads: u64,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub server_side: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModrinthVersionFile {
    pub filename: String,
    pub url: String,
    pub sha512: Option<String>,
    pub size: u64,
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModrinthVersionInfo {
    pub id: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub project_id: String,
    pub version_number: String,
    pub name: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub version_type: String,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub files: Vec<ModrinthVersionFile>,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub dependencies: Vec<ModDependencyRef>,
}

impl ModrinthVersionInfo {
    pub fn matches_release_channel(&self, channel: &str) -> bool {
        let vt = self.version_type.trim().to_ascii_lowercase();
        if vt.is_empty() {
            return true;
        }
        match channel.trim().to_ascii_lowercase().as_str() {
            "release" => vt == "release",
            "beta" => vt == "release" || vt == "beta",
            _ => true,
        }
    }
}

pub fn parse_modrinth_search_hits(json: &str) -> CoreResult<Vec<ModrinthProjectHit>> {
    let root: Value = serde_json::from_str(json)
        .map_err(|e| CoreError::http(format!("Failed to parse Modrinth search results: {e}")))?;
    let hits = root
        .get("hits")
        .and_then(Value::as_array)
        .ok_or_else(|| CoreError::http("Modrinth search response is missing hits array"))?;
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
        version_type: item
            .get("version_type")
            .and_then(Value::as_str)
            .unwrap_or("release")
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

pub fn parse_modrinth_versions(json: &str) -> CoreResult<Vec<ModrinthVersionInfo>> {
    let items: Vec<Value> = serde_json::from_str(json)
        .map_err(|e| CoreError::http(format!("Failed to parse Modrinth version list: {e}")))?;
    Ok(items
        .iter()
        .filter_map(parse_modrinth_version_value)
        .collect())
}

pub fn encode_query_component(raw: &str) -> String {
    url::form_urlencoded::byte_serialize(raw.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

pub struct DependencyResolutionRequest<'a> {
    pub root_project_id: &'a str,
    pub root_version: &'a ModrinthVersionInfo,
    pub loader_slug: &'a str,
    pub mc_version: &'a str,
    pub max_depth: usize,
    pub max_nodes: usize,
}

pub struct ModrinthSearchRequest<'a> {
    pub query: &'a str,
    pub loader_slug: &'a str,
    pub mc_version: &'a str,
    pub project_type: &'a str,
    pub sort_index: &'a str,
    pub offset: usize,
    pub limit: usize,
}

pub fn effective_loaders_for_query(loader_slug: &str) -> Vec<&'static str> {
    let lower = loader_slug.trim().to_ascii_lowercase();
    if let Some(kind) = msm_domain::LoaderKind::parse(&lower) {
        let mapped = kind.descriptor().modrinth_query_loaders;
        if !mapped.is_empty() {
            return mapped.to_vec();
        }
    }
    match lower.as_str() {
        "spigot" => vec!["spigot"],
        "purpur" => vec!["purpur"],
        "velocity" => vec!["velocity"],
        "waterfall" => vec!["waterfall"],
        "bungeecord" => vec!["bungeecord"],
        _ => Vec::new(),
    }
}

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
    if matches!(project_type.trim(), "" | "mod" | "modpack") {
        facets.push(vec!["environment!=client_only".to_owned()]);
        facets.push(vec!["environment!=singleplayer_only".to_owned()]);
    }
    serde_json::to_string(&facets).unwrap_or_else(|_| "[]".to_owned())
}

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

fn insert_bounded_cache(
    map: &mut std::collections::HashMap<String, String>,
    key: String,
    value: String,
    max_entries: usize,
) {
    if !map.contains_key(&key)
        && map.len() >= max_entries
        && let Some(evict_key) = map.keys().next().cloned()
    {
        map.remove(&evict_key);
    }
    map.insert(key, value);
}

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

pub struct ModrinthClient {
    http: HttpDownloadClient,
}

impl ModrinthClient {
    pub fn new() -> CoreResult<Self> {
        Ok(Self {
            http: HttpDownloadClient::new(MODRINTH_USER_AGENT, Duration::from_secs(30))?,
        })
    }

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
                Ok(body) => {
                    #[derive(serde::Deserialize)]
                    struct ModrinthProjectBrief {
                        id: String,
                        #[serde(default)]
                        title: Option<String>,
                        #[serde(default)]
                        server_side: Option<String>,
                    }
                    match serde_json::from_str::<Vec<ModrinthProjectBrief>>(&body) {
                        Ok(items) => {
                            let mut updates = Vec::new();
                            let mut side_updates = Vec::new();
                            for item in items {
                                let key = item.id.to_ascii_lowercase();
                                if let Some(side) = item
                                    .server_side
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                {
                                    side_updates.push((key.clone(), side.to_ascii_lowercase()));
                                }
                                let Some(title) = item
                                    .title
                                    .as_deref()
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
                                    insert_bounded_cache(
                                        &mut guard,
                                        k,
                                        v,
                                        PROJECT_TITLE_CACHE_MAX_ENTRIES,
                                    );
                                }
                            }
                            if !updates.is_empty()
                                && let Ok(mut guard) = project_title_cache().lock()
                            {
                                for (k, v) in updates {
                                    insert_bounded_cache(
                                        &mut guard,
                                        k,
                                        v,
                                        PROJECT_TITLE_CACHE_MAX_ENTRIES,
                                    );
                                }
                            }
                        }
                        Err(err) => {
                            crate::logging::AppLogger::warn_with_detail(
                                "modrinth",
                                "Failed to parse Modrinth /v2/projects JSON response",
                                &err,
                            );
                        }
                    }
                }
                Err(err) => {
                    crate::logging::AppLogger::warn_with_detail(
                        "modrinth",
                        "Batch Modrinth project title lookup failed",
                        &err,
                    );
                }
            }
        }
        result
    }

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
                .map_err(|e| {
                    CoreError::http(format!(
                        "Failed to parse Modrinth hash lookup response: {e}"
                    ))
                })?;
            for (hash, val) in map {
                if let Some(ver) = parse_modrinth_version_value(&val) {
                    out.insert(hash.to_ascii_lowercase(), ver);
                }
            }
        }
        Ok(out)
    }

    pub fn download_version_file(
        &self,
        file: &ModrinthVersionFile,
        content_dir: &Path,
    ) -> CoreResult<PathBuf> {
        let safe_name = SafeFileSystem::sanitize_single_file_name(&file.filename)?;
        if !Path::new(&safe_name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"))
        {
            return Err(CoreError::validation(format!(
                "Refusing to download non-.jar mod file: {safe_name}"
            )));
        }
        let stable_dir = SafeFileSystem::resolve_stable_directory(content_dir, true)?;
        let dest = stable_dir.join(&safe_name);
        if dest.exists() && msm_win32::is_reparse_point(&dest).unwrap_or(true) {
            return Err(CoreError::validation(format!(
                "Refusing to overwrite symlink or invalid target file: {safe_name}"
            )));
        }
        let Some(sha512) = file
            .sha512
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Err(CoreError::http(format!(
                "Modrinth file is missing SHA-512 hash; refusing insecure download: {}",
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
            let map: serde_json::Map<String, Value> = serde_json::from_str(&body).map_err(|e| {
                CoreError::http(format!("Failed to parse Modrinth update response: {e}"))
            })?;
            for (hash_key, val) in map {
                if let Some(ver) = parse_modrinth_version_value(&val) {
                    out.insert(hash_key.to_ascii_lowercase(), ver);
                }
            }
        }
        Ok(out)
    }

    pub fn resolve_required_dependencies_recursive_bounded(
        &self,
        req: &DependencyResolutionRequest<'_>,
        visited: &mut HashSet<String>,
        should_cancel: &dyn Fn() -> bool,
    ) -> Vec<(String, ModrinthVersionInfo)> {
        let DependencyResolutionRequest {
            root_project_id,
            root_version,
            loader_slug,
            mc_version,
            max_depth,
            max_nodes,
        } = *req;
        visited.insert(root_project_id.to_ascii_lowercase());
        let mut resolved = Vec::new();
        let mut frontier: Vec<(String, Option<String>, usize)> = root_version
            .dependencies
            .iter()
            .filter(|d| d.dependency_type == DependencyKind::Required)
            .map(|d| (d.project_id.clone(), d.version_id.clone(), 1))
            .collect();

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
        self.prefetch_pinned_versions(&initial_pinned, &mut pinned_cache, should_cancel);

        while let Some((dep_id, pinned_ver_id, depth)) = frontier.pop() {
            if should_cancel() || resolved.len() >= max_nodes {
                break;
            }
            let dep_key = dep_id.to_ascii_lowercase();
            if depth > max_depth || !visited.insert(dep_key) {
                continue;
            }
            let best_opt = self.resolve_single_dependency_version(
                &dep_id,
                pinned_ver_id.as_deref(),
                loader_slug,
                mc_version,
                &mut pinned_cache,
            );
            if let Some(best) = best_opt {
                if depth < max_depth && resolved.len() + 1 < max_nodes {
                    self.enqueue_sub_dependencies(
                        &best,
                        depth + 1,
                        visited,
                        &mut frontier,
                        &mut pinned_cache,
                        should_cancel,
                    );
                }
                resolved.push((dep_id, best));
            }
        }
        resolved
    }

    fn prefetch_pinned_versions(
        &self,
        version_ids: &[String],
        pinned_cache: &mut std::collections::HashMap<String, std::sync::Arc<ModrinthVersionInfo>>,
        should_cancel: &dyn Fn() -> bool,
    ) {
        if !version_ids.is_empty()
            && !should_cancel()
            && let Ok(fetched) = self.get_versions_by_ids_cached(version_ids)
        {
            pinned_cache.extend(fetched);
        }
    }

    fn resolve_single_dependency_version(
        &self,
        dep_id: &str,
        pinned_ver_id: Option<&str>,
        loader_slug: &str,
        mc_version: &str,
        pinned_cache: &mut std::collections::HashMap<String, std::sync::Arc<ModrinthVersionInfo>>,
    ) -> Option<ModrinthVersionInfo> {
        let Some(vid) = pinned_ver_id.map(str::trim).filter(|v| !v.is_empty()) else {
            return self.resolve_compatible_project_version(dep_id, None, loader_slug, mc_version);
        };
        if let Some(hit) = pinned_cache.get(vid) {
            return Some((**hit).clone());
        }
        let by_id = match self.get_versions_by_ids_cached(&[vid.to_owned()]) {
            Ok(fetched) => fetched.get(vid).cloned(),
            Err(err) => {
                crate::logging::AppLogger::warn_with_detail(
                    "modrinth_deps",
                    format!(
                        "Failed to fetch pinned dependency version {vid} (project {dep_id}); falling back to compatible list"
                    ),
                    &err,
                );
                None
            }
        };
        if let Some(hit) = by_id {
            pinned_cache.insert(vid.to_owned(), std::sync::Arc::clone(&hit));
            return Some((*hit).clone());
        }
        self.resolve_compatible_project_version(dep_id, Some(vid), loader_slug, mc_version)
    }

    fn resolve_compatible_project_version(
        &self,
        dep_id: &str,
        preferred_vid: Option<&str>,
        loader_slug: &str,
        mc_version: &str,
    ) -> Option<ModrinthVersionInfo> {
        match self.get_project_versions_shared(dep_id, loader_slug, mc_version) {
            Ok(versions) => preferred_vid
                .and_then(|vid| versions.iter().find(|v| v.id == vid).cloned())
                .or_else(|| versions.first().cloned()),
            Err(err) => {
                crate::logging::AppLogger::warn_with_detail(
                    "modrinth_deps",
                    format!(
                        "Failed to fetch compatible versions for transitive dependency {dep_id}"
                    ),
                    &err,
                );
                None
            }
        }
    }

    fn enqueue_sub_dependencies(
        &self,
        best: &ModrinthVersionInfo,
        next_depth: usize,
        visited: &HashSet<String>,
        frontier: &mut Vec<(String, Option<String>, usize)>,
        pinned_cache: &mut std::collections::HashMap<String, std::sync::Arc<ModrinthVersionInfo>>,
        should_cancel: &dyn Fn() -> bool,
    ) {
        let mut next_pinned = Vec::new();
        for sub in &best.dependencies {
            let sub_key = sub.project_id.to_ascii_lowercase();
            if sub.dependency_type == DependencyKind::Required && !visited.contains(&sub_key) {
                if let Some(ref sv) = sub.version_id
                    && !sv.trim().is_empty()
                    && !pinned_cache.contains_key(sv.trim())
                {
                    next_pinned.push(sv.trim().to_owned());
                }
                frontier.push((sub.project_id.clone(), sub.version_id.clone(), next_depth));
            }
        }
        self.prefetch_pinned_versions(&next_pinned, pinned_cache, should_cancel);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DependencyPlan {
    pub required_to_install: Vec<String>,
    pub optional_suggestions: Vec<String>,
    pub conflicts: Vec<String>,
}

pub struct ModDependencyPlanner;

impl ModDependencyPlanner {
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
