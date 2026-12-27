//! 執行中伺服器行程登記（running_servers.json），以 PID 與啟動時間辨識遺留行程。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

static RUNNING_REGISTRY_FILE_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

use msm_core::{
    CoreError, CoreResult, ProcessInspectorPort, ProcessStartTimeStatus, RunningServerRegistryPort,
    TrackedServerProcess,
};
use serde::{Deserialize, Serialize};

use crate::fs::SafeFileSystem;

/// 啟動時間比對容差（1 秒，以 100ns UTC ticks 計）。
pub const START_TIME_TOLERANCE_TICKS: i64 = 10_000_000;

/// running_servers.json 單筆相容序列化結構（輸出 PascalCase，輸入相容 camelCase／PascalCase）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackedServerProcessPayload {
    #[serde(rename = "ServerName", alias = "serverName")]
    pub server_name: String,
    #[serde(rename = "Pid", alias = "pid")]
    pub pid: u32,
    #[serde(rename = "StartTimeUtcTicks", alias = "startTimeUtcTicks")]
    pub start_time_utc_ticks: i64,
    #[serde(rename = "LiveBackupActive", alias = "liveBackupActive", default)]
    pub live_backup_active: bool,
}

impl From<&TrackedServerProcess> for TrackedServerProcessPayload {
    fn from(value: &TrackedServerProcess) -> Self {
        Self {
            server_name: value.server_name.clone(),
            pid: value.pid,
            start_time_utc_ticks: value.start_time_utc_ticks,
            live_backup_active: value.live_backup_active,
        }
    }
}

impl From<TrackedServerProcessPayload> for TrackedServerProcess {
    fn from(value: TrackedServerProcessPayload) -> Self {
        Self {
            server_name: value.server_name,
            pid: value.pid,
            start_time_utc_ticks: value.start_time_utc_ticks,
            live_backup_active: value.live_backup_active,
        }
    }
}

enum ProcessMatch {
    Same,
    Gone,
    Unknown,
}

struct RegistryState {
    session: BTreeMap<String, TrackedServerProcess>,
    removed: HashSet<String>,
}

/// 執行中伺服器行程登記實作（原子寫入）。
pub struct RunningServerRegistry {
    file_path: PathBuf,
    inspector: Arc<dyn ProcessInspectorPort>,
    state: Mutex<RegistryState>,
}

impl RunningServerRegistry {
    pub const FILE_NAME: &'static str = "running_servers.json";

    pub fn new(user_data_dir: &Path, inspector: Arc<dyn ProcessInspectorPort>) -> Self {
        Self {
            file_path: user_data_dir.join(Self::FILE_NAME),
            inspector,
            state: Mutex::new(RegistryState {
                session: BTreeMap::new(),
                removed: HashSet::new(),
            }),
        }
    }

    /// 以預設 Win32ProcessInspector 建立執行中伺服器登記表。
    pub fn with_win32(user_data_dir: &Path) -> Self {
        Self::new(
            user_data_dir,
            Arc::new(crate::process::Win32ProcessInspector::new()),
        )
    }

    fn read_file_checked(&self) -> CoreResult<Vec<TrackedServerProcess>> {
        let raw = match SafeFileSystem::read_bytes_bounded(&self.file_path, 4 * 1024 * 1024) {
            Ok(bytes) => bytes,
            Err(err) => {
                if !self.file_path.exists() {
                    return Ok(Vec::new());
                }
                crate::logging::AppLogger::warn_with_detail(
                    "running_registry",
                    format!(
                        "讀取 running_servers.json 失敗 ({})",
                        self.file_path.display()
                    ),
                    &err,
                );
                return Err(err);
            }
        };
        let content = SafeFileSystem::strip_utf8_bom(&raw);
        match serde_json::from_slice::<Vec<TrackedServerProcessPayload>>(content) {
            Ok(items) => Ok(items.into_iter().map(Into::into).collect()),
            Err(err) => {
                crate::logging::AppLogger::warn_with_detail(
                    "running_registry",
                    format!(
                        "解析 running_servers.json 失敗 ({})",
                        self.file_path.display()
                    ),
                    &err,
                );
                if let Ok(bad) = SafeFileSystem::preserve_corrupt_file(&self.file_path) {
                    crate::logging::AppLogger::warn(
                        "running_registry",
                        format!("已將損毀的 running_servers.json 備份至：{}", bad.display()),
                    );
                }
                Err(CoreError::config(format!(
                    "running_servers.json 損毀無法解析，已拒絕覆寫以保留紀錄：{err}"
                )))
            }
        }
    }

