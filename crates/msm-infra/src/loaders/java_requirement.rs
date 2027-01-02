use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

use msm_core::{CoreError, CoreResult};
use serde_json::Value;

use crate::fs::SafeFileSystem;

pub const JAVA_REQUIREMENTS_CACHE_FILE: &str = "minecraft_java_requirements.json";

pub fn parse_java_major_from_value(value: &Value) -> CoreResult<u32> {
    if !value.is_object() {
        return Err(CoreError::java(
            "Mojang version JSON root element must be an object",
        ));
    }
    let major = value
        .get("javaVersion")
        .and_then(|v| v.get("majorVersion"))
        .or_else(|| value.get("java_version").and_then(|v| v.get("major")))
        .and_then(Value::as_u64);
    Ok(match major {
        Some(m) if m >= 8 && m <= u64::from(u32::MAX) => m as u32,
        _ => 8,
    })
}

pub fn parse_java_major_from_version_json(json: &str) -> CoreResult<u32> {
    let value: Value = serde_json::from_str(json)
        .map_err(|e| CoreError::java(format!("Failed to parse Mojang version JSON: {e}")))?;
    parse_java_major_from_value(&value)
}

pub fn parse_manifest_release_urls(manifest_json: &str) -> CoreResult<BTreeMap<String, String>> {
    #[derive(serde::Deserialize)]
    struct ManifestV2Json {
        versions: Vec<ManifestVersionEntry>,
    }
    #[derive(serde::Deserialize)]
    struct ManifestVersionEntry {
        #[serde(default)]
        id: Option<String>,
        #[serde(rename = "type", default)]
        kind: Option<String>,
        #[serde(default)]
        url: Option<String>,
    }
    let root: ManifestV2Json = serde_json::from_str(manifest_json)
        .map_err(|e| CoreError::java(format!("Failed to parse Mojang version manifest: {e}")))?;

    let mut out = BTreeMap::new();
    for item in root.versions {
        let is_release = item
            .kind
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("release"));
        if !is_release {
            continue;
        }
        if let (Some(id), Some(url)) = (item.id.as_deref(), item.url.as_deref())
            && !id.trim().is_empty()
            && url.starts_with("https://")
        {
            out.insert(id.trim().to_owned(), url.trim().to_owned());
        }
    }
    Ok(out)
}

struct JavaReqCache {
    map: BTreeMap<String, u32>,
    last_modified: Option<SystemTime>,
    last_len: u64,
    loaded: bool,
}

static SHARED_JAVA_REQ_CACHES: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<JavaReqCache>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn shared_java_req_cache(cache_path: &Path) -> Arc<Mutex<JavaReqCache>> {
    let key = PathBuf::from(cache_path.to_string_lossy().to_ascii_lowercase());
    let mut guard = SHARED_JAVA_REQ_CACHES
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard
        .entry(key)
        .or_insert_with(|| {
            Arc::new(Mutex::new(JavaReqCache {
                map: BTreeMap::new(),
                last_modified: None,
                last_len: u64::MAX,
                loaded: false,
            }))
        })
        .clone()
}

pub struct MinecraftJavaRequirementService {
    cache_path: PathBuf,
    memory: Arc<Mutex<JavaReqCache>>,
}

impl MinecraftJavaRequirementService {
    pub fn new(cache_dir: &Path) -> Self {
        let cache_path = cache_dir.join(JAVA_REQUIREMENTS_CACHE_FILE);
        let memory = shared_java_req_cache(&cache_path);
        Self { cache_path, memory }
    }

