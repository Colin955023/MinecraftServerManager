use crate::defaults::ServerDefaults;
use crate::error::{DomainError, DomainErrorKind};
use crate::loader::LoaderKind;
use crate::minecraft_version::MinecraftVersion;
use crate::server_name::ServerName;

pub const ALLOWED_BACKUP_INTERVALS: &[u32] = &[0, 1, 3, 6, 12, 24];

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
    pub fn new(params: ServerConfigParams) -> Result<Self, DomainError> {
        if params.memory_max_mb == 0 {
            return Err(DomainError::from_kind(
                DomainErrorKind::MaxMemoryMustBePositive,
            ));
        }
        if let Some(min_mb) = params.memory_min_mb {
            if min_mb == 0 {
                return Err(DomainError::from_kind(
                    DomainErrorKind::MinMemoryMustBePositive,
                ));
            }
            if min_mb > params.memory_max_mb {
                return Err(DomainError::from_kind(DomainErrorKind::MinMemoryExceedsMax));
            }
        }
        if !ALLOWED_BACKUP_INTERVALS.contains(&params.backup_interval_hours) {
            return Err(DomainError::from_kind(
                DomainErrorKind::UnsupportedBackupInterval(params.backup_interval_hours),
            ));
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

    pub fn effective_min_memory_mb(&self) -> u32 {
        self.memory_min_mb
            .unwrap_or_else(|| ServerDefaults::DEFAULT_MEMORY_MIN_MB.min(self.memory_max_mb))
    }

    pub fn has_custom_java(&self) -> bool {
        !self.java_path.trim().is_empty()
    }

    pub fn is_scheduled_backup_enabled(&self) -> bool {
        self.backup_interval_hours > 0
    }

    pub const fn content_dir_name(&self) -> &'static str {
        self.loader_type.descriptor().content_dir_name
    }

    pub fn with_path(&self, path: impl Into<String>) -> Self {
        let mut next = self.clone();
        next.path = path.into();
        next
    }

    pub fn with_backup_interval_hours(&self, hours: u32) -> Result<Self, DomainError> {
        if !ALLOWED_BACKUP_INTERVALS.contains(&hours) {
            return Err(DomainError::from_kind(
                DomainErrorKind::UnsupportedBackupInterval(hours),
            ));
        }
        let mut next = self.clone();
        next.backup_interval_hours = hours;
        Ok(next)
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
}
