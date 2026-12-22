//! 5 大載入器核心 JAR／安裝器下載執行服務。

use std::path::Path;
use std::time::Duration;

use msm_core::{
    CoreError, CoreResult, DownloadExpectation, HashAlgorithm, HttpPort, ProcessLaunchSpec,
};
use msm_domain::{LoaderKind, ServerDefaults};

use crate::fs::SafeFileSystem;
use crate::http::HttpDownloadClient;
use crate::loaders::catalog::allowed_hosts_for_loader;
use crate::loaders::catalog_client::{
    HTTP_USER_AGENT, MAX_API_JSON_BYTES, PAPER_FILL_V3_PROJECT_URL,
};
use crate::loaders::integrity::detect_launch_target;
use crate::process::ProcessRunner;

pub use crate::loaders::catalog_client::LoaderCatalogClient;
pub use crate::loaders::parsers::{
    PaperBuildDownload, derive_mc_version_from_neoforge, filter_neoforge_for_mc,
    is_neoforge_compatible, neoforge_mc_versions, parse_fabric_game_versions,
    parse_fabric_loader_versions, parse_forge_loader_entries, parse_forge_loader_versions,
    parse_forge_maven_loader_versions, parse_forge_maven_mc_versions, parse_forge_mc_versions,
    parse_maven_metadata_release, parse_neoforge_versions, parse_paper_builds,
    parse_paper_fill_v3_builds, parse_paper_versions, select_neoforge_compact_entries,
};

const MAX_CORE_JAR_BYTES: u64 = 512 * 1024 * 1024;

/// 5 大載入器核心 JAR／安裝器下載與安裝執行器。
pub struct LoaderInstallerService;

