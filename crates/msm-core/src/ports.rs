use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use msm_domain::{ServerConfig, ServerName};

use crate::error::CoreResult;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackedServerProcess {
    pub server_name: String,
    pub pid: u32,
    pub start_time_utc_ticks: i64,
    pub live_backup_active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessStartTimeStatus {
    Found(i64),
    NotFound,
    AccessDenied,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaRuntimeInfo {
    pub path: String,
    pub major_version: u32,
    pub is_64_bit: bool,
    pub javaw_path: String,
    pub vendor: String,
    pub detailed_version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProcessResourceSnapshot {
    pub working_set_bytes: u64,
    pub private_working_set_bytes: u64,
    pub private_bytes: u64,
    pub kernel_time_100ns: u64,
    pub user_time_100ns: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashAlgorithm {
    Sha256,
    Sha512,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadExpectation {
    pub algorithm: HashAlgorithm,
    pub expected_hex: String,
    pub max_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ZipWriteSummary {
    pub entry_count: usize,
    pub total_bytes: u64,
    pub skipped_locked_files: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ProcessLaunchSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub working_dir: PathBuf,
    pub env_overrides: BTreeMap<String, Option<String>>,
    pub no_window: bool,
}

pub trait FileSystemPort: Send + Sync {
    fn resolve_stable_directory(&self, path: &Path, create: bool) -> CoreResult<PathBuf>;
    fn read_bytes_bounded(&self, path: &Path, max_bytes: u64) -> CoreResult<Vec<u8>>;
    fn write_atomic(&self, path: &Path, data: &[u8]) -> CoreResult<()>;
    fn preserve_corrupt_file(&self, path: &Path) -> CoreResult<PathBuf>;
}

pub trait ZipPort: Send + Sync {
    fn create_directory_archive(
        &self,
        source_dir: &Path,
        archive_path: &Path,
        skip_locked: bool,
    ) -> CoreResult<ZipWriteSummary>;
    fn extract_to_directory(&self, archive_path: &Path, destination_dir: &Path) -> CoreResult<()>;
}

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

pub trait ManagedProcessPort: Send {
    fn pid(&self) -> u32;
    fn write_stdin_line(&self, line: &str) -> CoreResult<()>;
    fn try_wait(&self) -> CoreResult<Option<i32>>;
    fn kill(&self) -> CoreResult<()>;
}

pub trait JavaDetectorPort: Send + Sync {
    fn detect_all(&self) -> CoreResult<Vec<JavaRuntimeInfo>>;
}

pub trait JavaInstallerPort: Send + Sync {
    fn install_major(&self, major_version: u32) -> CoreResult<()>;
    fn upgrade_package(&self, package_id: &str) -> CoreResult<()>;
}

pub trait ServerRegistryPort: Send + Sync {
    fn get_all(&self) -> CoreResult<Vec<ServerConfig>>;
    fn find(&self, name: &ServerName) -> CoreResult<Option<ServerConfig>>;
    fn upsert(&self, config: ServerConfig) -> CoreResult<()>;
    fn remove(&self, name: &ServerName) -> CoreResult<()>;
}

pub trait RunningServerRegistryPort: Send + Sync {
    fn record(&self, server_name: &str, pid: u32) -> CoreResult<()>;
    fn set_live_backup_active(&self, server_name: &str, active: bool) -> CoreResult<()>;
    fn remove(&self, server_name: &str) -> CoreResult<()>;
    fn find_orphans(&self) -> CoreResult<Vec<TrackedServerProcess>>;
    fn terminate(&self, process: &TrackedServerProcess) -> CoreResult<bool>;
}
