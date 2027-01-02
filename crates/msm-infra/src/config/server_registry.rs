use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime};

use msm_core::{CoreError, CoreResult, ServerRegistryPort, normalize_optional_min_memory_mb};
use msm_domain::{
    ALLOWED_BACKUP_INTERVALS, LoaderKind, MinecraftVersion, ServerConfig, ServerConfigParams,
    ServerDefaults, ServerName,
};
use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::fs::SafeFileSystem;
use crate::logging::AppLogger;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrderedRegistryMap {
    entries: Vec<(String, ServerConfigPayload)>,
}

impl OrderedRegistryMap {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &ServerConfigPayload)> {
        self.entries.iter().map(|(k, v)| (k, v))
    }

    pub fn values(&self) -> impl Iterator<Item = &ServerConfigPayload> {
        self.entries.iter().map(|(_, v)| v)
    }

    pub fn into_values(self) -> impl Iterator<Item = ServerConfigPayload> {
        self.entries.into_iter().map(|(_, v)| v)
    }

    pub fn upsert_in_place(&mut self, key: String, value: ServerConfigPayload) {
        if let Some(slot) = self
            .entries
            .iter_mut()
            .find(|(k, v)| k.eq_ignore_ascii_case(&key) || v.name.eq_ignore_ascii_case(&key))
        {
            let target_key = key.clone();
            slot.0 = key;
            slot.1 = value;
            let mut seen_first = false;
            self.entries.retain(|(k, v)| {
                let matches =
                    k.eq_ignore_ascii_case(&target_key) || v.name.eq_ignore_ascii_case(&target_key);
                if matches {
                    if !seen_first {
                        seen_first = true;
                        true
                    } else {
                        false
                    }
                } else {
                    true
                }
            });
            return;
        }
        self.entries.push((key, value));
    }

    pub fn remove_case_insensitive(&mut self, name: &str) {
        self.entries
            .retain(|(k, v)| !k.eq_ignore_ascii_case(name) && !v.name.eq_ignore_ascii_case(name));
    }
}

impl Serialize for OrderedRegistryMap {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.entries.len()))?;
        for (k, v) in &self.entries {
            map.serialize_entry(k, v)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for OrderedRegistryMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OrderedVisitor;

        impl<'de> Visitor<'de> for OrderedVisitor {
            type Value = OrderedRegistryMap;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("servers.json object map")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::with_capacity(access.size_hint().unwrap_or(0));
                while let Some((k, v)) = access.next_entry::<String, ServerConfigPayload>()? {
                    entries.push((k, v));
                }
                Ok(OrderedRegistryMap { entries })
            }
        }

        deserializer.deserialize_map(OrderedVisitor)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfigPayload {
    #[serde(alias = "Name")]
    pub name: String,
    #[serde(alias = "MinecraftVersion", alias = "minecraft_version")]
    pub minecraft_version: String,
    #[serde(alias = "LoaderType", alias = "loader_type")]
    pub loader_type: String,
    #[serde(
        default,
        deserialize_with = "crate::deserialize_null_default",
        alias = "LoaderVersion",
        alias = "loader_version"
    )]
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
    #[serde(
        default,
        deserialize_with = "crate::deserialize_null_default",
        alias = "JvmArgs",
        alias = "jvm_args"
    )]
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
        let name = match ServerName::parse(&self.name) {
            Ok(v) => v,
            Err(err) => {
                AppLogger::warn(
                    "registry",
                    format!("Skipping invalid server name entry ({}): {err}", self.name),
                );
                return None;
            }
        };
        let mc_ver = match MinecraftVersion::parse(&self.minecraft_version) {
            Ok(v) => v,
            Err(err) => {
                AppLogger::warn(
                    "registry",
                    format!(
                        "Skipping server '{}': invalid Minecraft version ({}): {err}",
                        self.name, self.minecraft_version
                    ),
                );
                return None;
            }
        };
        let Some(loader) = LoaderKind::parse(&self.loader_type) else {
            AppLogger::warn(
                "registry",
                format!(
                    "Skipping server '{}': unrecognized loader type ({})",
                    self.name, self.loader_type
                ),
            );
            return None;
        };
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

        match ServerConfig::new(ServerConfigParams {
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
        }) {
            Ok(cfg) => Some(cfg),
            Err(err) => {
                AppLogger::warn(
                    "registry",
                    format!(
                        "Skipping server '{}': config validation failed: {err}",
                        self.name
                    ),
                );
                None
            }
        }
    }
}

struct RegistryCache {
    map: OrderedRegistryMap,
    last_modified: Option<SystemTime>,
    last_len: u64,
    corrupt_preserved: bool,
    corrupt_active: bool,
    last_warning: Option<String>,
}

