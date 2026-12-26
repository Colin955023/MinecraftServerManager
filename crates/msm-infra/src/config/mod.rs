//! 相容設定檔、伺服器清單、行程登記與啟動腳本模組。

pub mod properties_store;
pub mod running_registry;
pub mod server_registry;
pub mod start_script;
pub mod startup_import;
pub mod user_settings;

pub use properties_store::ServerPropertiesStore;
pub use running_registry::{
    RunningServerRegistry, START_TIME_TOLERANCE_TICKS, TrackedServerProcessPayload,
};
pub use server_registry::{OrderedRegistryMap, ServerConfigPayload, ServerRegistryStore};
pub use start_script::{SafeScriptValidator, StartScriptParams, StartScriptWriter};
pub use startup_import::{
    ExtractedLaunchSettings, analyze_server_startup_scripts, verify_and_cleanup_startup_scripts,
};
pub use user_settings::{
    MainWindowSettings, SettingsManager, UserSettings, WindowPreferences,
    normalize_exact_servers_root_path, normalize_servers_root_path, take_settings_load_warning,
};
