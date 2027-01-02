use std::cmp::Ordering;
use std::fs;
use std::path::Path;

use msm_core::{CoreError, CoreResult};
use msm_domain::compare_mod_versions;
use msm_win32::fs_handle::{replace_file_atomic, replace_file_atomic_with_backup};
use serde::Deserialize;

use crate::fs::SafeFileSystem;
use crate::java::PortableExecutableInspector;
use crate::updater::trust_policy::{
    DEFAULT_RELEASE_PAGE_URL, GitHubReleaseTrustPolicy, RELEASE_EXE_NAME, RELEASE_SHA256_NAME,
};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReleaseAssetInfo {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GitHubReleasePayload {
    pub tag_name: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub body: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub html_url: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub draft: bool,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub prerelease: bool,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub immutable: bool,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub assets: Vec<ReleaseAssetInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdateInfo {
    pub tag_name: String,
    pub exe_url: String,
    pub sha256_url: String,
    pub release_notes: String,
    pub release_page_url: String,
    pub immutable: bool,
}

pub fn select_release_notes_for_language(notes: &str, is_english: bool) -> String {
    let mut target_level: Option<usize> = None;
    let mut collected: Vec<&str> = Vec::new();
    for line in notes.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix('#') {
            let level = 1 + rest.chars().take_while(|&c| c == '#').count();
            let heading = trimmed[level..].trim();
            let is_zh = matches!(heading, "繁體中文" | "中文" | "Traditional Chinese");
            let is_en = heading.eq_ignore_ascii_case("English");
            if let Some(active_level) = target_level {
                if level <= active_level {
                    break;
                }
                collected.push(line);
                continue;
            }
            if (is_english && is_en) || (!is_english && is_zh) {
                target_level = Some(level);
            }
        } else if target_level.is_some() {
            collected.push(line);
        }
    }
    if target_level.is_some() {
        let section = collected.join("\n").trim().to_owned();
        if !section.is_empty() {
            return section;
        }
    }
    notes.to_owned()
}

pub fn clean_release_notes_for_language(notes: &str, is_english: bool) -> String {
    let empty_msg = if is_english {
        "(No release notes)"
    } else {
        "（無更新紀錄）"
    };
    if notes.trim().is_empty() {
        return empty_msg.to_owned();
    }
    let kept: Vec<&str> = notes
        .lines()
        .filter(|line| !line.trim().contains("==="))
        .collect();
    let Some(start) = kept.iter().position(|line| !line.trim().is_empty()) else {
        return empty_msg.to_owned();
    };
    let end = kept
        .iter()
        .rposition(|line| !line.trim().is_empty())
        .unwrap_or(start);
    let slice = &kept[start..=end];
    if slice.len() > 15 {
        let mut out: Vec<&str> = slice[..15].to_vec();
        out.push(if is_english {
            "... (See the release page for full details)"
        } else {
            "...（完整內容請檢視發行頁面）"
        });
        out.join("\n")
    } else {
        slice.join("\n")
    }
}

pub struct AppUpdateService;

impl AppUpdateService {
    pub fn check_release_json_for_language(
        current_version: &str,
        release_json: &str,
        is_english: bool,
    ) -> CoreResult<Option<AvailableUpdateInfo>> {
        let payload: GitHubReleasePayload = serde_json::from_str(release_json)
            .map_err(|e| CoreError::http(format!("Failed to parse GitHub Release JSON: {e}")))?;
        if payload.draft || payload.prerelease {
            return Ok(None);
        }
        if !payload.immutable {
            return Err(CoreError::validation(format!(
                "Release {} is not marked as immutable; auto-update rejected",
                payload.tag_name
            )));
        }

        let clean_latest = payload.tag_name.trim().trim_start_matches(['v', 'V']);
        let clean_current = current_version.trim().trim_start_matches(['v', 'V']);
        if compare_mod_versions(clean_latest, clean_current) != Ordering::Greater {
            return Ok(None);
        }

        let exe_asset = payload
            .assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(RELEASE_EXE_NAME))
            .ok_or_else(|| {
                CoreError::http(format!("Release is missing asset: {RELEASE_EXE_NAME}"))
            })?;
        let sha_asset = payload
            .assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(RELEASE_SHA256_NAME))
            .ok_or_else(|| {
                CoreError::http(format!(
                    "Release is missing checksum file: {RELEASE_SHA256_NAME}"
                ))
            })?;

        if !GitHubReleaseTrustPolicy::is_trusted_asset_url(
            &exe_asset.browser_download_url,
            &payload.tag_name,
        ) {
            return Err(CoreError::validation(
                "Update executable download URL failed trust check",
            ));
        }
        if !GitHubReleaseTrustPolicy::is_trusted_asset_url(
            &sha_asset.browser_download_url,
            &payload.tag_name,
        ) {
            return Err(CoreError::validation(
                "Update checksum download URL failed trust check",
            ));
        }

        let release_page_url =
            if GitHubReleaseTrustPolicy::is_trusted_release_page_url(&payload.html_url) {
                payload.html_url.trim().to_owned()
            } else {
                DEFAULT_RELEASE_PAGE_URL.to_owned()
            };
        let localized_notes = select_release_notes_for_language(&payload.body, is_english);
        let release_notes = clean_release_notes_for_language(&localized_notes, is_english);

        Ok(Some(AvailableUpdateInfo {
            tag_name: payload.tag_name,
            exe_url: exe_asset.browser_download_url.clone(),
            sha256_url: sha_asset.browser_download_url.clone(),
            release_notes,
            release_page_url,
            immutable: payload.immutable,
        }))
    }

    pub fn parse_sha256_text(content: &str) -> CoreResult<String> {
        let token = content
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .and_then(|line| line.split_whitespace().next())
            .ok_or_else(|| CoreError::validation(".sha256 checksum file is empty"))?;
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(CoreError::validation(format!(
                "Invalid .sha256 hash format: {token}"
            )));
        }
        Ok(token.to_ascii_lowercase())
    }

    pub fn apply_verified_executable_from_path(
        target_exe: &Path,
        staged_exe: &Path,
    ) -> CoreResult<()> {
        let stable_target = SafeFileSystem::resolve_stable_path(target_exe, true)?;
        let stable_staged = SafeFileSystem::resolve_stable_path(staged_exe, false)?;
        let Some(machine) = PortableExecutableInspector::try_read_machine(&stable_staged) else {
            SafeFileSystem::try_delete_file(&stable_staged);
            return Err(CoreError::validation(
                "Downloaded update file is not a valid PE executable",
            ));
        };
        if !PortableExecutableInspector::is_64_bit(machine) {
            SafeFileSystem::try_delete_file(&stable_staged);
            return Err(CoreError::validation(
                "Downloaded update file is not a 64-bit PE executable",
            ));
        }

        let replacement = if stable_staged.parent() == stable_target.parent() {
            stable_staged
        } else {
            let sibling = SafeFileSystem::create_temp_sibling_path(&stable_target);
            if fs::rename(&stable_staged, &sibling).is_err() {
                fs::copy(&stable_staged, &sibling).map_err(|e| {
                    SafeFileSystem::try_delete_file(&sibling);
                    CoreError::io(format!("Failed to move staged update file: {e}"))
                })?;
                if let Err(err) = fs::remove_file(&stable_staged) {
                    crate::AppLogger::warn(
                        "updater",
                        format!(
                            "Failed to clean up cross-volume staged file ({}): {err}",
                            stable_staged.display()
                        ),
                    );
                }
                let Some(copied_machine) = PortableExecutableInspector::try_read_machine(&sibling)
                else {
                    SafeFileSystem::try_delete_file(&sibling);
                    return Err(CoreError::validation(
                        "Copied update file is not a valid PE executable",
                    ));
                };
                if !PortableExecutableInspector::is_64_bit(copied_machine) {
                    SafeFileSystem::try_delete_file(&sibling);
                    return Err(CoreError::validation(
                        "Copied update file is not a 64-bit PE executable",
                    ));
                }
            }
            sibling
        };

        let backup_path = Self::stale_backup_path(&stable_target);
        SafeFileSystem::try_delete_file(&backup_path);
        if replace_file_atomic_with_backup(&stable_target, &replacement, &backup_path).is_ok() {
            SafeFileSystem::try_delete_file(&backup_path);
            return Ok(());
        }

        let had_existing = stable_target.exists();
        if had_existing {
            SafeFileSystem::try_delete_file(&backup_path);
            fs::rename(&stable_target, &backup_path).map_err(|e| {
                SafeFileSystem::try_delete_file(&replacement);
                CoreError::io(format!(
                    "Failed to rename current executable to backup: {e}"
                ))
            })?;
        }

        if let Err(err) = replace_file_atomic(&stable_target, &replacement) {
            SafeFileSystem::try_delete_file(&replacement);
            if had_existing && backup_path.exists() {
                if let Err(rerr) = fs::rename(&backup_path, &stable_target) {
                    crate::AppLogger::error(
                        "updater",
                        format!(
                            "Failed to replace executable and could not restore previous version ({} -> {}): {rerr}",
                            backup_path.display(),
                            stable_target.display()
                        ),
                    );
                    return Err(CoreError::io(format!(
                        "Failed to replace executable ({err}) and failed to restore previous version ({rerr}). Previous version remains at {}; rename it manually to recover",
                        backup_path.display()
                    )));
                }
                return Err(CoreError::io(format!(
                    "Failed to replace executable; restored previous version: {err}"
                )));
            }
            return Err(CoreError::io(format!(
                "Failed to replace executable: {err}"
            )));
        }

        SafeFileSystem::try_delete_file(&backup_path);
        Ok(())
    }

    pub fn stale_backup_path(target_exe: &Path) -> std::path::PathBuf {
        let mut os = target_exe.as_os_str().to_os_string();
        os.push(".old");
        std::path::PathBuf::from(os)
    }

    pub fn cleanup_stale_backup(current_exe: &Path) {
        let backup = Self::stale_backup_path(current_exe);
        if !backup.is_file() {
            return;
        }
        if !current_exe.exists() {
            if let Err(err) = fs::rename(&backup, current_exe) {
                crate::AppLogger::error(
                    "updater",
                    format!(
                        "Detected missing executable and could not auto-restore {}: {err}",
                        backup.display()
                    ),
                );
            }
            return;
        }
        SafeFileSystem::try_delete_file(&backup);
    }
}
