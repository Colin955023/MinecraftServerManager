//! 5 大載入器核心 JAR／安裝器下載執行服務（含進度估算與 .sha256 快取重用）。

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use msm_core::{
    CoreError, CoreResult, DownloadExpectation, HashAlgorithm, HttpPort, ProcessLaunchSpec,
};
use msm_domain::{LoaderKind, ServerDefaults};
use sha2::{Digest, Sha256};

use crate::fs::{RuntimePaths, SafeFileSystem};
use crate::http::HttpDownloadClient;
use crate::loaders::catalog::allowed_hosts_for_loader;
use crate::loaders::catalog_client::{
    HTTP_USER_AGENT, MAX_API_JSON_BYTES, PAPER_FILL_V3_PROJECT_URL,
};
use crate::loaders::integrity::detect_launch_target;
use crate::logging::AppLogger;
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
const DEFAULT_INSTALLER_CACHE_KEEP_COUNT: usize = 2;
const INSTALLER_TIMEOUT: Duration = Duration::from_secs(300);

static ACTIVE_INSTALLERS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn active_installers() -> &'static Mutex<HashSet<String>> {
    ACTIVE_INSTALLERS.get_or_init(|| Mutex::new(HashSet::new()))
}

struct ActiveInstallerGuard(String);

impl ActiveInstallerGuard {
    fn acquire(file_name: String) -> Self {
        if let Ok(mut guard) = active_installers().lock() {
            guard.insert(file_name.to_ascii_lowercase());
        }
        Self(file_name)
    }
}

impl Drop for ActiveInstallerGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = active_installers().lock() {
            guard.remove(&self.0.to_ascii_lowercase());
        }
    }
}

/// 依 Forge / NeoForge / Quilt 安裝器輸出文字推算進度百分比（對齊 C# `InstallerProgressEstimator`）。
#[derive(Debug, Clone)]
pub struct InstallerProgressEstimator {
    current: i32,
}

impl Default for InstallerProgressEstimator {
    fn default() -> Self {
        Self::new()
    }
}

impl InstallerProgressEstimator {
    pub fn new() -> Self {
        Self { current: 30 }
    }

    pub fn current(&self) -> i32 {
        self.current
    }

    pub fn feed_output(&mut self, line: &str) -> i32 {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return self.current;
        }
        if let Some(pct) = extract_percentage(trimmed) {
            self.current = self.current.max(pct.clamp(0, 95));
            return self.current;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.contains("successfully installed")
            || lower.contains("installation complete")
            || lower.contains("all done")
        {
            self.current = 98;
        } else if lower.contains("patching")
            || lower.contains("remapping")
            || lower.contains("injecting")
        {
            self.current = self.current.max(85);
        } else if lower.contains("processor")
            || lower.contains("processing")
            || lower.contains("applying")
        {
            self.current = self.current.max((self.current + 2).min(80));
        } else if lower.contains("downloading")
            || lower.contains("extracting")
            || lower.contains("task")
        {
            self.current = self.current.max((self.current + 1).min(65));
        } else {
            self.current = (self.current + 1).min(92);
        }
        self.current
    }
}

fn extract_percentage(text: &str) -> Option<i32> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let mut end = i;
            while end > 0 && bytes[end - 1].is_ascii_whitespace() {
                end -= 1;
            }
            let mut scan = end;
            while scan > 0 && bytes[scan - 1].is_ascii_digit() {
                scan -= 1;
            }
            if scan > 0 && bytes[scan - 1] == b'.' {
                end = scan - 1;
                scan = end;
                while scan > 0 && bytes[scan - 1].is_ascii_digit() {
                    scan -= 1;
                }
            }
            let len = end.saturating_sub(scan);
            if (1..=3).contains(&len)
                && let Ok(num_str) = std::str::from_utf8(&bytes[scan..end])
                && let Ok(val) = num_str.parse::<i32>()
                && (0..=100).contains(&val)
                && (scan == 0 || !bytes[scan - 1].is_ascii_digit())
            {
                return Some(val);
            }
        }
        i += 1;
    }
    None
}

/// 安裝器快取管理政策（per-loader 前後綴與保留數量）。
#[derive(Debug, Clone, Copy)]
struct InstallerCachePolicy {
    prefix: &'static str,
    suffix: &'static str,
    keep_count: usize,
}

