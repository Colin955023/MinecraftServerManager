//! msm-domain：純領域資料、版本規則與安全策略（不含任何 I/O 與系統 API）。

pub mod defaults;
pub mod error;
pub mod flex_version;
pub mod loader;
pub mod minecraft_version;
pub mod numeric_segment;
pub mod server_config;
pub mod server_name;
pub mod upgrade_policy;

pub use defaults::ServerDefaults;
pub use error::DomainError;
pub use flex_version::{FlexVersion, compare_mod_versions, normalize_mod_version};
pub use loader::{LoaderDescriptor, LoaderKind, LoaderLayout};
pub use minecraft_version::MinecraftVersion;
pub use numeric_segment::{
    compare_numeric_segments, compare_numeric_segments_trimming_zeros, trim_leading_zeros,
};
pub use server_config::{ALLOWED_BACKUP_INTERVALS, ServerConfig, ServerConfigParams};
pub use server_name::{ServerName, is_windows_device_name};
pub use upgrade_policy::ServerUpgradePolicy;

/// 專案名稱常數。
pub const APP_NAME: &str = "MinecraftServerManager";
