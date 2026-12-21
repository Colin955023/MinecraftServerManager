//! GitHub 單一執行檔自動更新服務（不可變 Release 檢查、.sha256 驗證、PE 檢查與失敗回復）。

use std::cmp::Ordering;
use std::fs;
use std::path::Path;

use msm_core::{CoreError, CoreResult, DownloadExpectation, HashAlgorithm};
use msm_domain::compare_mod_versions;
use msm_win32::fs_handle::replace_file_atomic;
use serde::Deserialize;

use crate::fs::SafeFileSystem;
use crate::http::copy_stream_verified;
use crate::java::PortableExecutableInspector;
use crate::updater::trust_policy::{
    GitHubReleaseTrustPolicy, RELEASE_EXE_NAME, RELEASE_SHA256_NAME,
};

/// GitHub Release 資產資訊。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReleaseAssetInfo {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

/// GitHub Release JSON 模型。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GitHubReleasePayload {
    pub tag_name: String,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub immutable: bool,
    #[serde(default)]
    pub assets: Vec<ReleaseAssetInfo>,
}

/// 通過安全檢查後的可用更新資訊。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdateInfo {
    pub tag_name: String,
    pub exe_url: String,
    pub sha256_url: String,
    pub expected_size: u64,
    pub immutable: bool,
}

/// 單一 .exe 自動更新驗證與替換工具。
pub struct AppUpdateService;

impl AppUpdateService {
    /// 解析 GitHub Release JSON 並驗證是否有更新版本、是否符合信任來源與不可變 Release 條件。
    pub fn check_release_json(
        current_version: &str,
        release_json: &str,
        require_immutable: bool,
    ) -> CoreResult<Option<AvailableUpdateInfo>> {
        let payload: GitHubReleasePayload = serde_json::from_str(release_json)
            .map_err(|e| CoreError::http(format!("解析 GitHub Release JSON 失敗：{e}")))?;
        if payload.draft || payload.prerelease {
            return Ok(None);
        }
        if require_immutable && !payload.immutable {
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

        Ok(Some(AvailableUpdateInfo {
            tag_name: payload.tag_name,
            exe_url: exe_asset.browser_download_url.clone(),
            sha256_url: sha_asset.browser_download_url.clone(),
            expected_size: exe_asset.size,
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

    /// 驗證待更新二進位位元組（SHA-256 + 64-bit PE 標頭），並以保留 .bak 方式原子替換目標 .exe。
    pub fn apply_verified_executable(
        target_exe: &Path,
        new_exe_bytes: &[u8],
        expected_sha256: &str,
        max_bytes: u64,
    ) -> CoreResult<()> {
        let stable_target = SafeFileSystem::resolve_stable_path(target_exe, true)?;
        let staged = SafeFileSystem::create_temp_sibling_path(&stable_target);
        let backup_path = Self::stale_backup_path(&stable_target);

        copy_stream_verified(
            std::io::Cursor::new(new_exe_bytes),
            &staged,
            &DownloadExpectation {
                algorithm: HashAlgorithm::Sha256,
                expected_hex: expected_sha256.to_owned(),
                max_bytes,
            },
        )?;

        let Some(machine) = PortableExecutableInspector::try_read_machine(&staged) else {
            SafeFileSystem::try_delete_file(&staged);
            return Err(CoreError::validation("下載的更新檔非合法 PE 執行檔"));
        };
        if !PortableExecutableInspector::is_64_bit(machine) {
            SafeFileSystem::try_delete_file(&staged);
            return Err(CoreError::validation("下載的更新檔非 64 位元 PE 執行檔"));
        }

        // Windows 禁止以 ReplaceFileW 直接覆寫正在執行的 .exe，但允許先將執行中 .exe 改名為 .exe.old，
        // 再將新版 .exe 移入原路徑；若失敗則立即改名回原路徑。
        let had_existing = stable_target.exists();
        if had_existing {
            SafeFileSystem::try_delete_file(&backup_path);
            fs::rename(&stable_target, &backup_path).map_err(|e| {
                SafeFileSystem::try_delete_file(&staged);
                CoreError::io(format!("更名現有執行檔為備份失敗：{e}"))
            })?;
        }

        if let Err(err) = replace_file_atomic(&stable_target, &staged) {
            SafeFileSystem::try_delete_file(&staged);
            if had_existing && backup_path.exists() {
                let _ = fs::rename(&backup_path, &stable_target);
            }
            return Err(CoreError::io(format!("替換執行檔失敗，已回復舊版：{err}")));
        }

        // 若目標非執行中檔案會直接刪乾淨；若為執行中 .exe 則留待下次啟動時由 cleanup_stale_backup 清理。
        SafeFileSystem::try_delete_file(&backup_path);
        Ok(())
    }

    /// 計算執行中自我替換時保留的舊版備份路徑（<target>.old）。
    pub fn stale_backup_path(target_exe: &Path) -> std::path::PathBuf {
        let mut os = target_exe.as_os_str().to_os_string();
        os.push(".old");
        std::path::PathBuf::from(os)
    }

    /// 啟動時清理前次自動更新留下的 .exe.old 舊版殘留檔。
    pub fn cleanup_stale_backup(current_exe: &Path) {
        let backup = Self::stale_backup_path(current_exe);
        if backup.is_file() {
            SafeFileSystem::try_delete_file(&backup);
        }
    }
}