fn cache_policy_for(loader: LoaderKind) -> Option<InstallerCachePolicy> {
    match loader {
        LoaderKind::Quilt => Some(InstallerCachePolicy {
            prefix: "quilt-installer-",
            suffix: ".jar",
            keep_count: DEFAULT_INSTALLER_CACHE_KEEP_COUNT,
        }),
        LoaderKind::Forge => Some(InstallerCachePolicy {
            prefix: "forge-",
            suffix: "-installer.jar",
            keep_count: DEFAULT_INSTALLER_CACHE_KEEP_COUNT,
        }),
        LoaderKind::NeoForge => Some(InstallerCachePolicy {
            prefix: "neoforge-",
            suffix: "-installer.jar",
            keep_count: DEFAULT_INSTALLER_CACHE_KEEP_COUNT,
        }),
        _ => None,
    }
}

fn compute_sha256_hex(path: &Path) -> CoreResult<String> {
    let mut file = File::open(path).map_err(|e| {
        CoreError::io(format!(
            "開啟檔案計算 SHA-256 失敗 ({})：{e}",
            path.display()
        ))
    })?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| CoreError::io(format!("讀取檔案計算 SHA-256 失敗：{e}")))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    Ok(hex)
}

fn is_valid_sha256_hex(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn sidecar_path_for(jar_path: &Path) -> PathBuf {
    let mut name = jar_path.as_os_str().to_os_string();
    name.push(".sha256");
    PathBuf::from(name)
}

fn is_cached_installer_intact(jar_path: &Path) -> bool {
    let sidecar = sidecar_path_for(jar_path);
    if !jar_path.is_file() || !sidecar.is_file() {
        return false;
    }
    let recorded = match fs::read_to_string(&sidecar) {
        Ok(s) => s.trim().to_owned(),
        Err(err) => {
            AppLogger::warn_with_detail(
                "installer_cache",
                format!("讀取安裝器雜湊記錄失敗，將重新下載：{}", sidecar.display()),
                &err,
            );
            return false;
        }
    };
    if !is_valid_sha256_hex(&recorded) {
        AppLogger::warn(
            "installer_cache",
            format!("安裝器雜湊記錄格式無效，將重新下載：{}", sidecar.display()),
        );
        return false;
    }
    match compute_sha256_hex(jar_path) {
        Ok(actual) if actual.eq_ignore_ascii_case(&recorded) => true,
        Ok(_) => {
            AppLogger::warn(
                "installer_cache",
                format!("快取安裝器雜湊不符，將重新下載：{}", jar_path.display()),
            );
            false
        }
        Err(err) => {
            AppLogger::warn_with_detail(
                "installer_cache",
                format!("計算快取安裝器雜湊失敗：{}", jar_path.display()),
                &err,
            );
            false
        }
    }
}

fn write_sha256_sidecar(jar_path: &Path) -> CoreResult<()> {
    let hex = compute_sha256_hex(jar_path)?;
    let sidecar = sidecar_path_for(jar_path);
    let mut file = File::create(&sidecar).map_err(|e| {
        CoreError::io(format!(
            "建立雜湊 sidecar 失敗 ({})：{e}",
            sidecar.display()
        ))
    })?;
    file.write_all(hex.as_bytes())
        .map_err(|e| CoreError::io(format!("寫入雜湊 sidecar 失敗：{e}")))?;
    Ok(())
}

/// 清理指定載入器過舊的快取安裝器與殘留 `.part`（保留 current 與最近 N-1 個，略過使用中檔案）。
pub fn cleanup_old_cached_installers(cache_dir: &Path, loader: LoaderKind, current_jar: &Path) {
    let Some(policy) = cache_policy_for(loader) else {
        return;
    };
    let Some(current_name) = current_jar.file_name().and_then(|s| s.to_str()) else {
        return;
    };
    let Ok(entries) = fs::read_dir(cache_dir) else {
        return;
    };
    let active_snapshot: HashSet<String> = active_installers()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();

    type CacheGroupEntry = (Option<std::time::SystemTime>, Vec<(PathBuf, bool)>);
    let mut groups: HashMap<String, CacheGroupEntry> = HashMap::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = file_name.to_ascii_lowercase();
        let (jar_key, is_part, is_jar) = if let Some(stem) = lower.strip_suffix(".sha256") {
            (stem.to_owned(), false, false)
        } else if let Some(stem) = lower.strip_suffix(".part") {
            (stem.to_owned(), true, false)
        } else {
            (lower.clone(), false, true)
        };
        if !jar_key.starts_with(policy.prefix)
            || !jar_key.ends_with(policy.suffix)
            || jar_key.len() <= policy.prefix.len() + policy.suffix.len()
        {
            continue;
        }
        if active_snapshot.contains(&jar_key) && !jar_key.eq_ignore_ascii_case(current_name) {
            continue;
        }
        let mtime = is_jar
            .then(|| entry.metadata().ok().and_then(|m| m.modified().ok()))
            .flatten();
        let group = groups.entry(jar_key).or_insert_with(|| (None, Vec::new()));
        if mtime.is_some() {
            group.0 = mtime;
        }
        group.1.push((path, is_part));
    }

    let mut kept: HashSet<String> = HashSet::new();
    kept.insert(current_name.to_ascii_lowercase());
    let keep_other = policy.keep_count.saturating_sub(1);
    if keep_other > 0 {
        let mut others: Vec<(String, std::time::SystemTime)> = groups
            .iter()
            .filter(|(name, (mtime, _))| {
                !name.eq_ignore_ascii_case(current_name) && mtime.is_some()
            })
            .filter_map(|(name, (mtime, _))| mtime.map(|t| (name.clone(), t)))
            .collect();
        others.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        for (name, _) in others.into_iter().take(keep_other) {
            kept.insert(name);
        }
    }

    for (jar_key, (_, artifacts)) in groups {
        let keep_group = kept.contains(&jar_key);
        for (path, is_part) in artifacts {
            if !keep_group || is_part {
                SafeFileSystem::try_delete_file(&path);
            }
        }
    }
}

