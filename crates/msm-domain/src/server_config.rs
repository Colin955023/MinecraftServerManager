//! 不可變伺服器組態模型（經建構驗證）。

use crate::defaults::ServerDefaults;
use crate::error::DomainError;
use crate::loader::LoaderKind;
use crate::minecraft_version::MinecraftVersion;
use crate::server_name::ServerName;

/// 允許的排程備份間隔（小時，0 代表關閉）。
pub const ALLOWED_BACKUP_INTERVALS: &[u32] = &[0, 1, 3, 6, 12, 24];

/// 建立 ServerConfig 的完整欄位參數。
#[derive(Debug, Clone)]
pub struct ServerConfigParams {
    pub name: ServerName,
    pub minecraft_version: MinecraftVersion,
    pub loader_type: LoaderKind,
    pub loader_version: String,
    pub memory_max_mb: u32,
    pub memory_min_mb: Option<u32>,
    pub path: String,
    pub jvm_args: Vec<String>,
    pub backup_path: String,
    pub java_path: String,
    pub backup_interval_hours: u32,
}

/// 不可變且已通過不變條件檢查的伺服器組態。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    name: ServerName,
    minecraft_version: MinecraftVersion,
    loader_type: LoaderKind,
    loader_version: String,
    memory_max_mb: u32,
    memory_min_mb: Option<u32>,
    path: String,
    jvm_args: Vec<String>,
    backup_path: String,
    java_path: String,
    backup_interval_hours: u32,
}

impl ServerConfig {
    /// 驗證欄位並建立 ServerConfig。
    pub fn new(params: ServerConfigParams) -> Result<Self, DomainError> {
        if params.memory_max_mb == 0 {
            return Err(DomainError::new("最大記憶體必須大於 0 MB"));
        }
        if let Some(min_mb) = params.memory_min_mb {
            if min_mb == 0 {
                return Err(DomainError::new("最小記憶體必須大於 0 MB"));
            }
            if min_mb > params.memory_max_mb {
                return Err(DomainError::new("最小記憶體不可大於最大記憶體"));
            }
        }
        if !ALLOWED_BACKUP_INTERVALS.contains(&params.backup_interval_hours) {
            return Err(DomainError::new(format!(
                "不支援的排程備份間隔：{} 小時",
                params.backup_interval_hours
            )));
        }

        Ok(Self {
            name: params.name,
            minecraft_version: params.minecraft_version,
            loader_type: params.loader_type,
            loader_version: params.loader_version,
            memory_max_mb: params.memory_max_mb,
            memory_min_mb: params.memory_min_mb,
            path: params.path,
            jvm_args: params.jvm_args,
            backup_path: params.backup_path,
            java_path: params.java_path.trim().to_owned(),
            backup_interval_hours: params.backup_interval_hours,
        })
    }

    pub fn name(&self) -> &ServerName {
        &self.name
    }

    pub fn minecraft_version(&self) -> &MinecraftVersion {
        &self.minecraft_version
    }

    pub fn loader_type(&self) -> LoaderKind {
        self.loader_type
    }

    pub fn loader_version(&self) -> &str {
        &self.loader_version
    }

    pub fn memory_max_mb(&self) -> u32 {
        self.memory_max_mb
    }

    pub fn memory_min_mb(&self) -> Option<u32> {
        self.memory_min_mb
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn jvm_args(&self) -> &[String] {
        &self.jvm_args
    }

    pub fn backup_path(&self) -> &str {
        &self.backup_path
    }

    pub fn java_path(&self) -> &str {
        &self.java_path
    }

    pub fn backup_interval_hours(&self) -> u32 {
        self.backup_interval_hours
    }

    /// 實際生效之最小記憶體：未指定時取預設值與最大記憶體之較小者。
    pub fn effective_min_memory_mb(&self) -> u32 {
        self.memory_min_mb
            .unwrap_or_else(|| ServerDefaults::DEFAULT_MEMORY_MIN_MB.min(self.memory_max_mb))
    }

    pub fn has_custom_java(&self) -> bool {
        !self.java_path.trim().is_empty()
    }

    pub fn has_backup_path(&self) -> bool {
        !self.backup_path.trim().is_empty()
    }

    pub fn is_scheduled_backup_enabled(&self) -> bool {
        self.backup_interval_hours > 0
    }

    pub const fn content_dir_name(&self) -> &'static str {
        self.loader_type.descriptor().content_dir_name
    }

    pub const fn supports_core_upgrade(&self) -> bool {
        self.loader_type.descriptor().supports_upgrade
    }

    pub fn with_path(&self, path: impl Into<String>) -> Self {
        let mut next = self.clone();
        next.path = path.into();
        next
    }

    pub fn with_backup_interval_hours(&self, hours: u32) -> Self {
        let mut next = self.clone();
        next.backup_interval_hours = hours;
        next
    }

    pub fn with_memory(
        &self,
        memory_max_mb: u32,
        memory_min_mb: Option<u32>,
    ) -> Result<Self, DomainError> {
        Self::new(ServerConfigParams {
            memory_max_mb,
            memory_min_mb,
            ..self.to_params()
        })
    }

    pub fn with_backup_path(&self, backup_path: impl Into<String>) -> Self {
        let mut next = self.clone();
        next.backup_path = backup_path.into();
        next
    }

    pub fn with_backup_interval(&self, backup_interval_hours: u32) -> Result<Self, DomainError> {
        Self::new(ServerConfigParams {
            backup_interval_hours,
            ..self.to_params()
        })
    }

    pub fn with_loader(
        &self,
        minecraft_version: MinecraftVersion,
        loader_type: LoaderKind,
        loader_version: impl Into<String>,
    ) -> Self {
        let mut next = self.clone();
        next.minecraft_version = minecraft_version;
        next.loader_type = loader_type;
        next.loader_version = loader_version.into();
        next
    }

    pub fn with_java_path(&self, java_path: impl AsRef<str>) -> Self {
        let mut next = self.clone();
        next.java_path = java_path.as_ref().trim().to_owned();
        next
    }

    pub fn with_jvm_args(&self, jvm_args: Vec<String>) -> Self {
        let mut next = self.clone();
        next.jvm_args = jvm_args;
        next
    }

    fn to_params(&self) -> ServerConfigParams {
        ServerConfigParams {
            name: self.name.clone(),
            minecraft_version: self.minecraft_version.clone(),
            loader_type: self.loader_type,
            loader_version: self.loader_version.clone(),
            memory_max_mb: self.memory_max_mb,
            memory_min_mb: self.memory_min_mb,
            path: self.path.clone(),
            jvm_args: self.jvm_args.clone(),
            backup_path: self.backup_path.clone(),
            java_path: self.java_path.clone(),
            backup_interval_hours: self.backup_interval_hours,
        }
    }
}
