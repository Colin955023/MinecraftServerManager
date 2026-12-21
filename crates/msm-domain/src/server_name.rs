//! 經驗證的伺服器名稱值物件（符合 Windows 檔名與內部保留路徑規則）。

use std::fmt;

use crate::defaults::ServerDefaults;
use crate::error::DomainError;

const RESERVED_DEVICES: &[&str] = &["CON", "PRN", "AUX", "NUL", "CLOCK$", "CONIN$", "CONOUT$"];

/// 經驗證的伺服器名稱。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ServerName(String);

impl ServerName {
    pub const DEFAULT_MAX_LENGTH: usize = 100;

    /// 使用預設上限驗證並建立 ServerName。
    pub fn parse(value: &str) -> Result<Self, DomainError> {
        Self::parse_with_max_len(value, Self::DEFAULT_MAX_LENGTH)
    }

    /// 使用指定字元上限驗證並建立 ServerName。
    pub fn parse_with_max_len(value: &str, max_len: usize) -> Result<Self, DomainError> {
        if max_len == 0 {
            return Err(DomainError::new("伺服器名稱上限必須大於 0"));
        }

        if value.is_empty() || value.trim().len() != value.len() {
            return Err(DomainError::new("伺服器名稱不可為空白或包含前後空白"));
        }

        if value.chars().count() > max_len {
            return Err(DomainError::new(format!(
                "伺服器名稱過長（上限 {max_len} 字元）"
            )));
        }

        // 內部保留路徑先檢查，避免 .issues、.msm- 被誤報為一般檔名錯誤。
        if value.eq_ignore_ascii_case(".issues")
            || value.eq_ignore_ascii_case(ServerDefaults::REGISTRY_FILE)
            || value.eq_ignore_ascii_case(ServerDefaults::LEGACY_REGISTRY_FILE)
            || value
                .to_ascii_lowercase()
                .starts_with(ServerDefaults::INTERNAL_PREFIX)
        {
            return Err(DomainError::new("伺服器名稱與程式內部保留路徑衝突"));
        }

        if value == "."
            || value == ".."
            || value.ends_with('.')
            || value.ends_with(' ')
            || value.chars().any(is_invalid_windows_char)
        {
            return Err(DomainError::new("伺服器名稱不可包含路徑片段或不合法字元"));
        }

        let base = base_name_before_dot(value);
        if base.is_empty() || is_device_base_name(base) {
            return Err(DomainError::new("伺服器名稱不符合 Windows 檔名規則"));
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

/// 檢查字串是否為 Windows 保留裝置名稱（CON、PRN、COM1、COM¹、LPT1 等）。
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
