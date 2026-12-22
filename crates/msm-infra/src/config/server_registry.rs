//! 伺服器清單檔（servers.json）相容讀寫、mtime+size 快取與損毀保護。

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime};

use msm_core::{CoreError, CoreResult, ServerRegistryPort, normalize_optional_min_memory_mb};
use msm_domain::{
    ALLOWED_BACKUP_INTERVALS, LoaderKind, MinecraftVersion, ServerConfig, ServerConfigParams,
    ServerDefaults, ServerName,
};
use serde::{Deserialize, Serialize};

use crate::fs::SafeFileSystem;

/// servers.json 單筆 JSON 資料（完全相容 camelCase 欄位名）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfigPayload {
    #[serde(alias = "Name")]
    pub name: String,
    #[serde(alias = "MinecraftVersion", alias = "minecraft_version")]
    pub minecraft_version: String,
    #[serde(alias = "LoaderType", alias = "loader_type")]
    pub loader_type: String,
    #[serde(default, alias = "LoaderVersion", alias = "loader_version")]
    pub loader_version: String,
    #[serde(alias = "MemoryMaxMb", alias = "memory_max_mb", alias = "MemoryMaxMB")]
    pub memory_max_mb: u32,
    #[serde(
        default,
        alias = "MemoryMinMb",
        alias = "memory_min_mb",
        alias = "MemoryMinMB"
    )]
    pub memory_min_mb: Option<u32>,
    #[serde(default, alias = "Path")]
    pub path: Option<String>,
    #[serde(default, alias = "JvmArgs", alias = "jvm_args")]
    pub jvm_args: Vec<String>,
    #[serde(default, alias = "BackupPath", alias = "backup_path")]
    pub backup_path: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "JavaPath",
        alias = "java_path"
    )]
    pub java_path: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "BackupIntervalHours",
        alias = "backup_interval_hours"
    )]
    pub backup_interval_hours: Option<u32>,
}

impl ServerConfigPayload {
    pub fn from_domain(config: &ServerConfig) -> Self {
        Self {
            name: config.name().as_str().to_owned(),
            minecraft_version: config.minecraft_version().as_str().to_owned(),
            loader_type: loader_kind_to_json(config.loader_type()).to_owned(),
            loader_version: config.loader_version().to_owned(),
            memory_max_mb: config.memory_max_mb(),
            memory_min_mb: config.memory_min_mb(),
            path: Some(config.path().to_owned()),
            jvm_args: config.jvm_args().to_vec(),
            backup_path: Some(config.backup_path().to_owned()),
            java_path: (!config.java_path().trim().is_empty())
                .then(|| config.java_path().to_owned()),
            backup_interval_hours: (config.backup_interval_hours() > 0)
                .then_some(config.backup_interval_hours()),
        }
    }

    pub fn to_domain(&self, servers_root: &Path) -> Option<ServerConfig> {
        let name = ServerName::parse(&self.name).ok()?;
        let mc_ver = MinecraftVersion::parse(&self.minecraft_version).ok()?;
        let loader = LoaderKind::parse(&self.loader_type)?;
        let memory_max = if self.memory_max_mb > 0 {
            self.memory_max_mb
        } else {
            ServerDefaults::DEFAULT_MEMORY_MAX_MB
        };
        let memory_min = normalize_optional_min_memory_mb(self.memory_min_mb, memory_max);
        let path = self
            .path
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| servers_root.join(&self.name).to_string_lossy().into_owned());
        let backup_interval_hours = self
            .backup_interval_hours
            .filter(|h| ALLOWED_BACKUP_INTERVALS.contains(h))
            .unwrap_or(0);

        ServerConfig::new(ServerConfigParams {
            name,
            minecraft_version: mc_ver,
            loader_type: loader,
            loader_version: self.loader_version.clone(),
            memory_max_mb: memory_max,
            memory_min_mb: memory_min,
            path,
            jvm_args: self.jvm_args.clone(),
            backup_path: self.backup_path.clone().unwrap_or_default(),
            java_path: self.java_path.clone().unwrap_or_default(),
            backup_interval_hours,
        })
        .ok()
    }
}

