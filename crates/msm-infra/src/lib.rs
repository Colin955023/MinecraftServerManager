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
    MainWindowSettings, RunningServerRegistry, SafeScriptValidator, ServerConfigPayload,
    ServerPropertiesStore, ServerRegistryStore, SettingsManager, StartScriptWriter, UserSettings,
    WindowPreferences, normalize_exact_servers_root_path, normalize_servers_root_path,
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
    NetworkFilterMode, NetworkProbeService, ServerNetworkStatus, mask_address, mask_ipv4,
};
