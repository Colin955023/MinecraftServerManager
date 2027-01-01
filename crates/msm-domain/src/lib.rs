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
pub use error::{DomainError, DomainErrorKind};
pub use flex_version::{FlexVersion, compare_mod_versions, normalize_mod_version};
pub use loader::{ContentKind, LoaderDescriptor, LoaderKind, LoaderLayout};
pub use minecraft_version::MinecraftVersion;
pub use numeric_segment::{compare_numeric_segments, trim_leading_zeros};
pub use server_config::{ALLOWED_BACKUP_INTERVALS, ServerConfig, ServerConfigParams};
pub use server_name::{ServerName, is_windows_device_name};
pub use upgrade_policy::ServerUpgradePolicy;

pub const APP_NAME: &str = "MinecraftServerManager";
