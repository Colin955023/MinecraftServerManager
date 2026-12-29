//! 核心一鍵升級規則判斷。

use std::cmp::Ordering;

use crate::error::DomainError;
use crate::flex_version::compare_mod_versions;
use crate::loader::LoaderKind;
use crate::minecraft_version::MinecraftVersion;

/// 伺服器核心升級策略。
pub struct ServerUpgradePolicy;

impl ServerUpgradePolicy {
    /// 檢查是否允許執行同載入器核心升級。
    ///
    /// 僅允許支援升級的載入器（Paper、Fabric、Quilt、Forge、NeoForge），
    /// 且目標 Minecraft 版本須較新，或同 Minecraft 版本下目標載入器版本較新。
    pub fn validate_upgrade(
        loader: LoaderKind,
        current_mc: &MinecraftVersion,
        current_loader_ver: &str,
        target_mc: &MinecraftVersion,
        target_loader_ver: &str,
    ) -> Result<(), DomainError> {
        if !loader.descriptor().supports_upgrade {
            return Err(DomainError::new(format!(
                "{} 載入器不支援核心一鍵升級",
                loader.descriptor().display_name
            )));
        }

        let target_loader = target_loader_ver.trim();
        if loader.descriptor().requires_explicit_loader_version && target_loader.is_empty() {
            return Err(DomainError::new("請先選擇目標載入器版本"));
        }

        match compare_mod_versions(target_mc.as_str(), current_mc.as_str()) {
            Ordering::Greater => Ok(()),
            Ordering::Less => Err(DomainError::new("不支援降級 Minecraft 版本")),
            Ordering::Equal => {
                let current_loader = current_loader_ver.trim();
                if target_loader.is_empty() || current_loader.is_empty() {
                    return Err(DomainError::new("目標版本與目前版本相同"));
                }
                match compare_mod_versions(target_loader, current_loader) {
                    Ordering::Greater => Ok(()),
                    Ordering::Equal => Err(DomainError::new("目標版本與目前版本相同")),
                    Ordering::Less => Err(DomainError::new("不支援降級載入器版本")),
                }
            }
        }
    }
}
