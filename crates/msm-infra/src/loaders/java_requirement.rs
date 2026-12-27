//! 依 Mojang 官方版本 JSON 查詢並快取 Java 主版本需求（未標記 javaVersion 一律為 Java 8）。

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

use msm_core::{CoreError, CoreResult};
use serde_json::Value;

use crate::fs::SafeFileSystem;

/// Mojang 官方版本清單快取檔名。
pub const JAVA_REQUIREMENTS_CACHE_FILE: &str = "minecraft_java_requirements.json";

/// 從已解析的 Mojang 版本 JSON 物件取得 javaVersion.majorVersion。
/// 依據官方規則：缺少 javaVersion 或 majorVersion 欄位時，回傳 Java 8（絕不以版本號碼硬猜）。
pub fn parse_java_major_from_value(value: &Value) -> CoreResult<u32> {
    if !value.is_object() {
        return Err(CoreError::java("Mojang 版本 JSON 根元素必須為物件"));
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

/// 解析 Mojang 官方版本套件 JSON 的 javaVersion.majorVersion。
/// 依據官方規則：缺少 javaVersion 或 majorVersion 欄位時，回傳 Java 8（絕不以版本號碼硬猜）。
pub fn parse_java_major_from_version_json(json: &str) -> CoreResult<u32> {
    let value: Value = serde_json::from_str(json)
        .map_err(|e| CoreError::java(format!("解析 Mojang 版本 JSON 失敗：{e}")))?;
    parse_java_major_from_value(&value)
}

/// 從 version_manifest_v2.json 解析正式版（release）對應的套件 URL。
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
        .map_err(|e| CoreError::java(format!("解析 Mojang 版本清單失敗：{e}")))?;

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

/// 離線快取與查詢 Minecraft 對應的官方 Java 主版本需求。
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

    /// 載入本機快取（檔案未變更時直接命中行程級記憶體快取；不存在時回傳空表）。
    pub fn load_cache(&self) -> CoreResult<BTreeMap<String, u32>> {
        let meta = match fs::metadata(&self.cache_path) {
            Ok(m) => Some(m),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => {
                return Err(CoreError::java(format!(
                    "讀取 Java 需求快取資訊失敗：{err}"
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
                // 向下相容舊版可能以 { "requirements": { ... } } 或字串數值儲存的格式
                let raw_val: Value = serde_json::from_slice(content)
                    .map_err(|e| CoreError::java(format!("讀取 Java 需求快取失敗：{e}")))?;
                let obj = raw_val
                    .get("requirements")
                    .or_else(|| raw_val.get("Requirements"))
                    .and_then(Value::as_object)
                    .or_else(|| raw_val.as_object())
                    .ok_or_else(|| CoreError::java("Java 需求快取格式無效"))?;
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

    /// 取得快取中的 Java 主版本需求。
    pub fn get_cached(&self, minecraft_version: &str) -> Option<u32> {
        let key = minecraft_version.trim();
        let guard = self.memory.lock().ok()?;
        guard.map.get(key).copied().filter(|&v| v >= 8)
    }

    /// 僅查詢本機快取（每次透過 mtime/size 輕量檢查檔案是否已更新，絕不觸發網路請求）。
    pub fn get_cached_only(&self, minecraft_version: &str) -> Option<u32> {
        let key = minecraft_version.trim();
        if key.is_empty() {
            return None;
        }
        if let Err(err) = self.load_cache() {
            crate::logging::AppLogger::warn_with_detail(
                "java_req",
                "讀取本機 Java 需求快取失敗",
                &err,
            );
        }
        self.get_cached(key)
    }

    /// 寫入單筆官方查詢結果並原子保存快取。
    pub fn record_from_version_json(
        &self,
        minecraft_version: &str,
        version_json: &str,
    ) -> CoreResult<u32> {
        let major = parse_java_major_from_version_json(version_json)?;
        let mut guard = self
            .memory
            .lock()
            .map_err(|_| CoreError::java("Java 需求快取鎖狀態異常"))?;
        guard.map.insert(minecraft_version.trim().to_owned(), major);
        guard.loaded = true;
        let bytes = serde_json::to_vec(&guard.map)
            .map_err(|e| CoreError::java(format!("序列化 Java 需求快取失敗：{e}")))?;
        SafeFileSystem::write_atomic(&self.cache_path, &bytes)?;
        if let Ok(meta) = fs::metadata(&self.cache_path) {
            guard.last_modified = meta.modified().ok();
            guard.last_len = meta.len();
        }
        Ok(major)
    }

    /// 依 Mojang 官方 JSON 解析指定 Minecraft 版本所需之 Java 主版本（優先查快取，未命中時連線查詢並保存）。
    pub fn resolve_required_major(&self, minecraft_version: &str) -> CoreResult<u32> {
        let key = minecraft_version.trim();
        if key.is_empty() {
            return Err(CoreError::java("Minecraft 版本不可為空"));
        }
        if let Err(err) = self.load_cache() {
            crate::logging::AppLogger::warn_with_detail(
                "java_req",
                "解析 Java 需求前讀取本機快取失敗，將改由官方 API 查詢",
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
                "Mojang 官方清單中找不到正式版本 {key}，無法判定 Java 版本需求"
            ))
        })?;
        let version_json = http.get_text(ver_url, &allowed, 4 * 1024 * 1024)?;
        self.record_from_version_json(key, &version_json)
    }

    /// 背景批次預載所有尚未快取的 Mojang 正式版 Java 需求。
    /// 回傳本次新增寫入的筆數；已存在的快取項目會自動跳過。
    pub fn preload_all_stable_requirements(&self) -> CoreResult<usize> {
        use msm_core::HttpPort;
        if let Err(err) = self.load_cache() {
            crate::logging::AppLogger::warn_with_detail(
                "java_req",
                "背景預載 Java 需求前讀取本機快取失敗",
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
        // 適度並行抓取（每批最多 6 條執行緒），每完成一批即增量寫回快取，避免冷啟動期間長時間空白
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
                                    // 僅收錄具備官方 server 下載項的版本（強型別單次解析 JSON）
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
                .map_err(|_| CoreError::java("Java 需求快取鎖狀態異常"))?;
            for (ver, major) in batch {
                guard.map.insert(ver, major);
            }
            guard.loaded = true;
            let bytes = serde_json::to_vec(&guard.map)
                .map_err(|e| CoreError::java(format!("序列化 Java 需求快取失敗：{e}")))?;
            SafeFileSystem::write_atomic(&self.cache_path, &bytes)?;
            if let Ok(meta) = fs::metadata(&self.cache_path) {
                guard.last_modified = meta.modified().ok();
                guard.last_len = meta.len();
            }
            drop(guard);
            added += batch_count;
        }
        Ok(added)
    }
}