struct RegistryCache {
    map: BTreeMap<String, ServerConfigPayload>,
    last_modified: Option<SystemTime>,
    last_len: u64,
    corrupt_preserved: bool,
}

static SHARED_REGISTRY_CACHES: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<RegistryCache>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn shared_cache_for(file_path: &Path) -> Arc<Mutex<RegistryCache>> {
    let key = PathBuf::from(file_path.to_string_lossy().to_ascii_lowercase());
    let mut map = SHARED_REGISTRY_CACHES
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    map.entry(key)
        .or_insert_with(|| {
            Arc::new(Mutex::new(RegistryCache {
                map: BTreeMap::new(),
                last_modified: None,
                last_len: u64::MAX,
                corrupt_preserved: false,
            }))
        })
        .clone()
}

/// 執行緒安全的 servers.json 存取器。
pub struct ServerRegistryStore {
    servers_root: PathBuf,
    file_path: PathBuf,
    cache: Arc<Mutex<RegistryCache>>,
}

impl ServerRegistryStore {
    pub fn new(servers_root: &Path) -> Self {
        let file_path = servers_root.join(ServerDefaults::REGISTRY_FILE);
        let cache = shared_cache_for(&file_path);
        Self {
            servers_root: servers_root.to_path_buf(),
            file_path,
            cache,
        }
    }

    /// 依名稱字串（不分大小寫）直接查詢單一伺服器設定（於鎖內查找，只複製命中項目）。
    pub fn find_by_str(&self, name: &str) -> CoreResult<Option<ServerConfig>> {
        let target = name.trim();
        if target.is_empty() {
            return Ok(None);
        }
        let mut guard = self
            .cache
            .lock()
            .map_err(|_| CoreError::config("伺服器清單鎖狀態異常"))?;
        self.load_or_refresh_locked(&mut guard, false)?;
        Ok(guard
            .map
            .iter()
            .find(|(k, v)| k.eq_ignore_ascii_case(target) || v.name.eq_ignore_ascii_case(target))
            .and_then(|(_, v)| v.to_domain(&self.servers_root)))
    }

    pub fn file_path(&self) -> &Path {
        &self.file_path
    }

    /// 取得目前清單內所有原始 JSON 條目複本。
    pub fn snapshot(&self) -> CoreResult<BTreeMap<String, ServerConfigPayload>> {
        let mut guard = self
            .cache
            .lock()
            .map_err(|_| CoreError::config("伺服器清單鎖狀態異常"))?;
        self.load_or_refresh_locked(&mut guard, false)?;
        Ok(guard.map.clone())
    }

    /// 新增或更新指定伺服器設定（讀取失敗或損毀無法備份 .bad 時拒絕覆寫）。
    pub fn set(&self, config: &ServerConfig) -> CoreResult<()> {
        let mut guard = self
            .cache
            .lock()
            .map_err(|_| CoreError::config("伺服器清單鎖狀態異常"))?;
        self.load_or_refresh_locked(&mut guard, true)?;
        let key_name = config.name().as_str();
        remove_case_insensitive(&mut guard.map, key_name);
        guard.map.insert(
            key_name.to_owned(),
            ServerConfigPayload::from_domain(config),
        );
        self.save_locked(&mut guard)
    }

    /// 依名稱（不分大小寫）移除伺服器設定。
    pub fn remove_by_name(&self, name: &str) -> CoreResult<()> {
        let mut guard = self
            .cache
            .lock()
            .map_err(|_| CoreError::config("伺服器清單鎖狀態異常"))?;
        self.load_or_refresh_locked(&mut guard, true)?;
        remove_case_insensitive(&mut guard.map, name);
        self.save_locked(&mut guard)
    }