    pub fn load_cache(&self) -> CoreResult<BTreeMap<String, u32>> {
        let meta = match fs::metadata(&self.cache_path) {
            Ok(m) => Some(m),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => {
                return Err(CoreError::java(format!(
                    "Failed to read Java requirement cache metadata: {err}"
                )));
            }
        };
        let Some(meta) = meta else {
            if let Ok(mut guard) = self.memory.lock() {
                guard.map.clear();
                guard.last_modified = None;
                guard.last_len = u64::MAX;
                guard.loaded = true;
            }
            return Ok(BTreeMap::new());
        };
        let modified = meta.modified().ok();
        let len = meta.len();
        if let Ok(guard) = self.memory.lock()
            && guard.loaded
            && guard.last_len == len
            && guard.last_modified == modified
        {
            return Ok(guard.map.clone());
        }

        let raw = SafeFileSystem::read_bytes_bounded(&self.cache_path, 4 * 1024 * 1024)?;
        let content = SafeFileSystem::strip_utf8_bom(&raw);
        let parsed: BTreeMap<String, u32> =
            if let Ok(flat) = serde_json::from_slice::<BTreeMap<String, u32>>(content) {
                flat
            } else {
                let raw_val: Value = serde_json::from_slice(content).map_err(|e| {
                    CoreError::java(format!("Failed to parse Java requirement cache: {e}"))
                })?;
                let obj = raw_val
                    .get("requirements")
                    .or_else(|| raw_val.get("Requirements"))
                    .and_then(Value::as_object)
                    .or_else(|| raw_val.as_object())
                    .ok_or_else(|| CoreError::java("Invalid Java requirement cache format"))?;
                let mut migrated = BTreeMap::new();
                for (k, v) in obj {
                    let parsed_num = v
                        .as_u64()
                        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()));
                    if let Some(m) = parsed_num
                        && m >= 8
                        && m <= u64::from(u32::MAX)
                    {
                        migrated.insert(k.trim().to_owned(), m as u32);
                    }
                }
                migrated
            };
        if let Ok(mut guard) = self.memory.lock() {
            guard.map = parsed.clone();
            guard.last_modified = modified;
            guard.last_len = len;
            guard.loaded = true;
        }
        Ok(parsed)
    }

    pub fn get_cached(&self, minecraft_version: &str) -> Option<u32> {
        let key = minecraft_version.trim();
        let guard = self.memory.lock().ok()?;
        guard.map.get(key).copied().filter(|&v| v >= 8)
    }

    pub fn get_cached_only(&self, minecraft_version: &str) -> Option<u32> {
        let key = minecraft_version.trim();
        if key.is_empty() {
            return None;
        }
        if let Err(err) = self.load_cache() {
            crate::logging::AppLogger::warn_with_detail(
                "java_req",
                "Failed to read local Java requirement cache",
                &err,
            );
        }
        self.get_cached(key)
    }

    pub fn record_from_version_json(
        &self,
        minecraft_version: &str,
        version_json: &str,
    ) -> CoreResult<u32> {
        let major = parse_java_major_from_version_json(version_json)?;
        let mut guard = self
            .memory
            .lock()
            .map_err(|_| CoreError::java("Java requirement cache lock is poisoned"))?;
        guard.map.insert(minecraft_version.trim().to_owned(), major);
        guard.loaded = true;
        self.save_cache_locked(&mut guard)?;
        Ok(major)
    }

    fn save_cache_locked(&self, guard: &mut JavaReqCache) -> CoreResult<()> {
        let bytes = serde_json::to_vec(&guard.map).map_err(|e| {
            CoreError::java(format!("Failed to serialize Java requirement cache: {e}"))
        })?;
        SafeFileSystem::write_atomic(&self.cache_path, &bytes)?;
        if let Ok(meta) = fs::metadata(&self.cache_path) {
            guard.last_modified = meta.modified().ok();
            guard.last_len = meta.len();
        }
        Ok(())
    }

    pub fn resolve_required_major(&self, minecraft_version: &str) -> CoreResult<u32> {
        let key = minecraft_version.trim();
        if key.is_empty() {
            return Err(CoreError::java("Minecraft version cannot be empty"));
        }
        if let Err(err) = self.load_cache() {
            crate::logging::AppLogger::warn_with_detail(
                "java_req",
                "Failed to read local Java requirement cache; querying official API",
                &err,
            );
        }
        if let Some(cached) = self.get_cached(key) {
            return Ok(cached);
        }

        use msm_core::HttpPort;
        let http = crate::http::HttpDownloadClient::new(
            "MinecraftServerManager/3.0",
            std::time::Duration::from_secs(15),
        )?;
        let allowed = ["launchermeta.mojang.com", "piston-meta.mojang.com"];
        let manifest_json = http.get_text(
            crate::loaders::MOJANG_VERSION_MANIFEST_URL,
            &allowed,
            8 * 1024 * 1024,
        )?;
        let urls = parse_manifest_release_urls(&manifest_json)?;
        let ver_url = urls.get(key).ok_or_else(|| {
            CoreError::java(format!(
                "Release version {key} was not found in Mojang manifest; unable to determine required Java version"
            ))
        })?;
        let version_json = http.get_text(ver_url, &allowed, 4 * 1024 * 1024)?;
        self.record_from_version_json(key, &version_json)
    }

    pub fn preload_all_stable_requirements(&self) -> CoreResult<usize> {
        use msm_core::HttpPort;
        if let Err(err) = self.load_cache() {
            crate::logging::AppLogger::warn_with_detail(
                "java_req",
                "Failed to read local Java requirement cache before background preload",
                &err,
            );
        }
        let existing_keys: std::collections::BTreeSet<String> = self
            .memory
            .lock()
            .map(|g| g.map.keys().cloned().collect())
            .unwrap_or_default();

        let http = crate::http::HttpDownloadClient::new(
            "MinecraftServerManager/3.0",
            std::time::Duration::from_secs(15),
        )?;
        let allowed = ["launchermeta.mojang.com", "piston-meta.mojang.com"];
        let manifest_json = http.get_text(
            crate::loaders::MOJANG_VERSION_MANIFEST_URL,
            &allowed,
            8 * 1024 * 1024,
        )?;
        let urls = parse_manifest_release_urls(&manifest_json)?;
        let missing: Vec<(String, String)> = urls
            .into_iter()
            .filter(|(k, _)| !existing_keys.contains(k))
            .collect();
        if missing.is_empty() {
            return Ok(0);
        }

        let mut added = 0usize;
        for chunk in missing.chunks(6) {
            let results: Vec<(String, Option<u32>)> = std::thread::scope(|s| {
                let handles: Vec<_> = chunk
                    .iter()
                    .map(|(ver, url)| {
                        let http_ref = &http;
                        s.spawn(move || {
                            let parsed = http_ref
                                .get_text(url, &allowed, 4 * 1024 * 1024)
                                .ok()
                                .and_then(|json| {
                                    #[derive(serde::Deserialize)]
                                    struct VersionDetailJson {
                                        #[serde(default)]
                                        downloads: Option<VersionDownloadsJson>,
                                        #[serde(rename = "javaVersion", default)]
                                        java_version: Option<JavaVersionMajorJson>,
                                        #[serde(rename = "java_version", default)]
                                        java_version_alt: Option<JavaVersionAltJson>,
                                    }
                                    #[derive(serde::Deserialize)]
                                    struct VersionDownloadsJson {
                                        #[serde(default)]
                                        server: Option<DownloadUrlJson>,
                                    }
                                    #[derive(serde::Deserialize)]
                                    struct DownloadUrlJson {
                                        #[serde(default)]
                                        url: Option<String>,
                                    }
                                    #[derive(serde::Deserialize)]
                                    struct JavaVersionMajorJson {
                                        #[serde(rename = "majorVersion", default)]
                                        major_version: Option<u64>,
                                    }
                                    #[derive(serde::Deserialize)]
                                    struct JavaVersionAltJson {
                                        #[serde(default)]
                                        major: Option<u64>,
                                    }
                                    let val =
                                        serde_json::from_str::<VersionDetailJson>(&json).ok()?;
                                    let has_server_download = val
                                        .downloads
                                        .and_then(|d| d.server)
                                        .and_then(|s| s.url)
                                        .is_some_and(|u| !u.trim().is_empty());
                                    if !has_server_download {
                                        return None;
                                    }
                                    let major = val
                                        .java_version
                                        .and_then(|v| v.major_version)
                                        .or_else(|| val.java_version_alt.and_then(|v| v.major));
                                    Some(match major {
                                        Some(m) if m >= 8 && m <= u64::from(u32::MAX) => m as u32,
                                        _ => 8,
                                    })
                                });
                            (ver.clone(), parsed)
                        })
                    })
                    .collect();
                handles.into_iter().filter_map(|h| h.join().ok()).collect()
            });
            let mut batch = Vec::new();
            for (ver, maybe_major) in results {
                if let Some(major) = maybe_major {
                    batch.push((ver, major));
                }
            }
            if batch.is_empty() {
                continue;
            }
            let batch_count = batch.len();
            let mut guard = self
                .memory
                .lock()
                .map_err(|_| CoreError::java("Java requirement cache lock is poisoned"))?;
            for (ver, major) in batch {
                guard.map.insert(ver, major);
            }
            guard.loaded = true;
            self.save_cache_locked(&mut guard)?;
            drop(guard);
            added += batch_count;
        }
        Ok(added)
    }
}