static SHARED_REGISTRY_CACHES: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<RegistryCache>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn shared_cache_for(file_path: &Path) -> Arc<Mutex<RegistryCache>> {
    let key = PathBuf::from(file_path.to_string_lossy().to_ascii_lowercase());
    let mut map = SHARED_REGISTRY_CACHES.lock().unwrap_or_else(|e| {
        AppLogger::warn(
            "registry",
            "Server registry cache mutex poisoned; recovering",
        );
        e.into_inner()
    });
    map.entry(key)
        .or_insert_with(|| {
            Arc::new(Mutex::new(RegistryCache {
                map: OrderedRegistryMap::new(),
                last_modified: None,
                last_len: u64::MAX,
                corrupt_preserved: false,
                corrupt_active: false,
                last_warning: None,
            }))
        })
        .clone()
}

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

    pub fn find_by_str(&self, name: &str) -> CoreResult<Option<ServerConfig>> {
        let target = name.trim();
        if target.is_empty() {
            return Ok(None);
        }
        let mut guard = self
            .cache
            .lock()
            .map_err(|_| CoreError::config("Server registry lock is poisoned"))?;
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

    pub fn take_last_warning(&self) -> Option<String> {
        let mut guard = self.cache.lock().ok()?;
        guard.last_warning.take()
    }

    pub fn snapshot(&self) -> CoreResult<OrderedRegistryMap> {
        let mut guard = self
            .cache
            .lock()
            .map_err(|_| CoreError::config("Server registry lock is poisoned"))?;
        self.load_or_refresh_locked(&mut guard, false)?;
        Ok(guard.map.clone())
    }

    pub fn set(&self, config: &ServerConfig) -> CoreResult<()> {
        let mut guard = self
            .cache
            .lock()
            .map_err(|_| CoreError::config("Server registry lock is poisoned"))?;
        self.load_or_refresh_locked(&mut guard, true)?;
        guard.map.upsert_in_place(
            config.name().as_str().to_owned(),
            ServerConfigPayload::from_domain(config),
        );
        self.save_locked(&mut guard)
    }

    pub fn remove_by_name(&self, name: &str) -> CoreResult<()> {
        let mut guard = self
            .cache
            .lock()
            .map_err(|_| CoreError::config("Server registry lock is poisoned"))?;
        self.load_or_refresh_locked(&mut guard, true)?;
        guard.map.remove_case_insensitive(name);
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
                    "Failed to read server registry metadata {}: {err}",
                    self.file_path.display()
                )));
            }
        };

        let Some(meta) = meta else {
            cache.map.clear();
            cache.last_modified = None;
            cache.last_len = u64::MAX;
            cache.corrupt_active = false;
            return Ok(());
        };

        let modified = meta.modified().ok();
        let len = meta.len();
        if cache.last_len == len
            && cache.last_modified == modified
            && (!for_write || !cache.corrupt_active)
        {
            return Ok(());
        }

        let raw = SafeFileSystem::read_bytes_bounded(&self.file_path, 16 * 1024 * 1024)?;
        let content = SafeFileSystem::strip_utf8_bom(&raw);
        match serde_json::from_slice::<OrderedRegistryMap>(content) {
            Ok(parsed) => {
                cache.map = parsed;
                cache.last_modified = modified;
                cache.last_len = len;
                cache.corrupt_preserved = false;
                cache.corrupt_active = false;
                Ok(())
            }
            Err(err) => {
                cache.corrupt_active = true;
                AppLogger::error_with_detail(
                    "registry",
                    format!(
                        "servers.json is corrupt and cannot be parsed ({})",
                        self.file_path.display()
                    ),
                    &err,
                );
                let mut warn_msg = format!(
                    "servers.json is corrupt and could not be parsed ({}). Check the .bad backup file; automatic overwrites are paused to prevent data loss.",
                    self.file_path.display()
                );
                if !cache.corrupt_preserved {
                    match SafeFileSystem::preserve_corrupt_file(&self.file_path) {
                        Ok(_) => cache.corrupt_preserved = true,
                        Err(preserve_err) if for_write => {
                            return Err(CoreError::config(format!(
                                "Server registry file is corrupt and could not be backed up to .bad; write refused: {preserve_err}"
                            )));
                        }
                        Err(preserve_err) => {
                            AppLogger::error_with_detail(
                                "registry",
                                format!(
                                    "Failed to back up corrupt servers.json to .bad ({})",
                                    self.file_path.display()
                                ),
                                &preserve_err,
                            );
                            warn_msg = format!(
                                "servers.json is corrupt and backing up to .bad failed: {preserve_err}"
                            );
                        }
                    }
                }
                cache.last_warning = Some(warn_msg);
                if for_write {
                    return Err(CoreError::config(format!(
                        "Server registry file is corrupt (.bad backup preserved); repair or move it before writing: {err}"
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
            .map_err(|e| CoreError::config(format!("Failed to serialize server registry: {e}")))?;
        SafeFileSystem::write_atomic(&self.file_path, &json)?;
        cache.corrupt_preserved = false;
        cache.corrupt_active = false;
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
        self.find_by_str(name.as_str())
    }

    fn upsert(&self, config: ServerConfig) -> CoreResult<()> {
        self.set(&config)
    }

    fn remove(&self, name: &ServerName) -> CoreResult<()> {
        self.remove_by_name(name.as_str())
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
