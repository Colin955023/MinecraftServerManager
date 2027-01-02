use std::fs;
use std::path::{Path, PathBuf};

use msm_core::{CoreError, CoreResult, ServerRegistryPort, resolve_effective_min_memory_mb};
use msm_domain::{
    LoaderKind, MinecraftVersion, ServerConfig, ServerConfigParams, ServerDefaults, ServerName,
};

use crate::config::{ServerRegistryStore, StartScriptWriter};
use crate::fs::{SafeFileSystem, SafeZipArchive};
use crate::servers::inspector::ServerInspector;
use crate::servers::mrpack::MrpackPackageReader;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImportTransferMode {
    #[default]
    Copy,
    Move,
}

#[derive(Debug, Clone)]
pub struct ImportServerResult {
    pub config: ServerConfig,
    pub server_dir: PathBuf,
    pub transfer_note: Option<String>,
}

pub struct ServerImportWorkflow;

impl ServerImportWorkflow {
    fn ensure_import_target_available(
        stable_root: &Path,
        name: &ServerName,
    ) -> CoreResult<PathBuf> {
        if ServerRegistryStore::new(stable_root)
            .find_by_str(name.as_str())?
            .is_some()
        {
            return Err(CoreError::validation(format!(
                "Server name already exists: {}. Choose a different name to avoid overwriting existing settings.",
                name.as_str()
            )));
        }
        let dest_dir = stable_root.join(name.as_str());
        if dest_dir.exists() {
            return Err(CoreError::validation(format!(
                "Server directory already exists: {}",
                dest_dir.display()
            )));
        }
        Ok(dest_dir)
    }

    pub fn import_from_directory_with_progress<F>(
        servers_root: &Path,
        source_dir: &Path,
        name: ServerName,
        minecraft_version: Option<MinecraftVersion>,
        loader_override: Option<LoaderKind>,
        transfer_mode: ImportTransferMode,
        on_progress: F,
    ) -> CoreResult<ImportServerResult>
    where
        F: Fn(i32, &str),
    {
        on_progress(5, "Preparing import environment...");
        let stable_root = SafeFileSystem::resolve_stable_directory(servers_root, true)?;
        let stable_source = SafeFileSystem::resolve_stable_directory(source_dir, false)?;
        let dest_dir = Self::ensure_import_target_available(&stable_root, &name)?;
        if transfer_mode == ImportTransferMode::Move {
            if SafeFileSystem::is_same_or_descendant(&stable_root, &stable_source)
                || SafeFileSystem::is_same_or_descendant(&dest_dir, &stable_source)
            {
                return Err(CoreError::validation(
                    "Move mode refuses to delete a parent directory containing the target servers root",
                ));
            }
            for srv in ServerRegistryStore::new(&stable_root).get_all()? {
                let srv_path = Path::new(srv.path());
                if !srv.path().trim().is_empty()
                    && (SafeFileSystem::is_same_or_descendant(srv_path, &stable_source)
                        || SafeFileSystem::is_same_or_descendant(&stable_source, srv_path))
                {
                    return Err(CoreError::validation(format!(
                        "Move mode source overlaps registered server '{}'",
                        srv.name().as_str()
                    )));
                }
            }
        }
        SafeFileSystem::resolve_stable_directory(&dest_dir, true)?;
        let import_res = (|| -> CoreResult<ImportServerResult> {
            on_progress(10, "Copying server files...");
            SafeFileSystem::copy_tree_bounded_with_progress(
                &stable_source,
                &dest_dir,
                100_000,
                64,
                |done, total| {
                    let pct = map_progress(done, total, 10, 68, 40);
                    on_progress(pct, &format!("Copying server files ({done}/{total})..."));
                },
            )?;

            on_progress(
                75,
                "Detecting server core and configuring startup script...",
            );
            let mut result = Self::finalize_imported_dir(
                &stable_root,
                &dest_dir,
                name,
                minecraft_version,
                loader_override,
                String::new(),
            )?;
            if transfer_mode == ImportTransferMode::Move {
                on_progress(92, "Removing original source folder...");
                let (_, note) =
                    Self::remove_source_after_move(&stable_source, &dest_dir, &stable_root);
                result.transfer_note = match (result.transfer_note.take(), note) {
                    (Some(a), Some(b)) => Some(format!("{a}; {b}")),
                    (a, b) => a.or(b),
                };
            }
            on_progress(100, "Server import complete!");
            Ok(result)
        })();
        if import_res.is_err()
            && dest_dir.exists()
            && let Err(err) = fs::remove_dir_all(&dest_dir)
        {
            crate::AppLogger::warn_with_detail(
                "import",
                format!(
                    "Failed to clean up partial target directory after import failure ({})",
                    dest_dir.display()
                ),
                &err,
            );
        }
        import_res
    }

