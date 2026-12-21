//! msm-core：核心工作流程、備份協調與抽象介面（僅依賴 msm-domain）。

pub mod backup_coordinator;
pub mod error;
pub mod jvm_policy;
pub mod memory;
pub mod ports;
pub mod properties_codec;
pub mod properties_metadata;

pub use backup_coordinator::{
    BackupMode, LiveBackupCoordinator, LiveBackupState, SaveOutputSignal, ScheduledBackupPolicy,
};
pub use error::{CoreError, CoreResult};
pub use jvm_policy::{INJECTED_JAVA_OPTION_VARIABLES, JvmOptionPolicy};
pub use memory::{
    MemoryCheckLevel, MemoryCheckResult, apply_memory_flags, calculate_memory_fraction_mb,
    check_server_memory, normalize_optional_min_memory_mb, parse_memory_setting,
    resolve_effective_min_memory_mb,
};
pub use ports::{
    DownloadExpectation, FileSystemPort, HashAlgorithm, HttpPort, JavaDetectorPort,
    JavaInstallerPort, JavaRuntimeInfo, ManagedProcessPort, ProcessInspectorPort,
    ProcessLaunchSpec, ProcessResourceSnapshot, ProcessRunnerPort, ProcessStartTimeStatus,
    RunningServerRegistryPort, ServerRegistryPort, TrackedServerProcess, ZipPort, ZipWriteSummary,
};
pub use properties_codec::{PropertiesDocumentCodec, ServerPropertiesValidator};
pub use properties_metadata::{
    COMMON_PROPERTY_KEYS, CUSTOM_PROPERTY_CATEGORY, KNOWN_PROPERTIES, PROPERTY_CATEGORIES,
    PropertyControlKind, PropertyMeta, ServerPropertiesMetadata,
};
