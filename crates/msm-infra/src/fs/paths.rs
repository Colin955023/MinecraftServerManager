use std::env;
use std::path::{Component, Path, PathBuf};

use msm_core::{CoreError, CoreResult};
use msm_domain::APP_NAME;

use crate::fs::SafeFileSystem;

pub const USER_DATA_ENV_VAR: &str = "MSM_USER_DATA_DIR";

pub struct RuntimePaths;

impl RuntimePaths {
    pub fn user_data_dir() -> CoreResult<PathBuf> {
        let override_raw = env::var(USER_DATA_ENV_VAR).ok();
        let local_app_data = env::var("LOCALAPPDATA").ok();
        let user_profile = env::var("USERPROFILE").ok();
        Self::resolve_user_data_dir(
            override_raw.as_deref(),
            local_app_data.as_deref(),
            user_profile.as_deref(),
        )
    }

    pub fn resolve_user_data_dir(
        override_raw: Option<&str>,
        local_app_data: Option<&str>,
        user_profile: Option<&str>,
    ) -> CoreResult<PathBuf> {
        if let Some(raw) = override_raw
            && !raw.trim().is_empty()
        {
            let trimmed = raw.trim();
            if !is_fully_qualified_windows_path(trimmed) {
                return Err(CoreError::validation(format!(
                    "Environment variable {USER_DATA_ENV_VAR} must be a fully qualified absolute path: {raw}"
                )));
            }
            return Ok(PathBuf::from(trimmed));
        }

        let base = if let Some(local) = local_app_data
            && !local.trim().is_empty()
        {
            PathBuf::from(local.trim())
        } else if let Some(profile) = user_profile
            && !profile.trim().is_empty()
        {
            PathBuf::from(profile.trim()).join("AppData").join("Local")
        } else {
            return Err(CoreError::io(
                "Unable to resolve LOCALAPPDATA or USERPROFILE directory",
            ));
        };

        Ok(base.join("Programs").join(APP_NAME))
    }

    pub fn cache_dir() -> CoreResult<PathBuf> {
        Ok(Self::user_data_dir()?.join("Cache"))
    }

    pub fn installer_cache_dir() -> CoreResult<PathBuf> {
        let path = Self::cache_dir()?.join("installers");
        SafeFileSystem::resolve_stable_directory(&path, true)
    }
}

fn is_fully_qualified_windows_path(raw: &str) -> bool {
    let path = Path::new(raw);
    let mut components = path.components();
    matches!(components.next(), Some(Component::Prefix(_)))
        && matches!(components.next(), Some(Component::RootDir))
}
