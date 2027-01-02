use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use msm_core::{
    CoreError, CoreResult, DownloadExpectation, HashAlgorithm, HttpPort, ProcessLaunchSpec,
};
use msm_domain::{LoaderKind, ServerDefaults};

use crate::fs::{RuntimePaths, SafeFileSystem};
use crate::http::{HttpDownloadClient, compute_file_hash_hex};
use crate::loaders::catalog::allowed_hosts_for_loader;
use crate::loaders::catalog_client::{
    HTTP_USER_AGENT, LoaderCatalogClient, MAX_API_JSON_BYTES, PAPER_FILL_V3_PROJECT_URL,
};
use crate::loaders::integrity::detect_launch_target;
use crate::loaders::parsers::{
    parse_fabric_loader_versions, parse_maven_metadata_release, parse_paper_fill_v3_builds,
};
use crate::logging::AppLogger;
use crate::process::ProcessRunner;

const MAX_CORE_JAR_BYTES: u64 = 512 * 1024 * 1024;
const DEFAULT_INSTALLER_CACHE_KEEP_COUNT: usize = 2;
const INSTALLER_TIMEOUT: Duration = Duration::from_secs(300);

static ACTIVE_INSTALLERS: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
static INSTALLER_DOWNLOAD_LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();

fn active_installers() -> &'static Mutex<HashMap<String, usize>> {
    ACTIVE_INSTALLERS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn download_lock_for(file_name: &str) -> Arc<Mutex<()>> {
    let key = file_name.to_ascii_lowercase();
    let map = INSTALLER_DOWNLOAD_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    guard
        .entry(key)
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

struct ActiveInstallerGuard(String);

impl ActiveInstallerGuard {
    fn acquire(file_name: &str) -> Self {
        let key = file_name.to_ascii_lowercase();
        if let Ok(mut guard) = active_installers().lock() {
            *guard.entry(key.clone()).or_insert(0) += 1;
        }
        Self(key)
    }
}

impl Drop for ActiveInstallerGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = active_installers().lock()
            && let Some(count) = guard.get_mut(&self.0)
        {
            if *count <= 1 {
                guard.remove(&self.0);
            } else {
                *count -= 1;
            }
        }
    }
}

fn validate_safe_version_token(label: &str, value: &str) -> CoreResult<String> {
    let trimmed = value.trim();
    if !crate::loaders::parsers::is_safe_version_token(trimmed) {
        return Err(CoreError::validation(format!(
            "{label} contains invalid characters: {value}"
        )));
    }
    Ok(trimmed.to_owned())
}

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
    let recorded = match SafeFileSystem::read_bytes_bounded(&sidecar, 1024).and_then(|bytes| {
        String::from_utf8(bytes)
            .map_err(|e| CoreError::io(format!("Invalid hash file encoding: {e}")))
    }) {
        Ok(s) => s.trim().to_owned(),
        Err(err) => {
            AppLogger::warn_with_detail(
                "installer_cache",
                format!(
                    "Failed to read installer hash record; re-downloading: {}",
                    sidecar.display()
                ),
                &err,
            );
            return false;
        }
    };
    if !is_valid_sha256_hex(&recorded) {
        AppLogger::warn(
            "installer_cache",
            format!(
                "Invalid installer hash record format; re-downloading: {}",
                sidecar.display()
            ),
        );
        return false;
    }
    match compute_file_hash_hex(jar_path, HashAlgorithm::Sha256) {
        Ok(actual) if actual.eq_ignore_ascii_case(&recorded) => true,
        Ok(_) => {
            AppLogger::warn(
                "installer_cache",
                format!(
                    "Cached installer hash mismatch; re-downloading: {}",
                    jar_path.display()
                ),
            );
            false
        }
        Err(err) => {
            AppLogger::warn_with_detail(
                "installer_cache",
                format!(
                    "Failed to compute cached installer hash: {}",
                    jar_path.display()
                ),
                &err,
            );
            false
        }
    }
}

