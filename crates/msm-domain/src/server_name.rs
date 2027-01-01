use std::fmt;

use crate::defaults::ServerDefaults;
use crate::error::{DomainError, DomainErrorKind};

const RESERVED_DEVICES: &[&str] = &["CON", "PRN", "AUX", "NUL", "CLOCK$", "CONIN$", "CONOUT$"];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ServerName(String);

impl ServerName {
    pub const DEFAULT_MAX_LENGTH: usize = 100;

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        Self::parse_with_max_len(value, Self::DEFAULT_MAX_LENGTH)
    }

    fn parse_with_max_len(value: &str, max_len: usize) -> Result<Self, DomainError> {
        if max_len == 0 {
            return Err(DomainError::from_kind(
                DomainErrorKind::ServerNameMaxLengthInvalid,
            ));
        }

        if value.is_empty() || value.trim().len() != value.len() {
            return Err(DomainError::from_kind(
                DomainErrorKind::ServerNameEmptyOrWhitespace,
            ));
        }

        if value.chars().count() > max_len {
            return Err(DomainError::from_kind(DomainErrorKind::ServerNameTooLong {
                max_len,
            }));
        }

        if value.eq_ignore_ascii_case(".issues")
            || value.eq_ignore_ascii_case(ServerDefaults::REGISTRY_FILE)
            || value.eq_ignore_ascii_case(ServerDefaults::LEGACY_REGISTRY_FILE)
            || value
                .to_ascii_lowercase()
                .starts_with(ServerDefaults::INTERNAL_PREFIX)
        {
            return Err(DomainError::from_kind(
                DomainErrorKind::ServerNameReservedPath,
            ));
        }

        if value == "."
            || value == ".."
            || value.ends_with('.')
            || value.ends_with(' ')
            || value.chars().any(is_invalid_windows_char)
        {
            return Err(DomainError::from_kind(
                DomainErrorKind::ServerNameInvalidChars,
            ));
        }

        let base = base_name_before_dot(value);
        if base.is_empty() || is_device_base_name(base) {
            return Err(DomainError::from_kind(
                DomainErrorKind::ServerNameInvalidWindowsName,
            ));
        }

        Ok(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ServerName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for ServerName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

pub fn is_windows_device_name(value: &str) -> bool {
    let trimmed = value.trim_end_matches([' ', '.']);
    is_device_base_name(base_name_before_dot(trimmed))
}

fn base_name_before_dot(value: &str) -> &str {
    let prefix = value.split('.').next().unwrap_or(value);
    prefix.trim_end_matches([' ', '.'])
}

fn is_device_base_name(base: &str) -> bool {
    if RESERVED_DEVICES
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(base))
    {
        return true;
    }

    let mut chars = base.chars();
    let (Some(c0), Some(c1), Some(c2), Some(c3), None) = (
        chars.next(),
        chars.next(),
        chars.next(),
        chars.next(),
        chars.next(),
    ) else {
        return false;
    };

    let prefix_ok = (c0.eq_ignore_ascii_case(&'C')
        && c1.eq_ignore_ascii_case(&'O')
        && c2.eq_ignore_ascii_case(&'M'))
        || (c0.eq_ignore_ascii_case(&'L')
            && c1.eq_ignore_ascii_case(&'P')
            && c2.eq_ignore_ascii_case(&'T'));

    prefix_ok && matches!(c3, '1'..='9' | '¹' | '²' | '³')
}

fn is_invalid_windows_char(ch: char) -> bool {
    let code = ch as u32;
    code <= 0x1F
        || (0x7F..=0x9F).contains(&code)
        || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
}
