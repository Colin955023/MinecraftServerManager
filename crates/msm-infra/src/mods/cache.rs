use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use msm_core::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};

use crate::fs::SafeFileSystem;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ModCacheEntry {
    #[serde(rename = "FileSizeBytes", alias = "fileSizeBytes", default)]
    pub file_size_bytes: u64,
    #[serde(
        rename = "LastWriteTimeUtcTicks",
        alias = "lastWriteTimeUtcTicks",
        default
    )]
    pub last_write_time_utc_ticks: i64,
    #[serde(rename = "Metadata", alias = "metadata", default)]
    pub metadata: BTreeMap<String, String>,
    #[serde(rename = "Hashes", alias = "hashes", default)]
    pub hashes: BTreeMap<String, String>,
}

static MOD_INDEX_SAVE_LOCK: std::sync::LazyLock<std::sync::Mutex<()>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(()));

pub struct ModIndexPersistence {
    index_path: PathBuf,
    entries: BTreeMap<String, ModCacheEntry>,
}

impl ModIndexPersistence {
    pub fn open(mods_dir: &Path) -> CoreResult<Self> {
        let stable_mods = SafeFileSystem::resolve_stable_directory(mods_dir, true)?;
        let cache_dir =
            SafeFileSystem::resolve_stable_directory(&stable_mods.join(".modcache"), true)?;
        if !msm_win32::set_hidden_attribute(&cache_dir) {
            crate::AppLogger::warn(
                "mods",
                format!(
                    "Failed to set hidden attribute on .modcache: {}",
                    cache_dir.display()
                ),
            );
        }
        let index_path = cache_dir.join("mod_index.json");
        let entries = if index_path.exists() {
            let raw = SafeFileSystem::read_bytes_bounded(&index_path, 8 * 1024 * 1024)?;
            let content = SafeFileSystem::strip_utf8_bom(&raw);
            serde_json::from_slice(content).unwrap_or_else(|err| {
                crate::AppLogger::warn(
                    "mods",
                    format!(
                        "Failed to parse mod index cache ({}); rebuilding: {err}",
                        index_path.display()
                    ),
                );
                BTreeMap::new()
            })
        } else {
            BTreeMap::new()
        };
        Ok(Self {
            index_path,
            entries,
        })
    }

    pub fn get_metadata(
        &self,
        file_name: &str,
        file_size: u64,
        mtime_ticks: i64,
    ) -> Option<&BTreeMap<String, String>> {
        let entry = self.entries.get(file_name)?;
        if entry.file_size_bytes == file_size && entry.last_write_time_utc_ticks == mtime_ticks {
            Some(&entry.metadata)
        } else {
            None
        }
    }

    pub fn put_metadata(
        &mut self,
        file_name: &str,
        metadata: BTreeMap<String, String>,
        file_size: u64,
        mtime_ticks: i64,
    ) {
        let entry = self.entries.entry(file_name.to_owned()).or_default();
        if entry.file_size_bytes != file_size || entry.last_write_time_utc_ticks != mtime_ticks {
            entry.hashes.clear();
        }
        entry.file_size_bytes = file_size;
        entry.last_write_time_utc_ticks = mtime_ticks;
        entry.metadata = metadata;
    }

    pub fn get_hash(
        &self,
        file_name: &str,
        algorithm: &str,
        file_size: u64,
        mtime_ticks: i64,
    ) -> Option<&str> {
        let entry = self.entries.get(file_name)?;
        if entry.file_size_bytes == file_size && entry.last_write_time_utc_ticks == mtime_ticks {
            entry.hashes.get(algorithm).map(String::as_str)
        } else {
            None
        }
    }

    pub fn put_hash(
        &mut self,
        file_name: &str,
        algorithm: &str,
        hash: &str,
        file_size: u64,
        mtime_ticks: i64,
    ) {
        let entry = self.entries.entry(file_name.to_owned()).or_default();
        if entry.file_size_bytes != file_size || entry.last_write_time_utc_ticks != mtime_ticks {
            entry.metadata.clear();
            entry.hashes.clear();
        }
        entry.file_size_bytes = file_size;
        entry.last_write_time_utc_ticks = mtime_ticks;
        entry.hashes.insert(algorithm.to_owned(), hash.to_owned());
    }

    pub fn cleanup_stale(&mut self, existing_files: &[String]) {
        let valid: HashSet<String> = existing_files
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect();
        self.entries
            .retain(|k, _| valid.contains(&k.to_ascii_lowercase()));
    }

    pub fn save(&self) -> CoreResult<()> {
        let _guard = MOD_INDEX_SAVE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let bytes = serde_json::to_vec(&self.entries)
            .map_err(|e| CoreError::config(format!("Failed to serialize mod cache index: {e}")))?;
        SafeFileSystem::write_atomic(&self.index_path, &bytes)
    }
}
