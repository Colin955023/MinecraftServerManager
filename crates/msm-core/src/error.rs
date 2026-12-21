//! 核心層錯誤型別。

use std::fmt;

use msm_domain::DomainError;

/// 核心層與基礎設施層共用錯誤分類。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    Domain(DomainError),
    Io(String),
    Archive(String),
    Http(String),
    Process(String),
    Java(String),
    Config(String),
    Backup(String),
    Validation(String),
    Cancelled,
}

impl CoreError {
    pub fn io(message: impl Into<String>) -> Self {
        Self::Io(message.into())
    }

    pub fn archive(message: impl Into<String>) -> Self {
        Self::Archive(message.into())
    }

    pub fn http(message: impl Into<String>) -> Self {
        Self::Http(message.into())
    }

    pub fn process(message: impl Into<String>) -> Self {
        Self::Process(message.into())
    }

    pub fn java(message: impl Into<String>) -> Self {
        Self::Java(message.into())
    }

    pub fn config(message: impl Into<String>) -> Self {
        Self::Config(message.into())
    }

    pub fn backup(message: impl Into<String>) -> Self {
        Self::Backup(message.into())
    }

    pub fn validation(message: impl Into<String>) -> Self {
        Self::Validation(message.into())
    }
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Domain(err) => write!(f, "{err}"),
            Self::Io(msg)
            | Self::Archive(msg)
            | Self::Http(msg)
            | Self::Process(msg)
            | Self::Java(msg)
            | Self::Config(msg)
            | Self::Backup(msg)
            | Self::Validation(msg) => f.write_str(msg),
            Self::Cancelled => f.write_str("作業已取消"),
        }
    }
}

impl std::error::Error for CoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Domain(err) => Some(err),
            _ => None,
        }
    }
}

impl From<DomainError> for CoreError {
    fn from(value: DomainError) -> Self {
        Self::Domain(value)
    }
}

impl From<std::io::Error> for CoreError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value.to_string())
    }
}

/// 核心層標準回傳結果型別。
pub type CoreResult<T> = Result<T, CoreError>;
