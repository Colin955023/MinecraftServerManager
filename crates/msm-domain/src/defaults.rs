//! 伺服器通用預設值與標準檔案名稱常數。

use std::time::Duration;

use crate::loader::LoaderKind;

/// 伺服器預設參數與標準檔名集中定義。
pub struct ServerDefaults;

impl ServerDefaults {
    pub const UNKNOWN_LOADER_VERSION: &'static str = "unknown";
    pub const MODS_DIR: &'static str = "mods";
    pub const PLUGINS_DIR: &'static str = "plugins";
    pub const DEFAULT_MEMORY_MAX_MB: u32 = 2048;
    pub const DEFAULT_MEMORY_MIN_MB: u32 = 1024;
    pub const DEFAULT_BACKUP_RETENTION_COUNT: u32 = 10;
    pub const MIN_BACKUP_RETENTION_COUNT: u32 = 1;
    pub const MAX_BACKUP_RETENTION_COUNT: u32 = 100;
    pub const GRACEFUL_STOP_TIMEOUT: Duration = Duration::from_secs(60);
    pub const DEFAULT_PORT: &'static str = "25565";
    pub const REGISTRY_FILE: &'static str = "servers.json";
    pub const LEGACY_REGISTRY_FILE: &'static str = "servers_config.json";
    pub const INTERNAL_PREFIX: &'static str = ".msm-";
    pub const SERVER_PROPERTIES_FILE: &'static str = "server.properties";
    pub const EULA_FILE: &'static str = "eula.txt";
    pub const OPS_FILE: &'static str = "ops.json";
    pub const WHITELIST_FILE: &'static str = "whitelist.json";
    pub const BANNED_PLAYERS_FILE: &'static str = "banned-players.json";
    pub const BANNED_IPS_FILE: &'static str = "banned-ips.json";
    pub const USER_CACHE_FILE: &'static str = "usercache.json";
    pub const USER_JVM_ARGS_FILE: &'static str = "user_jvm_args.txt";
    pub const BATCH_SCRIPT_EXT: &'static str = ".bat";
    pub const START_SERVER_BAT_FILE: &'static str = "start_server.bat";
    pub const SERVER_JAR_FILE: &'static str = "server.jar";
    pub const RUN_BAT_FILE: &'static str = "run.bat";
    pub const RUN_SH_FILE: &'static str = "run.sh";
    pub const WIN_ARGS_FILE: &'static str = "win_args.txt";
    pub const LOGS_DIR: &'static str = "logs";
    pub const LATEST_LOG_FILE: &'static str = "latest.log";
    pub const CRASH_REPORTS_DIR: &'static str = "crash-reports";
    pub const BACKUPS_DIR: &'static str = "backups";
    pub const LIBRARIES_DIR: &'static str = "libraries";
    pub const VERSIONS_DIR: &'static str = "versions";
    pub const DEFAULT_JAVA_COMMAND: &'static str = "java";

    /// 依載入器決定模組或外掛目錄名稱（Paper 使用 plugins，其餘使用 mods）。
    pub const fn content_dir_for(loader: LoaderKind) -> &'static str {
        loader.descriptor().content_dir_name
    }
}
