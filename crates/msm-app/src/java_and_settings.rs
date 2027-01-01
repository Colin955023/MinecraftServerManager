use std::path::Path;
use std::time::Duration;

use msm_core::{CoreResult, HttpPort, JavaDetectorPort};
use msm_infra::HttpDownloadClient;
use msm_infra::java::{JavaRuntimeDetector, JavaWingetInstaller, JavaWingetPackageCatalog};
use msm_infra::updater::{AppUpdateService, AvailableUpdateInfo, LATEST_RELEASE_API_URL};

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

pub fn detect_java_runtimes(cache_dir: &Path) -> CoreResult<Vec<JavaCandidateRow>> {
    let detector = JavaRuntimeDetector::with_system_defaults(cache_dir.to_path_buf());
    Ok(map_runtimes_to_rows(detector.detect_all()?))
}

pub fn detect_java_runtimes_fresh(cache_dir: &Path) -> CoreResult<Vec<JavaCandidateRow>> {
    msm_infra::java::invalidate_java_memory_cache();
    let detector = JavaRuntimeDetector::with_system_defaults(cache_dir.to_path_buf());
    Ok(map_runtimes_to_rows(detector.detect_all_fresh()?))
}

fn map_runtimes_to_rows(runtimes: Vec<msm_core::JavaRuntimeInfo>) -> Vec<JavaCandidateRow> {
    let lang = crate::i18n::active_language();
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
                    lang.tr("64 位元", "64-bit").to_owned()
                } else {
                    lang.tr("32 位元", "32-bit").to_owned()
                },
                vendor: if rt.vendor.trim().is_empty() {
                    lang.tr("未知發行商", "Unknown Vendor").to_owned()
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
                    format!(
                        "Failed to check winget update for {}",
                        row.upgrade_package_id
                    ),
                    &err,
                );
                failed_packages.push(row.upgrade_package_id.clone());
            }
        }
    }
    (updated_count, failed_packages)
}

pub fn install_java_major_with_vendor(major_version: u32, vendor: &str) -> CoreResult<String> {
    let pkg_id =
        JavaWingetPackageCatalog::resolve_install_package_id_with_vendor(major_version, vendor)?;
    JavaWingetInstaller::new().install_package(&pkg_id)?;
    Ok(pkg_id)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckStatus {
    UpToDate,
    UpdateAvailable(AvailableUpdateInfo),
}

pub fn evaluate_release_check(
    current_version: &str,
    release_json: &str,
) -> CoreResult<UpdateCheckStatus> {
    evaluate_release_check_in_dir(current_version, release_json, None)
}

pub fn evaluate_release_check_in_dir(
    current_version: &str,
    release_json: &str,
    user_data_dir: Option<&Path>,
) -> CoreResult<UpdateCheckStatus> {
    let settings_dir = user_data_dir
        .map(Path::to_path_buf)
        .or_else(|| msm_infra::RuntimePaths::user_data_dir().ok());
    let is_english = settings_dir
        .and_then(|dir| msm_infra::SettingsManager::new(&dir).load().ok())
        .map(|s| crate::i18n::UiLanguage::from_setting(&s.language) == crate::i18n::UiLanguage::En)
        .unwrap_or_else(|| msm_win32::detect_system_ui_language() == "en");
    match AppUpdateService::check_release_json_for_language(
        current_version,
        release_json,
        is_english,
    )? {
        Some(info) => Ok(UpdateCheckStatus::UpdateAvailable(info)),
        None => Ok(UpdateCheckStatus::UpToDate),
    }
}

pub fn fetch_latest_release_status(
    current_version: &str,
    user_data_dir: &Path,
) -> CoreResult<UpdateCheckStatus> {
    let ua = format!("MinecraftServerManager/{current_version}");
    let client = HttpDownloadClient::new(&ua, Duration::from_secs(15))?;
    let json = client.get_text(LATEST_RELEASE_API_URL, &["api.github.com"], 512 * 1024)?;
    evaluate_release_check_in_dir(current_version, &json, Some(user_data_dir))
}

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
