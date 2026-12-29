//! msm-infra：基礎設施層實作（檔案、ZIP、HTTP、設定檔、行程、Java）。

pub mod config;
pub mod fs;
pub mod http;
pub mod java;
pub mod loaders;
pub mod logging;
pub mod mods;
pub mod network;
pub mod process;
pub mod servers;
pub mod updater;

pub use config::{
    ExtractedLaunchSettings, MainWindowSettings, RunningServerRegistry, SafeScriptValidator,
    ServerConfigPayload, ServerPropertiesStore, ServerRegistryStore, SettingsManager,
    StartScriptWriter, UserSettings, WindowPreferences, analyze_server_startup_scripts,
    normalize_exact_servers_root_path, normalize_servers_root_path,
    verify_and_cleanup_startup_scripts,
};
pub use java::{
    JAVA_CACHE_FILE_NAME, JavaCacheEntry, JavaCachePayload, JavaRuntimeDetector,
    JavaVersionDetails, JavaVersionParser, JavaWingetInstaller, JavaWingetPackageCatalog,
    PortableExecutableInspector,
};
pub use process::{
    FILETIME_TO_UTC_TICKS_OFFSET, ManagedProcess, OutputStreamKind, ProcessOutputLine,
    ProcessRunner, Win32ProcessInspector, filetime_to_utc_ticks,
};

pub use fs::{
    BoundedZipWriter, FileSystemEntry, RuntimePaths, SafeFileSystem, SafeZipArchive,
    USER_DATA_ENV_VAR, ZipLimits,
};
pub use http::{
    HostCircuitBreaker, HostRateLimitPacer, HttpDownloadClient, HttpUrlPolicy, TrustedHostPolicy,
    compute_hex_digest, copy_stream_verified,
};
pub use logging::{AppLogger, mask_sensitive_data};
pub use network::{
    NetworkCandidateInfo, NetworkFilterMode, NetworkProbeService, ServerNetworkStatus,
    mask_address, mask_ipv4,
};

/// 相容外部或舊版 JSON 欄位明確為 `null` 的反序列化輔助函式（將 `null` 轉為 `T::default()`）。
pub(crate) fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + serde::Deserialize<'de>,
{
    use serde::Deserialize;
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}