impl LoaderInstallerService {
    /// 下載並安裝指定載入器核心至 server_dir，回傳真實可用的 launch_target。
    pub fn install_loader(
        server_dir: &Path,
        loader: LoaderKind,
        mc_version: &str,
        loader_version: &str,
        java_exe: &Path,
    ) -> CoreResult<String> {
        let stable_dir = SafeFileSystem::resolve_stable_directory(server_dir, true)?;
        let http = HttpDownloadClient::new(HTTP_USER_AGENT, Duration::from_secs(60))?;
        let hosts = allowed_hosts_for_loader(loader);
        let mc = mc_version.trim();
        let catalog = LoaderCatalogClient::new()?;
        let effective_loader_ver =
            if loader != LoaderKind::Paper && loader_version.trim().is_empty() {
                catalog
                    .fetch_loader_versions(loader, mc)?
                    .into_iter()
                    .next()
                    .ok_or_else(|| {
                        CoreError::http(format!(
                            "找不到 {} 對應 Minecraft {mc} 的可用載入器版本",
                            loader.descriptor().display_name
                        ))
                    })?
            } else {
                loader_version.trim().to_owned()
            };

        match loader {
            LoaderKind::Paper => {
                let builds_url = format!("{PAPER_FILL_V3_PROJECT_URL}/versions/{mc}/builds");
                let builds_json = http.get_text(&builds_url, hosts, MAX_API_JSON_BYTES)?;
                let builds = parse_paper_fill_v3_builds(&builds_json)?;
                let selected = if effective_loader_ver.is_empty() {
                    builds.first()
                } else {
                    builds
                        .iter()
                        .find(|b| b.build_id == effective_loader_ver)
                        .or_else(|| builds.first())
                }
                .ok_or_else(|| {
                    CoreError::http(format!("Paper {mc} 無可用的 STABLE 伺服器下載建置"))
                })?;
                let dest = stable_dir.join(ServerDefaults::SERVER_JAR_FILE);
                if let Some(sha256) = selected.sha256.as_deref() {
                    http.download_verified(
                        &selected.download_url,
                        &dest,
                        hosts,
                        &DownloadExpectation {
                            algorithm: HashAlgorithm::Sha256,
                            expected_hex: sha256.to_owned(),
                            max_bytes: MAX_CORE_JAR_BYTES,
                        },
                    )?;
                } else {
                    http.download_to_file(
                        &selected.download_url,
                        &dest,
                        hosts,
                        MAX_CORE_JAR_BYTES,
                    )?;
                }
                Ok(ServerDefaults::SERVER_JAR_FILE.to_owned())
            }
            LoaderKind::Fabric => {
                let inst_json = http.get_text(
                    "https://meta.fabricmc.net/v2/versions/installer",
                    hosts,
                    MAX_API_JSON_BYTES,
                )?;
                let installer_ver = parse_fabric_loader_versions(&inst_json)?
                    .into_iter()
                    .next()
                    .ok_or_else(|| CoreError::http("找不到可用的 Fabric installer 版本"))?;
                let dl_url = format!(
                    "https://meta.fabricmc.net/v2/versions/loader/{mc}/{effective_loader_ver}/{installer_ver}/server/jar"
                );
                let dest = stable_dir.join(ServerDefaults::SERVER_JAR_FILE);
                http.download_to_file(&dl_url, &dest, hosts, MAX_CORE_JAR_BYTES)?;
                Ok(ServerDefaults::SERVER_JAR_FILE.to_owned())
            }
            LoaderKind::Quilt => {
                let meta_xml = http.get_text(
                    "https://maven.quiltmc.org/repository/release/org/quiltmc/quilt-installer/maven-metadata.xml",
                    hosts,
                    MAX_API_JSON_BYTES,
                )?;
                let installer_ver = parse_maven_metadata_release(&meta_xml)
                    .ok_or_else(|| CoreError::http("無法解析 Quilt installer 最新版本"))?;
                let dl_url = format!(
                    "https://maven.quiltmc.org/repository/release/org/quiltmc/quilt-installer/{installer_ver}/quilt-installer-{installer_ver}.jar"
                );
                let installer_path = stable_dir.join(".quilt-installer.jar");
                http.download_to_file(&dl_url, &installer_path, hosts, MAX_CORE_JAR_BYTES)?;
                let run_res = run_java_installer(
                    java_exe,
                    &stable_dir,
                    &[
                        "-jar".to_owned(),
                        installer_path.to_string_lossy().into_owned(),
                        "install".to_owned(),
                        "server".to_owned(),
                        mc.to_owned(),
                        effective_loader_ver,
                        "--download-server".to_owned(),
                        "--install-dir=.".to_owned(),
                    ],
                );
                SafeFileSystem::try_delete_file(&installer_path);
                run_res?;
                detect_launch_target(&stable_dir, LoaderKind::Quilt)
                    .ok_or_else(|| CoreError::process("Quilt 安裝完成後找不到核心啟動檔"))
            }
            LoaderKind::Forge => {
                let dl_url = format!(
                    "https://maven.minecraftforge.net/net/minecraftforge/forge/{mc}-{effective_loader_ver}/forge-{mc}-{effective_loader_ver}-installer.jar"
                );
                let installer_path = stable_dir.join(".forge-installer.jar");
                http.download_to_file(&dl_url, &installer_path, hosts, MAX_CORE_JAR_BYTES)?;
                let run_res = run_java_installer(
                    java_exe,
                    &stable_dir,
                    &[
                        "-jar".to_owned(),
                        installer_path.to_string_lossy().into_owned(),
                        "--installServer".to_owned(),
                    ],
                );
                SafeFileSystem::try_delete_file(&installer_path);
                run_res?;
                detect_launch_target(&stable_dir, LoaderKind::Forge).ok_or_else(|| {
                    CoreError::process(
                        "Forge 安裝完成後找不到啟動目標（win_args.txt 或 forge jar）",
                    )
                })
            }
            LoaderKind::NeoForge => {
                let dl_url = format!(
                    "https://maven.neoforged.net/releases/net/neoforged/neoforge/{effective_loader_ver}/neoforge-{effective_loader_ver}-installer.jar"
                );
                let installer_path = stable_dir.join(".neoforge-installer.jar");
                http.download_to_file(&dl_url, &installer_path, hosts, MAX_CORE_JAR_BYTES)?;
                let run_res = run_java_installer(
                    java_exe,
                    &stable_dir,
                    &[
                        "-jar".to_owned(),
                        installer_path.to_string_lossy().into_owned(),
                        "--installServer".to_owned(),
                    ],
                );
                SafeFileSystem::try_delete_file(&installer_path);
                run_res?;
                detect_launch_target(&stable_dir, LoaderKind::NeoForge)
                    .ok_or_else(|| CoreError::process("NeoForge 安裝完成後找不到 win_args.txt"))
            }
            _ => Err(CoreError::validation(format!(
                "不支援自動安裝載入器：{}",
                loader.descriptor().display_name
            ))),
        }
    }
}

fn run_java_installer(java_exe: &Path, working_dir: &Path, args: &[String]) -> CoreResult<()> {
    let env_overrides = msm_core::JvmOptionPolicy::create_server_process_env_overrides(
        std::env::vars().map(|(k, _)| k),
        None,
    );
    let spec = ProcessLaunchSpec {
        program: java_exe.to_path_buf(),
        args: args.to_vec(),
        working_dir: working_dir.to_path_buf(),
        env_overrides,
        no_window: true,
    };
    let proc = ProcessRunner::new().spawn_managed(&spec)?;
    let (code, output) = proc.wait_with_collected_output()?;
    if code != 0 {
        let tail: String = output
            .lines()
            .rev()
            .take(12)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        return Err(CoreError::process(format!(
            "載入器安裝器執行失敗（exit={code}）：\n{tail}"
        )));
    }
    Ok(())
}