    pub fn import_from_zip_with_progress<F>(
        servers_root: &Path,
        zip_path: &Path,
        name: ServerName,
        minecraft_version: Option<MinecraftVersion>,
        loader_override: Option<LoaderKind>,
        transfer_mode: ImportTransferMode,
        on_progress: F,
    ) -> CoreResult<ImportServerResult>
    where
        F: Fn(i32, &str),
    {
        on_progress(5, "Preparing extraction environment...");
        let stable_root = SafeFileSystem::resolve_stable_directory(servers_root, true)?;
        let dest_dir = Self::ensure_import_target_available(&stable_root, &name)?;

        let staging = stable_root.join(format!(
            "{}import-{}",
            ServerDefaults::INTERNAL_PREFIX,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let res = (|| -> CoreResult<ImportServerResult> {
            on_progress(10, "Extracting server archive...");
            if !zip_path.is_file() {
                return Err(CoreError::io(format!(
                    "Archive file does not exist: {}",
                    zip_path.display()
                )));
            }
            SafeZipArchive::extract_to_directory_with_progress(
                zip_path,
                &staging,
                |extracted, total| {
                    let pct = map_progress(extracted, total, 10, 62, 35);
                    on_progress(pct, &format!("Extracting files ({pct}%)..."));
                },
            )?;
            on_progress(66, "Organizing server directory...");
            let effective_root = unwrap_single_nested_dir(&staging);
            if let Err(err) = fs::rename(&effective_root, &dest_dir) {
                crate::AppLogger::warn_with_detail(
                    "import",
                    format!(
                        "Direct move failed during ZIP import; falling back to file-by-file copy ({} -> {})",
                        effective_root.display(),
                        dest_dir.display()
                    ),
                    &err,
                );
                SafeFileSystem::resolve_stable_directory(&dest_dir, true)?;
                SafeFileSystem::copy_tree_bounded_with_progress(
                    &effective_root,
                    &dest_dir,
                    100_000,
                    64,
                    |done, total| {
                        let pct = map_progress(done, total, 66, 76, 70);
                        on_progress(pct, &format!("Moving files ({done}/{total})..."));
                    },
                )?;
            }
            on_progress(
                80,
                "Detecting server core and configuring startup script...",
            );
            let mut imported = Self::finalize_imported_dir(
                &stable_root,
                &dest_dir,
                name,
                minecraft_version,
                loader_override,
                String::new(),
            )?;
            if transfer_mode == ImportTransferMode::Move {
                on_progress(94, "Removing original archive...");
                let (_, note) = Self::remove_source_after_move(zip_path, &dest_dir, &stable_root);
                imported.transfer_note = match (imported.transfer_note.take(), note) {
                    (Some(a), Some(b)) => Some(format!("{a}; {b}")),
                    (a, b) => a.or(b),
                };
            }
            on_progress(100, "Server import complete!");
            Ok(imported)
        })();
        let _ = fs::remove_dir_all(&staging);
        if res.is_err()
            && dest_dir.exists()
            && let Err(err) = fs::remove_dir_all(&dest_dir)
        {
            crate::AppLogger::warn_with_detail(
                "import",
                format!(
                    "Failed to clean up partial target directory after ZIP import failure ({})",
                    dest_dir.display()
                ),
                &err,
            );
        }
        res
    }

    pub fn remove_source_after_move(
        source_path: &Path,
        dest_dir: &Path,
        servers_root: &Path,
    ) -> (bool, Option<String>) {
        if msm_win32::fs_handle::is_reparse_point(source_path).unwrap_or(true) {
            return (
                false,
                Some(
                    "Safety guard: refused to remove symlink or unverified original source"
                        .to_owned(),
                ),
            );
        }
        let canonical_src =
            fs::canonicalize(source_path).unwrap_or_else(|_| source_path.to_path_buf());
        let canonical_dest = fs::canonicalize(dest_dir).unwrap_or_else(|_| dest_dir.to_path_buf());
        let canonical_root =
            fs::canonicalize(servers_root).unwrap_or_else(|_| servers_root.to_path_buf());
        if SafeFileSystem::is_same_or_descendant(&canonical_src, &canonical_dest)
            || SafeFileSystem::is_same_or_descendant(&canonical_src, &canonical_root)
        {
            return (
                false,
                Some(
                    "Safety guard: kept original source to avoid deleting server target directory"
                        .to_owned(),
                ),
            );
        }
        let res = if source_path.is_dir() {
            fs::remove_dir_all(source_path)
        } else {
            fs::remove_file(source_path)
        };
        match res {
            Ok(()) => {
                crate::logging::AppLogger::info(
                    "import",
                    format!(
                        "Safely removed original source in move mode: {}",
                        source_path.display()
                    ),
                );
                (true, Some("Removed original source after move".to_owned()))
            }
            Err(err) => {
                crate::logging::AppLogger::warn(
                    "import",
                    format!(
                        "Server imported, but failed to remove original source ({}): {err}",
                        source_path.display()
                    ),
                );
                (
                    false,
                    Some(format!(
                        "Server imported, but failed to delete original source (it may be in use): {err}"
                    )),
                )
            }
        }
    }

    pub fn prepare_from_mrpack(
        servers_root: &Path,
        mrpack_path: &Path,
        name: &ServerName,
    ) -> CoreResult<(ImportServerResult, crate::servers::mrpack::MrpackManifest)> {
        let manifest = MrpackPackageReader::inspect(mrpack_path)?;
        let stable_root = SafeFileSystem::resolve_stable_directory(servers_root, true)?;
        let dest_dir = Self::ensure_import_target_available(&stable_root, name)?;
        SafeFileSystem::resolve_stable_directory(&dest_dir, true)?;
        let res = (|| -> CoreResult<ImportServerResult> {
            MrpackPackageReader::extract_overrides(mrpack_path, &dest_dir)?;
            Self::finalize_imported_dir(
                &stable_root,
                &dest_dir,
                name.clone(),
                Some(manifest.minecraft_version.clone()),
                Some(manifest.loader_type),
                manifest.loader_version.clone(),
            )
        })();
        match res {
            Ok(imported) => Ok((imported, manifest)),
            Err(err) => {
                if let Err(rerr) =
                    ServerRegistryStore::new(&stable_root).remove_by_name(name.as_str())
                {
                    crate::logging::AppLogger::warn(
                        "import",
                        format!(
                            "Failed to remove registry entry after MRPack preparation failure: {rerr}"
                        ),
                    );
                }
                if dest_dir.is_dir()
                    && let Err(rerr) = fs::remove_dir_all(&dest_dir)
                {
                    crate::logging::AppLogger::warn(
                        "import",
                        format!(
                            "Failed to clean up directory after MRPack preparation failure ({}): {rerr}",
                            dest_dir.display()
                        ),
                    );
                }
                Err(err)
            }
        }
    }

    fn finalize_imported_dir(
        servers_root: &Path,
        server_dir: &Path,
        name: ServerName,
        minecraft_version: Option<MinecraftVersion>,
        loader_override: Option<LoaderKind>,
        loader_version: String,
    ) -> CoreResult<ImportServerResult> {
        let detected = ServerInspector::inspect_directory(server_dir);
        let loader_type = loader_override.unwrap_or(detected.loader_type);
        let resolved_mc = match minecraft_version {
            Some(v) => v,
            None => detected
                .minecraft_version
                .as_deref()
                .and_then(|raw| MinecraftVersion::parse(raw).ok())
                .unwrap_or_else(|| {
                    MinecraftVersion::parse("1.21.4").expect("default version is valid")
                }),
        };
        let memory_max_mb = detected
            .memory_max_mb
            .unwrap_or(ServerDefaults::DEFAULT_MEMORY_MAX_MB);
        let memory_min_mb = detected
            .memory_min_mb
            .filter(|&m| m > 0 && m <= memory_max_mb);

        let config = ServerConfig::new(ServerConfigParams {
            name,
            minecraft_version: resolved_mc,
            loader_type,
            loader_version,
            memory_max_mb,
            memory_min_mb,
            path: server_dir.to_string_lossy().into_owned(),
            jvm_args: detected.jvm_args.clone(),
            backup_path: String::new(),
            java_path: String::new(),
            backup_interval_hours: 0,
        })?;

        let mut script_note: Option<String> = None;
        if let Some(target) = detected.launch_target {
            let eff_min =
                resolve_effective_min_memory_mb(config.memory_min_mb(), config.memory_max_mb());
            if matches!(
                config.loader_type(),
                LoaderKind::Forge | LoaderKind::NeoForge
            ) && let Err(err) = StartScriptWriter::write_user_jvm_args(
                server_dir,
                config.memory_max_mb(),
                Some(eff_min),
                config.jvm_args(),
                config.loader_type(),
                None,
            ) {
                crate::AppLogger::warn_with_detail(
                    "import",
                    "Failed to sync user_jvm_args.txt",
                    &err,
                );
            }
            let existing_bat = server_dir.join(ServerDefaults::START_SERVER_BAT_FILE);
            if existing_bat.is_file() {
                let backup_bat =
                    server_dir.join(format!("{}.bak", ServerDefaults::START_SERVER_BAT_FILE));
                if let Err(err) = fs::copy(&existing_bat, &backup_bat) {
                    crate::AppLogger::warn_with_detail(
                        "import",
                        "Failed to back up existing start_server.bat to .bak",
                        &err,
                    );
                }
            }
            match StartScriptWriter::write_start_bat(
                server_dir,
                &crate::config::StartScriptParams {
                    launch_target: &target,
                    memory_max_mb: config.memory_max_mb(),
                    memory_min_mb: eff_min,
                    java_path: ServerDefaults::DEFAULT_JAVA_COMMAND,
                    jvm_args: config.jvm_args(),
                    loader: config.loader_type(),
                    java_major: None,
                },
            ) {
                Ok(()) => {
                    if let Err(err) = crate::config::verify_and_cleanup_startup_scripts(
                        server_dir,
                        &detected.startup_scripts,
                        &target,
                        eff_min,
                        config.memory_max_mb(),
                        config.jvm_args(),
                        "import",
                    ) {
                        crate::AppLogger::warn_with_detail(
                            "import",
                            "Unified start script verification failed; keeping original start script",
                            &err,
                        );
                        script_note = Some(format!("Kept original startup script: {err}"));
                    }
                }
                Err(err) => {
                    crate::AppLogger::warn_with_detail(
                        "import",
                        "Failed to write managed start_server.bat",
                        &err,
                    );
                    script_note = Some(format!("Failed to update startup script: {err}"));
                }
            }
        }

        let store = ServerRegistryStore::new(servers_root);
        store.set(&config)?;
        Ok(ImportServerResult {
            config,
            server_dir: server_dir.to_path_buf(),
            transfer_note: script_note,
        })
    }

    pub fn download_mrpack_files(
        manifest: &crate::servers::mrpack::MrpackManifest,
        dest_dir: &Path,
    ) -> CoreResult<usize> {
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        let stable_dest = SafeFileSystem::resolve_stable_directory(dest_dir, true)?;
        let entries: Vec<_> = manifest
            .files
            .iter()
            .filter(|f| !f.downloads.is_empty())
            .collect();
        if entries.is_empty() {
            return Ok(0);
        }

        const ALLOWED_HOSTS: &[&str] = &[
            "cdn.modrinth.com",
            "github.com",
            "objects.githubusercontent.com",
            "raw.githubusercontent.com",
            "gitlab.com",
            "edge.forgecdn.net",
            "mediafilez.forgecdn.net",
        ];

        const MAX_MRPACK_SINGLE_FILE_BYTES: u64 = 256 * 1024 * 1024;
        const MAX_MRPACK_TOTAL_BYTES: u64 = 4 * 1024 * 1024 * 1024;

        let next_idx = AtomicUsize::new(0);
        let downloaded = AtomicUsize::new(0);
        let total_bytes = std::sync::atomic::AtomicU64::new(0);
        let first_error: Mutex<Option<String>> = Mutex::new(None);
        let worker_count = entries.len().min(4);

        let record_err = |msg: String| {
            if let Ok(mut g) = first_error.lock()
                && g.is_none()
            {
                *g = Some(msg);
            }
        };

        std::thread::scope(|scope| {
            for _ in 0..worker_count {
                scope.spawn(|| {
                    let http = match crate::http::HttpDownloadClient::new(
                        "MinecraftServerManager/3.0",
                        Duration::from_secs(45),
                    ) {
                        Ok(client) => client,
                        Err(err) => {
                            record_err(format!("Failed to create MRPack download client: {err}"));
                            return;
                        }
                    };
                    loop {
                        let i = next_idx.fetch_add(1, Ordering::Relaxed);
                        if i >= entries.len() {
                            break;
                        }
                        let entry = entries[i];
                        match download_single_mrpack_entry(
                            &http,
                            entry,
                            manifest.loader_type,
                            &stable_dest,
                            ALLOWED_HOSTS,
                            &total_bytes,
                            MAX_MRPACK_SINGLE_FILE_BYTES,
                            MAX_MRPACK_TOTAL_BYTES,
                        ) {
                            Ok(true) => {
                                downloaded.fetch_add(1, Ordering::Relaxed);
                            }
                            Ok(false) => {
                                record_err(
                                    "Modpack cumulative download size exceeded safety limit (4 GiB); aborted"
                                        .to_owned(),
                                );
                                break;
                            }
                            Err(msg) => {
                                record_err(msg);
                            }
                        }
                    }
                });
            }
        });

        let ok_count = downloaded.load(Ordering::Relaxed);
        if ok_count < entries.len()
            && let Ok(g) = first_error.lock()
            && let Some(msg) = g.as_deref()
        {
            return Err(CoreError::http(format!(
                "Modpack resources incomplete ({ok_count}/{}): {msg}",
                entries.len()
            )));
        }
        Ok(ok_count)
    }
}

#[allow(clippy::too_many_arguments)]
fn download_single_mrpack_entry(
    http: &crate::http::HttpDownloadClient,
    entry: &crate::servers::mrpack::MrpackFileEntry,
    loader_type: msm_domain::LoaderKind,
    stable_dest: &Path,
    allowed_hosts: &[&str],
    total_bytes: &std::sync::atomic::AtomicU64,
    max_single_file_bytes: u64,
    max_total_bytes: u64,
) -> Result<bool, String> {
    use msm_core::{DownloadExpectation, HashAlgorithm, HttpPort};
    use std::sync::atomic::Ordering;

    let rel = SafeFileSystem::sanitize_relative_path(&entry.path, false)
        .map_err(|_| format!("Refused unsafe modpack path: {}", entry.path))?;
    if crate::servers::mrpack::is_protected_override_path(&entry.path, loader_type) {
        return Err(format!(
            "Refused to write protected modpack path: {}",
            entry.path
        ));
    }
    let target = stable_dest.join(rel);
    if let Some(parent) = target.parent() {
        SafeFileSystem::resolve_stable_directory(parent, true).map_err(|e| e.to_string())?;
    }
    if entry.file_size > max_single_file_bytes {
        return Err(format!(
            "Refused to download modpack file exceeding single-file limit (256 MiB): {} ({} bytes)",
            entry.path, entry.file_size
        ));
    }
    let initial_charge = entry.file_size;
    let reserved = total_bytes.fetch_add(initial_charge, Ordering::Relaxed);
    if reserved.saturating_add(initial_charge) > max_total_bytes
        || (initial_charge == 0 && reserved >= max_total_bytes)
    {
        if initial_charge > 0 {
            total_bytes.fetch_sub(initial_charge, Ordering::Relaxed);
        }
        return Ok(false);
    }
    let remaining = max_total_bytes.saturating_sub(reserved);
    let max_bytes = if initial_charge == 0 {
        max_single_file_bytes.min(remaining)
    } else {
        initial_charge
            .saturating_add(1024)
            .min(max_single_file_bytes)
            .min(remaining)
    };
    let mut last_err = String::new();
    for url in &entry.downloads {
        if !url.starts_with("https://") {
            continue;
        }
        match http.download_verified(
            url,
            &target,
            allowed_hosts,
            &DownloadExpectation {
                algorithm: HashAlgorithm::Sha512,
                expected_hex: entry.sha512.clone(),
                max_bytes,
            },
        ) {
            Ok(()) => {
                let actual_size = fs::metadata(&target)
                    .map(|m| m.len())
                    .unwrap_or(initial_charge);
                if actual_size > initial_charge {
                    let delta = actual_size - initial_charge;
                    let prev = total_bytes.fetch_add(delta, Ordering::Relaxed);
                    if prev.saturating_add(delta) > max_total_bytes {
                        SafeFileSystem::try_delete_file(&target);
                        total_bytes.fetch_sub(actual_size, Ordering::Relaxed);
                        return Ok(false);
                    }
                } else if initial_charge > actual_size {
                    total_bytes.fetch_sub(initial_charge - actual_size, Ordering::Relaxed);
                }
                return Ok(true);
            }
            Err(err) => {
                last_err = err.to_string();
            }
        }
    }
    if initial_charge > 0 {
        total_bytes.fetch_sub(initial_charge, Ordering::Relaxed);
    }
    crate::logging::AppLogger::warn(
        "mrpack",
        format!("Failed to download {}: {last_err}", entry.path),
    );
    Err(format!("Failed to download {}: {last_err}", entry.path))
}

fn unwrap_single_nested_dir(dir: &Path) -> PathBuf {
    let Ok(entries) = fs::read_dir(dir) else {
        return dir.to_path_buf();
    };
    let items: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    if items.len() == 1 && items[0].is_dir() {
        items[0].clone()
    } else {
        dir.to_path_buf()
    }
}

pub fn suggest_import_server_name(source_path: &Path, is_mrpack: bool) -> Option<String> {
    if is_mrpack
        && source_path.is_file()
        && let Ok(manifest) = MrpackPackageReader::inspect(source_path)
    {
        let trimmed = manifest.name.trim();
        if !trimmed.is_empty() {
            return Some(sanitize_suggested_name(trimmed));
        }
    }
    let raw = if source_path.is_dir() {
        source_path.file_name().and_then(|s| s.to_str())
    } else {
        source_path.file_stem().and_then(|s| s.to_str())
    }?;
    let cleaned = sanitize_suggested_name(raw);
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn sanitize_suggested_name(raw: &str) -> String {
    raw.trim()
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            other => other,
        })
        .collect::<String>()
        .trim_matches([' ', '.'])
        .to_owned()
}

fn map_progress(done: usize, total: usize, min_pct: i32, max_pct: i32, unknown_pct: i32) -> i32 {
    if total == 0 {
        return unknown_pct;
    }
    let ratio = (done.min(total) as f64) / (total as f64);
    (min_pct as f64 + ratio * ((max_pct - min_pct) as f64))
        .round()
        .clamp(min_pct as f64, max_pct as f64) as i32
}