fn write_sha256_sidecar_hex(jar_path: &Path, hex: &str) -> CoreResult<()> {
    let sidecar = sidecar_path_for(jar_path);
    SafeFileSystem::write_atomic(&sidecar, hex.trim().as_bytes())
}

fn fetch_optional_upstream_sha256(
    http: &HttpDownloadClient,
    hosts: &[&str],
    download_url: &str,
) -> Option<String> {
    let sha_url = format!("{download_url}.sha256");
    let text = http.get_text(&sha_url, hosts, 1024).ok()?;
    let candidate = text.split_whitespace().next()?.trim();
    if is_valid_sha256_hex(candidate) {
        Some(candidate.to_ascii_lowercase())
    } else {
        None
    }
}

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
        .map(|g| {
            g.iter()
                .filter(|(_, count)| **count > 0)
                .map(|(k, _)| k.clone())
                .collect()
        })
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
            (lower, false, true)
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
        others.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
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

fn obtain_cached_installer(
    http: &HttpDownloadClient,
    hosts: &[&str],
    loader: LoaderKind,
    file_name: &str,
    download_url: &str,
    on_progress: &dyn Fn(i32, &str),
) -> CoreResult<(PathBuf, ActiveInstallerGuard)> {
    let safe_file_name = SafeFileSystem::sanitize_single_file_name(file_name)?;
    let cache_dir = RuntimePaths::installer_cache_dir()?;
    let cached_path = cache_dir.join(&safe_file_name);
    let guard = ActiveInstallerGuard::acquire(&safe_file_name);
    let file_lock = download_lock_for(&safe_file_name);
    let _download_guard = file_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    if is_cached_installer_intact(&cached_path) {
        AppLogger::info(
            "installer_cache",
            format!("Reusing verified cached installer: {safe_file_name}"),
        );
        on_progress(28, &format!("Using cached installer: {safe_file_name}"));
        return Ok((cached_path, guard));
    }

    on_progress(15, &format!("Downloading installer: {safe_file_name}..."));
    let sidecar_hex =
        if let Some(upstream_sha256) = fetch_optional_upstream_sha256(http, hosts, download_url) {
            http.download_verified(
                download_url,
                &cached_path,
                hosts,
                &DownloadExpectation {
                    algorithm: HashAlgorithm::Sha256,
                    expected_hex: upstream_sha256.clone(),
                    max_bytes: MAX_CORE_JAR_BYTES,
                },
            )?;
            upstream_sha256
        } else {
            http.download_to_file_returning_sha256(
                download_url,
                &cached_path,
                hosts,
                MAX_CORE_JAR_BYTES,
            )?
        };
    if let Err(err) = write_sha256_sidecar_hex(&cached_path, &sidecar_hex) {
        AppLogger::warn_with_detail(
            "installer_cache",
            format!("Failed to write installer cache hash: {safe_file_name}"),
            &err,
        );
    }
    cleanup_old_cached_installers(&cache_dir, loader, &cached_path);
    on_progress(28, &format!("Installer downloaded: {safe_file_name}"));
    Ok((cached_path, guard))
}

pub struct LoaderInstallerService;

struct JavaInstallerArgs<'a> {
    loader: LoaderKind,
    stable_dir: &'a Path,
    mc: &'a str,
    effective_loader_ver: &'a str,
    java_exe: &'a Path,
}

impl LoaderInstallerService {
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
        let mc = validate_safe_version_token("Minecraft version", mc_version)?;
        let catalog = LoaderCatalogClient::new()?;
        on_progress(5, "Resolving loader version...");
        let effective_loader_ver =
            if loader != LoaderKind::Paper && loader_version.trim().is_empty() {
                let raw = catalog
                    .fetch_loader_build_entries(loader, &mc)?
                    .into_iter()
                    .next()
                    .map(|e| e.version)
                    .ok_or_else(|| {
                        CoreError::http(format!(
                            "No available {} loader version found for Minecraft {mc}",
                            loader.descriptor().display_name
                        ))
                    })?;
                validate_safe_version_token("Loader version", &raw)?
            } else if loader_version.trim().is_empty() {
                String::new()
            } else {
                validate_safe_version_token("Loader version", loader_version)?
            };