    fn load_or_refresh_locked(&self, cache: &mut RegistryCache, for_write: bool) -> CoreResult<()> {
        let meta = match SafeFileSystem::retry_on_transient_io(3, Duration::from_millis(50), || {
            fs::metadata(&self.file_path)
        }) {
            Ok(m) => Some(m),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => {
                return Err(CoreError::config(format!(
                    "讀取伺服器清單資訊失敗 {}：{err}",
                    self.file_path.display()
                )));
            }
        };

        let Some(meta) = meta else {
            cache.map.clear();
            cache.last_modified = None;
            cache.last_len = u64::MAX;
            return Ok(());
        };

        let modified = meta.modified().ok();
        let len = meta.len();
        if cache.last_len == len && cache.last_modified == modified && !cache.corrupt_preserved {
            return Ok(());
        }

        let raw = SafeFileSystem::read_bytes_bounded(&self.file_path, 16 * 1024 * 1024)?;
        let content = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw);
        match serde_json::from_slice::<BTreeMap<String, ServerConfigPayload>>(content) {
            Ok(parsed) => {
                cache.map = parsed;
                cache.last_modified = modified;
                cache.last_len = len;
                cache.corrupt_preserved = false;
                Ok(())
            }
            Err(err) => {
                if !cache.corrupt_preserved {
                    match SafeFileSystem::preserve_corrupt_file(&self.file_path) {
                        Ok(_) => cache.corrupt_preserved = true,
                        Err(preserve_err) if for_write => {
                            return Err(CoreError::config(format!(
                                "伺服器清單檔損毀且無法備份為 .bad，已拒絕覆寫：{preserve_err}"
                            )));
                        }
                        Err(_) => {}
                    }
                }
                if for_write && !cache.corrupt_preserved {
                    return Err(CoreError::config(format!(
                        "伺服器清單檔無法解析，已停止寫入：{err}"
                    )));
                }
                cache.map.clear();
                cache.last_modified = modified;
                cache.last_len = len;
                Ok(())
            }
        }
    }

    fn save_locked(&self, cache: &mut RegistryCache) -> CoreResult<()> {
        let json = serde_json::to_vec(&cache.map)
            .map_err(|e| CoreError::config(format!("序列化伺服器清單失敗：{e}")))?;
        SafeFileSystem::write_atomic(&self.file_path, &json)?;
        cache.corrupt_preserved = false;
        if let Ok(meta) = fs::metadata(&self.file_path) {
            cache.last_modified = meta.modified().ok();
            cache.last_len = meta.len();
        }
        Ok(())
    }
}

impl ServerRegistryPort for ServerRegistryStore {
    fn get_all(&self) -> CoreResult<Vec<ServerConfig>> {
        let snapshot = self.snapshot()?;
        Ok(snapshot
            .values()
            .filter_map(|p| p.to_domain(&self.servers_root))
            .collect())
    }

    fn find(&self, name: &ServerName) -> CoreResult<Option<ServerConfig>> {
        let snapshot = self.snapshot()?;
        let target = name.as_str();
        Ok(snapshot
            .iter()
            .find(|(k, v)| k.eq_ignore_ascii_case(target) || v.name.eq_ignore_ascii_case(target))
            .and_then(|(_, v)| v.to_domain(&self.servers_root)))
    }

    fn upsert(&self, config: ServerConfig) -> CoreResult<()> {
        self.set(&config)
    }

    fn remove(&self, name: &ServerName) -> CoreResult<()> {
        self.remove_by_name(name.as_str())
    }
}

fn remove_case_insensitive(map: &mut BTreeMap<String, ServerConfigPayload>, name: &str) {
    let matching_keys: Vec<String> = map
        .iter()
        .filter(|(k, v)| k.eq_ignore_ascii_case(name) || v.name.eq_ignore_ascii_case(name))
        .map(|(k, _)| k.clone())
        .collect();
    for key in matching_keys {
        map.remove(&key);
    }
}

const fn loader_kind_to_json(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Unknown => "Unknown",
        LoaderKind::Paper => "Paper",
        LoaderKind::Fabric => "Fabric",
        LoaderKind::Forge => "Forge",
        LoaderKind::NeoForge => "NeoForge",
        LoaderKind::Quilt => "Quilt",
        LoaderKind::Vanilla => "Vanilla",
    }
}
