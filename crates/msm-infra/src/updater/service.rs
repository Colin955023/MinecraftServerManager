//! GitHub 單一執行檔自動更新服務（不可變 Release 檢查、.sha256 驗證、PE 檢查與失敗回復）。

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

/// GitHub Release 資產資訊。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReleaseAssetInfo {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default, deserialize_with = "crate::deserialize_null_default")]
    pub size: u64,
}

/// GitHub Release JSON 模型。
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

/// 通過安全檢查後的可用更新資訊。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdateInfo {
    pub tag_name: String,
    pub exe_url: String,
    pub sha256_url: String,
    pub release_notes: String,
    pub release_page_url: String,
    pub immutable: bool,
}

/// 清理遠端 Release 說明文字（對齊 C# CleanReleaseNotes：移除 `===` 分隔行、去頭尾空行、最多 15 行）。
pub fn clean_release_notes(notes: &str) -> String {
    if notes.trim().is_empty() {
        return "（無更新紀錄）".to_owned();
    }
    let kept: Vec<&str> = notes
        .lines()
        .filter(|line| !line.trim().contains("==="))
        .collect();
    let Some(start) = kept.iter().position(|line| !line.trim().is_empty()) else {
        return "（無更新紀錄）".to_owned();
    };
    let end = kept
        .iter()
        .rposition(|line| !line.trim().is_empty())
        .unwrap_or(start);
    let slice = &kept[start..=end];
    if slice.len() > 15 {
        let mut out: Vec<&str> = slice[..15].to_vec();
        out.push("...（完整內容請檢視發行頁面）");
        out.join("\n")
    } else {
        slice.join("\n")
    }
}

/// 單一 .exe 自動更新驗證與替換工具。
pub struct AppUpdateService;