        match loader {
            LoaderKind::Paper => Self::install_paper(
                &http,
                hosts,
                &stable_dir,
                &mc,
                &effective_loader_ver,
                &on_progress,
            ),
            LoaderKind::Fabric => Self::install_fabric(
                &http,
                hosts,
                &stable_dir,
                &mc,
                &effective_loader_ver,
                &on_progress,
            ),
            LoaderKind::Quilt | LoaderKind::Forge | LoaderKind::NeoForge => {
                Self::install_via_java_installer(
                    &http,
                    hosts,
                    &JavaInstallerArgs {
                        loader,
                        stable_dir: &stable_dir,
                        mc: &mc,
                        effective_loader_ver: &effective_loader_ver,
                        java_exe,
                    },
                    &on_progress,
                )
            }
            _ => Err(CoreError::validation(format!(
                "Automatic installation is not supported for loader: {}",
                loader.descriptor().display_name
            ))),
        }
    }

    fn install_paper(
        http: &HttpDownloadClient,
        hosts: &[&str],
        stable_dir: &Path,
        mc: &str,
        effective_loader_ver: &str,
        on_progress: &dyn Fn(i32, &str),
    ) -> CoreResult<String> {
        on_progress(15, "Querying Paper download metadata...");
        let builds_url = format!("{PAPER_FILL_V3_PROJECT_URL}/versions/{mc}/builds");
        let builds_json = http.get_text(&builds_url, hosts, MAX_API_JSON_BYTES)?;
        let builds = parse_paper_fill_v3_builds(&builds_json)?;
        let selected = if effective_loader_ver.is_empty() {
            builds.first().ok_or_else(|| {
                CoreError::http(format!("No STABLE Paper server builds available for {mc}"))
            })?
        } else {
            builds
                .iter()
                .find(|b| b.build_id == effective_loader_ver)
                .ok_or_else(|| {
                    CoreError::http(format!(
                        "Paper build {effective_loader_ver} not found for Minecraft {mc}"
                    ))
                })?
        };
        let dest = stable_dir.join(ServerDefaults::SERVER_JAR_FILE);
        on_progress(40, "Downloading Paper server.jar...");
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
            http.download_to_file(&selected.download_url, &dest, hosts, MAX_CORE_JAR_BYTES)?;
        }
        on_progress(95, "Paper server core downloaded");
        Ok(ServerDefaults::SERVER_JAR_FILE.to_owned())
    }

    fn install_fabric(
        http: &HttpDownloadClient,
        hosts: &[&str],
        stable_dir: &Path,
        mc: &str,
        effective_loader_ver: &str,
        on_progress: &dyn Fn(i32, &str),
    ) -> CoreResult<String> {
        on_progress(15, "Querying Fabric installer version...");
        let inst_json = http.get_text(
            "https://meta.fabricmc.net/v2/versions/installer",
            hosts,
            MAX_API_JSON_BYTES,
        )?;
        let installer_ver = parse_fabric_loader_versions(&inst_json)?
            .into_iter()
            .next()
            .ok_or_else(|| CoreError::http("No available Fabric installer version found"))?;
        let installer_ver =
            validate_safe_version_token("Fabric installer version", &installer_ver)?;
        let dl_url = format!(
            "https://meta.fabricmc.net/v2/versions/loader/{mc}/{effective_loader_ver}/{installer_ver}/server/jar"
        );
        let dest = stable_dir.join(ServerDefaults::SERVER_JAR_FILE);
        on_progress(45, "Downloading Fabric server.jar...");
        http.download_to_file(&dl_url, &dest, hosts, MAX_CORE_JAR_BYTES)?;
        on_progress(95, "Fabric server core downloaded");
        Ok(ServerDefaults::SERVER_JAR_FILE.to_owned())
    }

    fn install_via_java_installer(
        http: &HttpDownloadClient,
        hosts: &[&str],
        args: &JavaInstallerArgs<'_>,
        on_progress: &dyn Fn(i32, &str),
    ) -> CoreResult<String> {
        let &JavaInstallerArgs {
            loader,
            stable_dir,
            mc,
            effective_loader_ver,
            java_exe,
        } = args;
        let (file_name, dl_url, label, missing_msg) = match loader {
            LoaderKind::Quilt => {
                on_progress(10, "Querying Quilt installer version...");
                let meta_xml = http.get_text(
                    "https://maven.quiltmc.org/repository/release/org/quiltmc/quilt-installer/maven-metadata.xml",
                    hosts,
                    MAX_API_JSON_BYTES,
                )?;
                let installer_ver = parse_maven_metadata_release(&meta_xml).ok_or_else(|| {
                    CoreError::http("Failed to parse latest Quilt installer version")
                })?;
                let installer_ver =
                    validate_safe_version_token("Quilt installer version", &installer_ver)?;
                let file_name = format!("quilt-installer-{installer_ver}.jar");
                let dl_url = format!(
                    "https://maven.quiltmc.org/repository/release/org/quiltmc/quilt-installer/{installer_ver}/{file_name}"
                );
                (
                    file_name,
                    dl_url,
                    "Quilt",
                    "Quilt core launch file not found after installation",
                )
            }
            LoaderKind::Forge => {
                let file_name = format!("forge-{mc}-{effective_loader_ver}-installer.jar");
                let dl_url = format!(
                    "https://maven.minecraftforge.net/net/minecraftforge/forge/{mc}-{effective_loader_ver}/{file_name}"
                );
                (
                    file_name,
                    dl_url,
                    "Forge",
                    "Forge launch target (win_args.txt or forge jar) not found after installation",
                )
            }
            LoaderKind::NeoForge => {
                let file_name = format!("neoforge-{effective_loader_ver}-installer.jar");
                let dl_url = format!(
                    "https://maven.neoforged.net/releases/net/neoforged/neoforge/{effective_loader_ver}/{file_name}"
                );
                (
                    file_name,
                    dl_url,
                    "NeoForge",
                    "NeoForge win_args.txt not found after installation",
                )
            }
            _ => unreachable!("unsupported java installer loader"),
        };
        let (installer_path, _guard) =
            obtain_cached_installer(http, hosts, loader, &file_name, &dl_url, on_progress)?;
        let installer_str = installer_path.to_string_lossy().into_owned();
        let args = if loader == LoaderKind::Quilt {
            vec![
                "-jar".to_owned(),
                installer_str,
                "install".to_owned(),
                "server".to_owned(),
                mc.to_owned(),
                effective_loader_ver.to_owned(),
                "--download-server".to_owned(),
                "--install-dir=.".to_owned(),
            ]
        } else {
            vec![
                "-jar".to_owned(),
                installer_str,
                "--installServer".to_owned(),
            ]
        };
        run_java_installer(java_exe, stable_dir, &args, label, on_progress)?;
        detect_launch_target(stable_dir, loader).ok_or_else(|| CoreError::process(missing_msg))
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
        &format!("Running {label} installer ({}%)...", estimator.current()),
    );
    let proc = ProcessRunner::new().spawn_managed(&spec)?;
    let (code, output) = proc.wait_with_line_callback_timeout(INSTALLER_TIMEOUT, |line| {
        let prev = estimator.current();
        let next = estimator.feed_output(line);
        if next != prev {
            on_progress(next, &format!("Installing {label} ({next}%)..."));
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
        let err = CoreError::process(format!("Loader installer failed (exit={code}):\n{tail}"));
        AppLogger::error_with_detail(
            "installer",
            format!("{label} installer failed (exit={code})"),
            &err,
        );
        return Err(err);
    }
    on_progress(
        99,
        &format!("{label} installed, verifying launch target..."),
    );
    Ok(())
}
