//! 伺服器偵測、匯入（資料夾／ZIP／.mrpack）與根目錄遷移模組。

pub mod backup;
pub mod import;
pub mod inspector;
pub mod mrpack;
pub mod players;
pub mod relocator;
pub mod upgrade;

pub use backup::{BackupResult, ServerBackupService};
pub use import::{
    ImportServerResult, ImportTransferMode, ServerImportWorkflow, suggest_import_server_name,
};
pub use inspector::{
    DetectedServerInfo, ServerInspector, ServerScanReport, calculate_directory_size_bytes,
    format_size_bytes,
};
pub use mrpack::{MRPACK_ALLOWED_HOSTS, MrpackFileEntry, MrpackManifest, MrpackPackageReader};
pub use players::{
    ServerBannedIpEntry, ServerBannedPlayerEntry, ServerOperatorEntry, ServerPlayerConfigBundle,
    ServerPlayerConfigStore, ServerUserCacheEntry, ServerWhitelistEntry,
};
pub use relocator::ServersRootRelocator;
pub use upgrade::{
    RealUpgradeHooks, ServerUpgradeWorkflow, UpgradeHooks, UpgradeOutcome, is_server_ready_line,
};
