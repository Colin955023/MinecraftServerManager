use std::cmp::Ordering;

use crate::error::{DomainError, DomainErrorKind};
use crate::flex_version::compare_mod_versions;
use crate::loader::LoaderKind;
use crate::minecraft_version::MinecraftVersion;

pub struct ServerUpgradePolicy;

impl ServerUpgradePolicy {
    pub fn validate_upgrade(
        loader: LoaderKind,
        current_mc: &MinecraftVersion,
        current_loader_ver: &str,
        target_mc: &MinecraftVersion,
        target_loader_ver: &str,
    ) -> Result<(), DomainError> {
        if !loader.descriptor().supports_upgrade {
            return Err(DomainError::from_kind(
                DomainErrorKind::LoaderUpgradeUnsupported(loader),
            ));
        }

        let target_loader = target_loader_ver.trim();
        if loader.descriptor().requires_explicit_loader_version && target_loader.is_empty() {
            return Err(DomainError::from_kind(
                DomainErrorKind::TargetLoaderVersionRequired,
            ));
        }

        match compare_mod_versions(target_mc.as_str(), current_mc.as_str()) {
            Ordering::Greater => Ok(()),
            Ordering::Less => Err(DomainError::from_kind(
                DomainErrorKind::MinecraftDowngradeUnsupported,
            )),
            Ordering::Equal => {
                let current_loader = current_loader_ver.trim();
                if target_loader.is_empty() || current_loader.is_empty() {
                    return Err(DomainError::from_kind(
                        DomainErrorKind::UpgradeVersionUnchanged,
                    ));
                }
                match compare_mod_versions(target_loader, current_loader) {
                    Ordering::Greater => Ok(()),
                    Ordering::Equal => Err(DomainError::from_kind(
                        DomainErrorKind::UpgradeVersionUnchanged,
                    )),
                    Ordering::Less => Err(DomainError::from_kind(
                        DomainErrorKind::LoaderDowngradeUnsupported,
                    )),
                }
            }
        }
    }
}