impl AppUpdateService {
    /// 解析 GitHub Release JSON 並驗證是否有更新版本、是否符合信任來源與不可變 Release 條件。
    pub fn check_release_json(
        current_version: &str,
        release_json: &str,
    ) -> CoreResult<Option<AvailableUpdateInfo>> {
        let payload: GitHubReleasePayload = serde_json::from_str(release_json)
            .map_err(|e| CoreError::http(format!("解析 GitHub Release JSON 失敗：{e}")))?;
        if payload.draft || payload.prerelease {
            return Ok(None);
        }
        if !payload.immutable {
            return Err(CoreError::validation(format!(
                "Release {} 未標記為不可變（immutable），已拒絕自動更新",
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
            .ok_or_else(|| CoreError::http(format!("Release 缺少資產：{RELEASE_EXE_NAME}")))?;
        let sha_asset = payload
            .assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(RELEASE_SHA256_NAME))
            .ok_or_else(|| CoreError::http(format!("Release 缺少校驗檔：{RELEASE_SHA256_NAME}")))?;

        if !GitHubReleaseTrustPolicy::is_trusted_asset_url(
            &exe_asset.browser_download_url,
            &payload.tag_name,
        ) {
            return Err(CoreError::validation("更新執行檔下載網址未通過信任檢查"));
        }
        if !GitHubReleaseTrustPolicy::is_trusted_asset_url(
            &sha_asset.browser_download_url,
            &payload.tag_name,
        ) {
            return Err(CoreError::validation("更新校驗檔下載網址未通過信任檢查"));
        }

        let release_page_url =
            if GitHubReleaseTrustPolicy::is_trusted_release_page_url(&payload.html_url) {
                payload.html_url.trim().to_owned()
            } else {
                DEFAULT_RELEASE_PAGE_URL.to_owned()
            };
        let release_notes = clean_release_notes(&payload.body);

        Ok(Some(AvailableUpdateInfo {
            tag_name: payload.tag_name,
            exe_url: exe_asset.browser_download_url.clone(),
            sha256_url: sha_asset.browser_download_url.clone(),
            release_notes,
            release_page_url,
            immutable: payload.immutable,
        }))
    }

    /// 解析 .sha256 文字檔內容（支援 <hex> 或 <hex>  <filename> 格式）。
    pub fn parse_sha256_text(content: &str) -> CoreResult<String> {
        let token = content
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .and_then(|line| line.split_whitespace().next())
            .ok_or_else(|| CoreError::validation(".sha256 校驗檔內容為空"))?;
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(CoreError::validation(format!(
                ".sha256 雜湊格式無效：{token}"
            )));
        }
        Ok(token.to_ascii_lowercase())
    }

    /// 直接接受已驗證（SHA-256 已於下載階段核對）的暫存執行檔路徑，避免整檔讀入記憶體與重複寫盤。
    pub fn apply_verified_executable_from_path(
        target_exe: &Path,
        staged_exe: &Path,
    ) -> CoreResult<()> {
        let stable_target = SafeFileSystem::resolve_stable_path(target_exe, true)?;
        let stable_staged = SafeFileSystem::resolve_stable_path(staged_exe, false)?;
        let Some(machine) = PortableExecutableInspector::try_read_machine(&stable_staged) else {
            SafeFileSystem::try_delete_file(&stable_staged);
            return Err(CoreError::validation("下載的更新檔非合法 PE 執行檔"));
        };
        if !PortableExecutableInspector::is_64_bit(machine) {
            SafeFileSystem::try_delete_file(&stable_staged);
            return Err(CoreError::validation("下載的更新檔非 64 位元 PE 執行檔"));
        }

        // 若暫存檔與目標不在同一目錄（或跨磁碟），先移／複製至同目錄暫存檔並重驗 PE 以確保 ReplaceFileW 原子性。
        let replacement = if stable_staged.parent() == stable_target.parent() {
            stable_staged
        } else {
            let sibling = SafeFileSystem::create_temp_sibling_path(&stable_target);
            if fs::rename(&stable_staged, &sibling).is_err() {
                fs::copy(&stable_staged, &sibling).map_err(|e| {
                    SafeFileSystem::try_delete_file(&sibling);
                    CoreError::io(format!("搬移更新暫存檔失敗：{e}"))
                })?;
                if let Err(err) = fs::remove_file(&stable_staged) {
                    crate::AppLogger::warn(
                        "updater",
                        format!("清理跨磁碟暫存檔失敗 ({})：{err}", stable_staged.display()),
                    );
                }
                let Some(copied_machine) = PortableExecutableInspector::try_read_machine(&sibling)
                else {
                    SafeFileSystem::try_delete_file(&sibling);
                    return Err(CoreError::validation("複製後的更新檔非合法 PE 執行檔"));
                };
                if !PortableExecutableInspector::is_64_bit(copied_machine) {
                    SafeFileSystem::try_delete_file(&sibling);
                    return Err(CoreError::validation("複製後的更新檔非 64 位元 PE 執行檔"));
                }
            }
            sibling
        };

        let backup_path = Self::stale_backup_path(&stable_target);
        SafeFileSystem::try_delete_file(&backup_path);
        // 優先單步呼叫 ReplaceFileW（含 lpBackupFileName）避免 rename 空窗；
        // 若 Windows 因執行中映像拒絕覆寫則退回 rename(.old) + MoveFileExW。
        if replace_file_atomic_with_backup(&stable_target, &replacement, &backup_path).is_ok() {
            SafeFileSystem::try_delete_file(&backup_path);
            return Ok(());
        }

        let had_existing = stable_target.exists();
        if had_existing {
            SafeFileSystem::try_delete_file(&backup_path);
            fs::rename(&stable_target, &backup_path).map_err(|e| {
                SafeFileSystem::try_delete_file(&replacement);
                CoreError::io(format!("更名現有執行檔為備份失敗：{e}"))
            })?;
        }

        if let Err(err) = replace_file_atomic(&stable_target, &replacement) {
            SafeFileSystem::try_delete_file(&replacement);
            if had_existing && backup_path.exists() {
                if let Err(rerr) = fs::rename(&backup_path, &stable_target) {
                    crate::AppLogger::error(
                        "updater",
                        format!(
                            "替換執行檔失敗且無法回復舊版 ({} -> {})：{rerr}",
                            backup_path.display(),
                            stable_target.display()
                        ),
                    );
                    return Err(CoreError::io(format!(
                        "替換執行檔失敗（{err}），且回復舊版失敗（{rerr}）。舊版仍保留於 {}，請手動改名復原",
                        backup_path.display()
                    )));
                }
                return Err(CoreError::io(format!("替換執行檔失敗，已回復舊版：{err}")));
            }
            return Err(CoreError::io(format!("替換執行檔失敗：{err}")));
        }

        SafeFileSystem::try_delete_file(&backup_path);
        Ok(())
    }

    /// 計算執行中自我替換時保留的舊版備份路徑（<target>.old）。
    pub fn stale_backup_path(target_exe: &Path) -> std::path::PathBuf {
        let mut os = target_exe.as_os_str().to_os_string();
        os.push(".old");
        std::path::PathBuf::from(os)
    }

    /// 啟動時清理前次自動更新留下的 .exe.old 舊版殘留檔；若正式執行檔遺失則優先回復而非刪除唯一副本。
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
                        "偵測到正式執行檔遺失且無法自動回復 {}：{err}",
                        backup.display()
                    ),
                );
            }
            return;
        }
        SafeFileSystem::try_delete_file(&backup);
    }
}
