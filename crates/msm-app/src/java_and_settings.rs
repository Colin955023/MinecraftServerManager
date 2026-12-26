//! Java 環境偵測／winget 安裝更新與 GitHub Release 自動更新檢查控制器。

use std::path::Path;
use std::time::Duration;

use msm_core::{CoreResult, HttpPort, JavaDetectorPort, JavaInstallerPort};
use msm_infra::HttpDownloadClient;
use msm_infra::java::{JavaRuntimeDetector, JavaWingetInstaller, JavaWingetPackageCatalog};
use msm_infra::updater::{AppUpdateService, AvailableUpdateInfo, LATEST_RELEASE_API_URL};

/// 供 UI 顯示的本機 Java 環境列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaCandidateRow {
    pub path: String,
    pub major_version: u32,
    pub arch_label: String,
    pub vendor: String,
    pub detailed_version: String,
    pub upgrade_package_id: String,
    pub has_available_update: bool,
}

/// 掃描本機已安裝的 Java 環境並對應可能的 winget 升級套件 ID（優先讀快取）。
pub fn detect_java_runtimes(cache_dir: &Path) -> CoreResult<Vec<JavaCandidateRow>> {
    let detector = JavaRuntimeDetector::with_system_defaults(cache_dir.to_path_buf());
    Ok(map_runtimes_to_rows(detector.detect_all()?))
}

/// 強制清除記憶體快取並略過磁碟快取，重新掃描本機 Java 環境並回寫 `java_candidates_cache.json`。
pub fn detect_java_runtimes_fresh(cache_dir: &Path) -> CoreResult<Vec<JavaCandidateRow>> {
    msm_infra::java::invalidate_java_memory_cache();
    let detector = JavaRuntimeDetector::with_system_defaults(cache_dir.to_path_buf());
    Ok(map_runtimes_to_rows(detector.detect_all_fresh()?))
}

fn map_runtimes_to_rows(runtimes: Vec<msm_core::JavaRuntimeInfo>) -> Vec<JavaCandidateRow> {
    runtimes
        .into_iter()
        .map(|rt| {
            let upgrade_package_id =
                JavaWingetPackageCatalog::candidate_package_ids(&rt.vendor, rt.major_version)
                    .into_iter()
                    .next()
                    .unwrap_or_default();
            JavaCandidateRow {
                path: rt.path,
                major_version: rt.major_version,
                arch_label: if rt.is_64_bit {
                    "64 位元".to_owned()
                } else {
                    "32 位元".to_owned()
                },
                vendor: if rt.vendor.trim().is_empty() {
                    "未知發行商".to_owned()
                } else {
                    rt.vendor
                },
                detailed_version: if rt.detailed_version.trim().is_empty() {
                    format!("Java {}", rt.major_version)
                } else {
                    rt.detailed_version
                },
                upgrade_package_id,
                has_available_update: false,
            }
        })
        .collect()
}

/// 透過 winget list 逐筆檢查各 Java 環境是否有可用更新，回傳 `(可更新數量, 查詢失敗套件清單)`。
pub fn check_java_updates_winget(rows: &mut [JavaCandidateRow]) -> (usize, Vec<String>) {
    let installer = JavaWingetInstaller::new();
    let mut updated_count = 0usize;
    let mut failed_packages = Vec::new();
    for row in rows.iter_mut() {
        if row.upgrade_package_id.is_empty() {
            row.has_available_update = false;
            continue;
        }
        match installer.check_package_has_update(&row.upgrade_package_id) {
            Ok(has_update) => {
                row.has_available_update = has_update;
                if has_update {
                    updated_count += 1;
                }
            }
            Err(err) => {
                row.has_available_update = false;
                msm_infra::AppLogger::warn_with_detail(
                    "java",
                    format!("透過 winget 檢查 {} 更新失敗", row.upgrade_package_id),
                    &err,
                );
                failed_packages.push(row.upgrade_package_id.clone());
            }
        }
    }
    (updated_count, failed_packages)
}

/// 透過 winget 安裝指定廠商（`microsoft` / `temurin`）與主要版本的 Java，回傳使用的套件識別碼。
pub fn install_java_major_with_vendor(major_version: u32, vendor: &str) -> CoreResult<String> {
    let pkg_id =
        JavaWingetPackageCatalog::resolve_install_package_id_with_vendor(major_version, vendor)?;
    JavaWingetInstaller::new().install_package(&pkg_id)?;
    Ok(pkg_id)
}

/// 透過 winget 解除安裝指定的 Java 套件。
pub fn uninstall_java_package(package_id: &str) -> CoreResult<()> {
    JavaWingetInstaller::new().uninstall_package(package_id)
}

/// 透過 winget 更新指定 Java 套件。
pub fn upgrade_java_package(package_id: &str) -> CoreResult<()> {
    JavaWingetInstaller::new().upgrade_package(package_id)
}

/// 自動更新檢查結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckStatus {
    UpToDate,
    UpdateAvailable(AvailableUpdateInfo),
}

/// 驗證 GitHub Release JSON 並判斷是否有較新的不可變正式版本。
pub fn evaluate_release_check(
    current_version: &str,
    release_json: &str,
) -> CoreResult<UpdateCheckStatus> {
    match AppUpdateService::check_release_json(current_version, release_json, true)? {
        Some(info) => Ok(UpdateCheckStatus::UpdateAvailable(info)),
        None => Ok(UpdateCheckStatus::UpToDate),
    }
}

/// 連線查詢 GitHub 最新不可變發行版本。
pub fn fetch_latest_release_status(current_version: &str) -> CoreResult<UpdateCheckStatus> {
    let ua = format!("MinecraftServerManager/{current_version}");
    let client = HttpDownloadClient::new(&ua, Duration::from_secs(15))?;
    let json = client.get_text(LATEST_RELEASE_API_URL, &["api.github.com"], 512 * 1024)?;
    evaluate_release_check(current_version, &json)
}

/// 下載最新發行版 .sha256 與 .exe、驗證雜湊與 PE 標頭後執行原子替換。
pub fn download_and_apply_update(
    info: &AvailableUpdateInfo,
    target_exe: &Path,
    staging_dir: &Path,
) -> CoreResult<()> {
    let ua = format!("MinecraftServerManager/{}", info.tag_name);
    let client = HttpDownloadClient::new(&ua, Duration::from_secs(60))?;
    let sha_text = client.get_text(
        &info.sha256_url,
        msm_infra::updater::TRUSTED_ASSET_REDIRECT_HOSTS,
        4096,
    )?;
    let expected_sha256 = AppUpdateService::parse_sha256_text(&sha_text)?;
    let staged_exe = if target_exe.parent().is_some() {
        msm_infra::SafeFileSystem::create_temp_sibling_path(target_exe)
    } else {
        staging_dir.join("MinecraftServerManager.update.exe")
    };
    let max_bytes: u64 = 128 * 1024 * 1024;
    client.download_verified(
        &info.exe_url,
        &staged_exe,
        msm_infra::updater::TRUSTED_ASSET_REDIRECT_HOSTS,
        &msm_core::DownloadExpectation {
            algorithm: msm_core::HashAlgorithm::Sha256,
            expected_hex: expected_sha256,
            max_bytes,
        },
    )?;
    let res = AppUpdateService::apply_verified_executable_from_path(target_exe, &staged_exe);
    msm_infra::SafeFileSystem::try_delete_file(&staged_exe);
    res
}