/// 取得快取中的安裝器（若完整則直接重用，否則下載、建立 `.sha256` sidecar 並清理舊檔）。
fn obtain_cached_installer(
    http: &HttpDownloadClient,
    hosts: &[&str],
    loader: LoaderKind,
    file_name: &str,
    download_url: &str,
    on_progress: &dyn Fn(i32, &str),
) -> CoreResult<(PathBuf, ActiveInstallerGuard)> {
    let cache_dir = RuntimePaths::installer_cache_dir()?;
    let cached_path = cache_dir.join(file_name);
    let guard = ActiveInstallerGuard::acquire(file_name.to_owned());

    if is_cached_installer_intact(&cached_path) {
        AppLogger::info(
            "installer_cache",
            format!("重用已驗證的快取安裝器：{file_name}"),
        );
        on_progress(28, &format!("已命中安裝器快取：{file_name}"));
        return Ok((cached_path, guard));
    }

    on_progress(15, &format!("正在下載安裝器：{file_name}..."));
    http.download_to_file(download_url, &cached_path, hosts, MAX_CORE_JAR_BYTES)?;
    if let Err(err) = write_sha256_sidecar(&cached_path) {
        AppLogger::warn_with_detail(
            "installer_cache",
            format!("寫入安裝器快取雜湊失敗：{file_name}"),
            &err,
        );
    }
    cleanup_old_cached_installers(&cache_dir, loader, &cached_path);
    on_progress(28, &format!("安裝器下載完成：{file_name}"));
    Ok((cached_path, guard))
}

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
        Self::install_loader_with_progress(
            server_dir,
            loader,
            mc_version,
            loader_version,
            java_exe,
            |_, _| {},
        )
    }

    /// 下載並安裝指定載入器核心，並透過 `on_progress(percent, message)` 回報安裝進度。
    pub fn install_loader_with_progress<F>(
        server_dir: &Path,
        loader: LoaderKind,
        mc_version: &str,
        loader_version: &str,
        java_exe: &Path,
        on_progress: F,
    ) -> CoreResult<String>
    where
        F: Fn(i32, &str) + Send + Sync,
    {
        let stable_dir = SafeFileSystem::resolve_stable_directory(server_dir, true)?;
        let http = HttpDownloadClient::new(HTTP_USER_AGENT, Duration::from_secs(60))?;
        let hosts = allowed_hosts_for_loader(loader);
        let mc = mc_version.trim();
        let catalog = LoaderCatalogClient::new()?;
        on_progress(5, "正在解析載入器版本...");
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
                on_progress(15, "正在查詢 Paper 下載資訊...");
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
                on_progress(40, "正在下載 Paper 核心 server.jar...");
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
                on_progress(95, "Paper 核心下載完成");
                Ok(ServerDefaults::SERVER_JAR_FILE.to_owned())
            }
            LoaderKind::Fabric => {
                on_progress(15, "正在查詢 Fabric 安裝器版本...");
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
                on_progress(45, "正在下載 Fabric 核心 server.jar...");
                http.download_to_file(&dl_url, &dest, hosts, MAX_CORE_JAR_BYTES)?;
                on_progress(95, "Fabric 核心下載完成");
                Ok(ServerDefaults::SERVER_JAR_FILE.to_owned())
            }
            LoaderKind::Quilt => {
                on_progress(10, "正在查詢 Quilt 安裝器版本...");
                let meta_xml = http.get_text(
                    "https://maven.quiltmc.org/repository/release/org/quiltmc/quilt-installer/maven-metadata.xml",
                    hosts,
                    MAX_API_JSON_BYTES,
                )?;
                let installer_ver = parse_maven_metadata_release(&meta_xml)
                    .ok_or_else(|| CoreError::http("無法解析 Quilt installer 最新版本"))?;
                let file_name = format!("quilt-installer-{installer_ver}.jar");
                let dl_url = format!(
                    "https://maven.quiltmc.org/repository/release/org/quiltmc/quilt-installer/{installer_ver}/{file_name}"
                );
                let (installer_path, _guard) = obtain_cached_installer(
                    &http,
                    hosts,
                    LoaderKind::Quilt,
                    &file_name,
                    &dl_url,
                    &on_progress,
                )?;
                run_java_installer(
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
                    "Quilt",
                    &on_progress,
                )?;
                detect_launch_target(&stable_dir, LoaderKind::Quilt)
                    .ok_or_else(|| CoreError::process("Quilt 安裝完成後找不到核心啟動檔"))
            }
            LoaderKind::Forge => {
                let file_name = format!("forge-{mc}-{effective_loader_ver}-installer.jar");
                let dl_url = format!(
                    "https://maven.minecraftforge.net/net/minecraftforge/forge/{mc}-{effective_loader_ver}/{file_name}"
                );
                let (installer_path, _guard) = obtain_cached_installer(
                    &http,
                    hosts,
                    LoaderKind::Forge,
                    &file_name,
                    &dl_url,
                    &on_progress,
                )?;
                run_java_installer(
                    java_exe,
                    &stable_dir,
                    &[
                        "-jar".to_owned(),
                        installer_path.to_string_lossy().into_owned(),
                        "--installServer".to_owned(),
                    ],
                    "Forge",
                    &on_progress,
                )?;
                detect_launch_target(&stable_dir, LoaderKind::Forge).ok_or_else(|| {
                    CoreError::process(
                        "Forge 安裝完成後找不到啟動目標（win_args.txt 或 forge jar）",
                    )
                })
            }
            LoaderKind::NeoForge => {
                let file_name = format!("neoforge-{effective_loader_ver}-installer.jar");
                let dl_url = format!(
                    "https://maven.neoforged.net/releases/net/neoforged/neoforge/{effective_loader_ver}/{file_name}"
                );
                let (installer_path, _guard) = obtain_cached_installer(
                    &http,
                    hosts,
                    LoaderKind::NeoForge,
                    &file_name,
                    &dl_url,
                    &on_progress,
                )?;
                run_java_installer(
                    java_exe,
                    &stable_dir,
                    &[
                        "-jar".to_owned(),
                        installer_path.to_string_lossy().into_owned(),
                        "--installServer".to_owned(),
                    ],
                    "NeoForge",
                    &on_progress,
                )?;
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

fn run_java_installer(
    java_exe: &Path,
    working_dir: &Path,
    args: &[String],
    label: &str,
    on_progress: &dyn Fn(i32, &str),
) -> CoreResult<()> {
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
    let mut estimator = InstallerProgressEstimator::new();
    on_progress(
        estimator.current(),
        &format!("正在執行 {label} 安裝器 ({}%)...", estimator.current()),
    );
    let proc = ProcessRunner::new().spawn_managed(&spec)?;
    let (code, output) = proc.wait_with_line_callback_timeout(INSTALLER_TIMEOUT, |line| {
        let prev = estimator.current();
        let next = estimator.feed_output(line);
        if next != prev {
            on_progress(next, &format!("正在安裝 {label} ({next}%)..."));
        }
    })?;
    if code != 0 {
        let tail: String = output
            .lines()
            .rev()
            .take(16)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        let err = CoreError::process(format!("載入器安裝器執行失敗（exit={code}）：\n{tail}"));
        AppLogger::error_with_detail(
            "installer",
            format!("{label} 安裝器執行失敗（exit={code}）"),
            &err,
        );
        return Err(err);
    }
    on_progress(99, &format!("{label} 安裝完成，正在驗證啟動目標..."));
    Ok(())
}