    fn persist_merged(
        &self,
        session: &BTreeMap<String, TrackedServerProcess>,
        removed: &HashSet<String>,
        discard: Option<&dyn Fn(&TrackedServerProcess) -> bool>,
    ) -> CoreResult<()> {
        let _file_guard = RUNNING_REGISTRY_FILE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut merged: BTreeMap<String, TrackedServerProcess> = BTreeMap::new();
        for entry in self.read_file_checked()? {
            let key = entry.server_name.to_ascii_lowercase();
            if removed.contains(&key) {
                continue;
            }
            if discard.is_some_and(|pred| pred(&entry)) {
                continue;
            }
            merged.insert(key, entry);
        }
        for (k, v) in session {
            merged.insert(k.clone(), v.clone());
        }

        let payloads: Vec<TrackedServerProcessPayload> = merged.values().map(Into::into).collect();
        let json = serde_json::to_vec(&payloads)
            .map_err(|e| CoreError::config(format!("序列化行程登記檔失敗：{e}")))?;
        SafeFileSystem::write_atomic(&self.file_path, &json)
    }

    fn match_process(&self, entry: &TrackedServerProcess) -> ProcessMatch {
        match self.inspector.query_start_time(entry.pid) {
            ProcessStartTimeStatus::Found(actual) => {
                if actual.saturating_sub(entry.start_time_utc_ticks).abs()
                    <= START_TIME_TOLERANCE_TICKS
                {
                    ProcessMatch::Same
                } else {
                    ProcessMatch::Gone
                }
            }
            ProcessStartTimeStatus::AccessDenied => ProcessMatch::Unknown,
            ProcessStartTimeStatus::NotFound => ProcessMatch::Gone,
        }
    }
}

impl RunningServerRegistryPort for RunningServerRegistry {
    fn record(&self, server_name: &str, pid: u32) -> CoreResult<()> {
        let start_ticks = match self.inspector.query_start_time(pid) {
            ProcessStartTimeStatus::Found(ticks) => ticks,
            other => {
                crate::logging::AppLogger::warn(
                    "running_registry",
                    format!(
                        "無法取得伺服器「{server_name}」(PID {pid}) 的啟動時間（{other:?}），未寫入 running_servers.json"
                    ),
                );
                return Ok(());
            }
        };
        let mut guard = self
            .state
            .lock()
            .map_err(|_| CoreError::config("行程登記鎖狀態異常"))?;
        let key = server_name.to_ascii_lowercase();
        guard.removed.remove(&key);
        guard.session.insert(
            key,
            TrackedServerProcess {
                server_name: server_name.to_owned(),
                pid,
                start_time_utc_ticks: start_ticks,
                live_backup_active: false,
            },
        );
        self.persist_merged(&guard.session, &guard.removed, None)
    }

