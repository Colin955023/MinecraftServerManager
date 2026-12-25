//! 核心層抽象介面（Ports）與跨層資料傳輸物件。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use msm_domain::{ServerConfig, ServerName};

use crate::error::CoreResult;

/// 已追蹤的執行中伺服器行程（相容 running_servers.json 欄位語義）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackedServerProcess {
    pub server_name: String,
    pub pid: u32,
    pub start_time_utc_ticks: i64,
    pub live_backup_active: bool,
}

/// 行程啟動時間查詢狀態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessStartTimeStatus {
    Found(i64),
    NotFound,
    AccessDenied,
}

/// 偵測到的 Java 執行環境資訊。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaRuntimeInfo {
    pub path: String,
    pub major_version: u32,
    pub is_64_bit: bool,
    pub javaw_path: String,
    pub vendor: String,
    pub detailed_version: String,
}

/// 行程資源快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProcessResourceSnapshot {
    pub working_set_bytes: u64,
    pub private_working_set_bytes: u64,
    pub private_bytes: u64,
    pub kernel_time_100ns: u64,
    pub user_time_100ns: u64,
}

/// HTTP 下載雜湊演算法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashAlgorithm {
    Sha256,
    Sha512,
}

/// HTTP 下載驗證規格。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadExpectation {
    pub algorithm: HashAlgorithm,
    pub expected_hex: String,
    pub max_bytes: u64,
}

/// 壓縮寫入結果統計。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ZipWriteSummary {
    pub entry_count: usize,
    pub total_bytes: u64,
    pub skipped_locked_files: Vec<String>,
}

/// 行程啟動規格。
#[derive(Debug, Clone)]
pub struct ProcessLaunchSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub working_dir: PathBuf,
    pub env_overrides: BTreeMap<String, Option<String>>,
    pub no_window: bool,
}

/// 檔案系統抽象介面。
pub trait FileSystemPort: Send + Sync {
    fn resolve_stable_directory(&self, path: &Path, create: bool) -> CoreResult<PathBuf>;
    fn read_bytes_bounded(&self, path: &Path, max_bytes: u64) -> CoreResult<Vec<u8>>;
    fn write_atomic(&self, path: &Path, data: &[u8]) -> CoreResult<()>;
    fn preserve_corrupt_file(&self, path: &Path) -> CoreResult<PathBuf>;
}

/// 安全壓縮檔抽象介面。
pub trait ZipPort: Send + Sync {
    fn create_directory_archive(
        &self,
        source_dir: &Path,
        archive_path: &Path,
        skip_locked: bool,
    ) -> CoreResult<ZipWriteSummary>;
    fn extract_to_directory(&self, archive_path: &Path, destination_dir: &Path) -> CoreResult<()>;
}

/// 安全 HTTP 用戶端抽象介面。
pub trait HttpPort: Send + Sync {
    fn get_text(&self, url: &str, allowed_hosts: &[&str], max_bytes: u64) -> CoreResult<String>;
    fn download_verified(
        &self,
        url: &str,
        destination: &Path,
        allowed_hosts: &[&str],
        expectation: &DownloadExpectation,
    ) -> CoreResult<()>;
}

/// 行程檢查抽象介面。
pub trait ProcessInspectorPort: Send + Sync {
    fn query_start_time(&self, pid: u32) -> ProcessStartTimeStatus;
    fn query_resources(&self, pid: u32) -> CoreResult<ProcessResourceSnapshot>;
    fn kill_process_tree(
        &self,
        pid: u32,
        expected_start_ticks: i64,
        tolerance_ticks: i64,
    ) -> CoreResult<bool>;
}

/// 行程啟動結果控制抽象介面。
pub trait ManagedProcessPort: Send {
    fn pid(&self) -> u32;
    fn write_stdin_line(&self, line: &str) -> CoreResult<()>;
    fn try_wait(&self) -> CoreResult<Option<i32>>;
    fn wait(&self) -> CoreResult<i32>;
    fn kill(&self) -> CoreResult<()>;
}

/// 行程執行器抽象介面。
pub trait ProcessRunnerPort: Send + Sync {
    fn spawn(&self, spec: &ProcessLaunchSpec) -> CoreResult<Box<dyn ManagedProcessPort>>;
}

/// Java 偵測器抽象介面。
pub trait JavaDetectorPort: Send + Sync {
    fn detect_all(&self) -> CoreResult<Vec<JavaRuntimeInfo>>;
}

/// Java 安裝器抽象介面。
pub trait JavaInstallerPort: Send + Sync {
    fn install_major(&self, major_version: u32) -> CoreResult<()>;
    fn upgrade_package(&self, package_id: &str) -> CoreResult<()>;
}

/// 伺服器組態清單存取抽象介面。
pub trait ServerRegistryPort: Send + Sync {
    fn get_all(&self) -> CoreResult<Vec<ServerConfig>>;
    fn find(&self, name: &ServerName) -> CoreResult<Option<ServerConfig>>;
    fn upsert(&self, config: ServerConfig) -> CoreResult<()>;
    fn remove(&self, name: &ServerName) -> CoreResult<()>;
}

/// 執行中伺服器登記抽象介面。
pub trait RunningServerRegistryPort: Send + Sync {
    fn record(&self, server_name: &str, pid: u32) -> CoreResult<()>;
    fn set_live_backup_active(&self, server_name: &str, active: bool) -> CoreResult<()>;
    fn remove(&self, server_name: &str) -> CoreResult<()>;
    fn find_orphans(&self) -> CoreResult<Vec<TrackedServerProcess>>;
    fn terminate(&self, process: &TrackedServerProcess) -> CoreResult<bool>;
}
