use std::fmt;

use crate::loader::LoaderKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainErrorKind {
    InvalidMinecraftVersion(String),
    MaxMemoryMustBePositive,
    MinMemoryMustBePositive,
    MinMemoryExceedsMax,
    UnsupportedBackupInterval(u32),
    ServerNameMaxLengthInvalid,
    ServerNameEmptyOrWhitespace,
    ServerNameTooLong { max_len: usize },
    ServerNameReservedPath,
    ServerNameInvalidChars,
    ServerNameInvalidWindowsName,
    LoaderUpgradeUnsupported(LoaderKind),
    TargetLoaderVersionRequired,
    MinecraftDowngradeUnsupported,
    UpgradeVersionUnchanged,
    LoaderDowngradeUnsupported,
    Custom(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainError {
    kind: DomainErrorKind,
}

impl DomainError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            kind: DomainErrorKind::Custom(message.into()),
        }
    }

    pub fn from_kind(kind: DomainErrorKind) -> Self {
        Self { kind }
    }

    pub fn kind(&self) -> &DomainErrorKind {
        &self.kind
    }
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            DomainErrorKind::InvalidMinecraftVersion(shown) => {
                if shown.is_empty() {
                    f.write_str("Invalid Minecraft version: (empty)")
                } else {
                    write!(f, "Invalid Minecraft version: {shown}")
                }
            }
            DomainErrorKind::MaxMemoryMustBePositive => {
                f.write_str("Maximum memory must be greater than 0 MB")
            }
            DomainErrorKind::MinMemoryMustBePositive => {
                f.write_str("Minimum memory must be greater than 0 MB")
            }
            DomainErrorKind::MinMemoryExceedsMax => {
                f.write_str("Minimum memory cannot exceed maximum memory")
            }
            DomainErrorKind::UnsupportedBackupInterval(hours) => {
                write!(f, "Unsupported scheduled backup interval: {hours} hours")
            }
            DomainErrorKind::ServerNameMaxLengthInvalid => {
                f.write_str("Server name maximum length must be greater than 0")
            }
            DomainErrorKind::ServerNameEmptyOrWhitespace => {
                f.write_str("Server name cannot be empty or have leading/trailing spaces")
            }
            DomainErrorKind::ServerNameTooLong { max_len } => {
                write!(f, "Server name is too long (maximum {max_len} characters)")
            }
            DomainErrorKind::ServerNameReservedPath => {
                f.write_str("Server name conflicts with an internal reserved path")
            }
            DomainErrorKind::ServerNameInvalidChars => {
                f.write_str("Server name cannot contain path separators or invalid characters")
            }
            DomainErrorKind::ServerNameInvalidWindowsName => {
                f.write_str("Server name violates Windows filename rules")
            }
            DomainErrorKind::LoaderUpgradeUnsupported(loader) => {
                write!(
                    f,
                    "{} loader does not support one-click core upgrades",
                    loader.descriptor().display_name
                )
            }
            DomainErrorKind::TargetLoaderVersionRequired => {
                f.write_str("Please select a target loader version first")
            }
            DomainErrorKind::MinecraftDowngradeUnsupported => {
                f.write_str("Downgrading Minecraft version is not supported")
            }
            DomainErrorKind::UpgradeVersionUnchanged => {
                f.write_str("Target version is the same as the current version")
            }
            DomainErrorKind::LoaderDowngradeUnsupported => {
                f.write_str("Downgrading loader version is not supported")
            }
            DomainErrorKind::Custom(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for DomainError {}