    fn set_live_backup_active(&self, server_name: &str, active: bool) -> CoreResult<()> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| CoreError::config("行程登記鎖狀態異常"))?;
        let key = server_name.to_ascii_lowercase();
        if let Some(entry) = guard.session.get_mut(&key) {
            if entry.live_backup_active == active {
                return Ok(());
            }
            entry.live_backup_active = active;
            return self.persist_merged(&guard.session, &guard.removed, None);
        }
        // 支援跨獨立實例在檔案鎖保護下直接更新磁碟紀錄（不加入 guard.session，避免干擾 find_orphans 或復活已移除紀錄）
        if guard.removed.contains(&key) {
            return Ok(());
        }
        let _file_guard = RUNNING_REGISTRY_FILE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut merged: BTreeMap<String, TrackedServerProcess> = BTreeMap::new();
        for entry in self.read_file_checked()? {
            let entry_key = entry.server_name.to_ascii_lowercase();
            if guard.removed.contains(&entry_key) {
                continue;
            }
            merged.insert(entry_key, entry);
        }
        for (k, v) in &guard.session {
            merged.insert(k.clone(), v.clone());
        }
        let Some(entry) = merged.get_mut(&key) else {
            return Ok(());
        };
        if entry.live_backup_active == active {
            return Ok(());
        }
        entry.live_backup_active = active;
        let payloads: Vec<TrackedServerProcessPayload> = merged.values().map(Into::into).collect();
        let json = serde_json::to_vec(&payloads)
            .map_err(|e| CoreError::config(format!("序列化行程登記檔失敗：{e}")))?;
        SafeFileSystem::write_atomic(&self.file_path, &json)
    }

    fn remove(&self, server_name: &str) -> CoreResult<()> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| CoreError::config("行程登記鎖狀態異常"))?;
        let key = server_name.to_ascii_lowercase();
        guard.session.remove(&key);
        guard.removed.insert(key);
        self.persist_merged(&guard.session, &guard.removed, None)
    }

    fn find_orphans(&self) -> CoreResult<Vec<TrackedServerProcess>> {
        let guard = self
            .state
            .lock()
            .map_err(|_| CoreError::config("行程登記鎖狀態異常"))?;
        let _file_guard = RUNNING_REGISTRY_FILE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let tracked = self.read_file_checked()?;
        if tracked.is_empty() {
            return Ok(Vec::new());
        }

        let mut survivors = Vec::new();
        let mut dead = HashSet::new();
        for entry in tracked {
            let key = entry.server_name.to_ascii_lowercase();
            if guard.session.contains_key(&key) {
                continue;
            }
            if matches!(self.match_process(&entry), ProcessMatch::Gone) {
                dead.insert((key, entry.pid));
            } else {
                survivors.push(entry);
            }
        }

        if !dead.is_empty() {
            let mut merged: BTreeMap<String, TrackedServerProcess> = BTreeMap::new();
            for entry in &survivors {
                let key = entry.server_name.to_ascii_lowercase();
                if guard.removed.contains(&key) {
                    continue;
                }
                merged.insert(key, entry.clone());
            }
            for (k, v) in &guard.session {
                merged.insert(k.clone(), v.clone());
            }
            let payloads: Vec<TrackedServerProcessPayload> =
                merged.values().map(Into::into).collect();
            let json = serde_json::to_vec(&payloads)
                .map_err(|e| CoreError::config(format!("序列化行程登記檔失敗：{e}")))?;
            SafeFileSystem::write_atomic(&self.file_path, &json)?;
        }

        Ok(survivors)
    }

    fn terminate(&self, process: &TrackedServerProcess) -> CoreResult<bool> {
        let killed = match self.match_process(process) {
            ProcessMatch::Gone => true,
            ProcessMatch::Same | ProcessMatch::Unknown => self.inspector.kill_process_tree(
                process.pid,
                process.start_time_utc_ticks,
                START_TIME_TOLERANCE_TICKS,
            )?,
        };
        if killed {
            let guard = self
                .state
                .lock()
                .map_err(|_| CoreError::config("行程登記鎖狀態異常"))?;
            self.persist_merged(
                &guard.session,
                &guard.removed,
                Some(&|e| {
                    e.server_name.eq_ignore_ascii_case(&process.server_name) && e.pid == process.pid
                }),
            )?;
        }
        Ok(killed)
    }
}
