use std::fmt;

use crate::error::DomainError;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MinecraftVersion(String);

impl MinecraftVersion {
    pub fn parse(value: &str) -> Result<Self, DomainError> {
        let trimmed = value.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("unknown") {
            let shown = if trimmed.is_empty() {
                "（空白）"
            } else {
                trimmed
            };
            return Err(DomainError::new(format!("無效的 Minecraft 版本：{shown}")));
        }

        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for MinecraftVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for MinecraftVersion {
    fn as_ref(&self) -> &str {
        &self.0
    }
}
