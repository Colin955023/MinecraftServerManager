//! 伺服器匯入工作流（支援資料夾、ZIP 自動剝離單層巢狀根目錄、.mrpack）。

use std::fs;
use std::path::{Path, PathBuf};

use msm_core::{CoreError, CoreResult, resolve_effective_min_memory_mb};
use msm_domain::{
    LoaderKind, MinecraftVersion, ServerConfig, ServerConfigParams, ServerDefaults, ServerName,
};

use crate::config::{ServerRegistryStore, StartScriptWriter};
use crate::fs::{SafeFileSystem, SafeZipArchive};
use crate::servers::inspector::ServerInspector;
use crate::servers::mrpack::MrpackPackageReader;

/// 匯入檔案處理模式（複製保留原檔，或遷移並於驗證成功後刪除原來源）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImportTransferMode {
    /// 複製模式：保留原始資料夾或壓縮檔。
    #[default]
    Copy,
    /// 遷移模式：完整匯入並驗證後刪除原始資料夾或壓縮檔。
    Move,
}

/// 匯入後結果。
#[derive(Debug, Clone)]
pub struct ImportServerResult {
    pub config: ServerConfig,
    pub server_dir: PathBuf,
    pub source_removed: bool,
    pub transfer_note: Option<String>,
}

/// 伺服器匯入工作流。
pub struct ServerImportWorkflow;

impl ServerImportWorkflow {
    /// 從既有資料夾匯入伺服器並寫入 servers.json（預設複製模式）。
    pub fn import_from_directory(
        servers_root: &Path,
        source_dir: &Path,
        name: ServerName,
        minecraft_version: Option<MinecraftVersion>,
        loader_override: Option<LoaderKind>,
    ) -> CoreResult<ImportServerResult> {
        Self::import_from_directory_with_mode(
            servers_root,
            source_dir,
            name,
            minecraft_version,
            loader_override,
            ImportTransferMode::Copy,
        )
    }

    /// 從既有資料夾匯入伺服器（支援複製或遷移模式；遷移模式將於驗證成功後移除原資料夾）。
    pub fn import_from_directory_with_mode(
        servers_root: &Path,
        source_dir: &Path,
        name: ServerName,
        minecraft_version: Option<MinecraftVersion>,
        loader_override: Option<LoaderKind>,
        transfer_mode: ImportTransferMode,
    ) -> CoreResult<ImportServerResult> {
        let stable_root = SafeFileSystem::resolve_stable_directory(servers_root, true)?;
        let stable_source = SafeFileSystem::resolve_stable_directory(source_dir, false)?;
        let dest_dir = stable_root.join(name.as_str());
        if dest_dir.exists() {
            return Err(CoreError::validation(format!(
                "伺服器目錄已存在：{}",
                dest_dir.display()
            )));
        }
        if transfer_mode == ImportTransferMode::Move
            && (stable_root.starts_with(&stable_source) || dest_dir.starts_with(&stable_source))
        {
            return Err(CoreError::validation(
                "遷移模式拒絕刪除包含目標伺服器根目錄的上層資料夾",
            ));
        }
        SafeFileSystem::resolve_stable_directory(&dest_dir, true)?;
        SafeFileSystem::copy_tree_bounded(&stable_source, &dest_dir, 100_000, 64)?;

        let mut result = Self::finalize_imported_dir(
            &stable_root,
            &dest_dir,
            name,
            minecraft_version,
            loader_override,
            String::new(),
        )?;
        if transfer_mode == ImportTransferMode::Move {
            let (removed, note) =
                Self::remove_source_after_move(&stable_source, &dest_dir, &stable_root);
            result.source_removed = removed;
            result.transfer_note = note;
        }
        Ok(result)
    }

    /// 從 ZIP 匯入伺服器（預設複製模式；若壓縮檔最外層僅有單一資料夾則自動剝離該層）。
    pub fn import_from_zip(
        servers_root: &Path,
        zip_path: &Path,
        name: ServerName,
        minecraft_version: Option<MinecraftVersion>,
        loader_override: Option<LoaderKind>,
    ) -> CoreResult<ImportServerResult> {
        Self::import_from_zip_with_mode(
            servers_root,
            zip_path,
            name,
            minecraft_version,
            loader_override,
            ImportTransferMode::Copy,
        )
    }

    /// 從 ZIP 匯入伺服器（支援複製或遷移模式；遷移模式將於驗證成功後移除原 ZIP 檔）。
    pub fn import_from_zip_with_mode(
        servers_root: &Path,
        zip_path: &Path,
        name: ServerName,
        minecraft_version: Option<MinecraftVersion>,
        loader_override: Option<LoaderKind>,
        transfer_mode: ImportTransferMode,
    ) -> CoreResult<ImportServerResult> {
        let stable_root = SafeFileSystem::resolve_stable_directory(servers_root, true)?;
        let dest_dir = stable_root.join(name.as_str());
        if dest_dir.exists() {
            return Err(CoreError::validation(format!(
                "伺服器目錄已存在：{}",
                dest_dir.display()
            )));
        }

        let staging = stable_root.join(format!(
            "{}import-{}",
            ServerDefaults::INTERNAL_PREFIX,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let res = (|| -> CoreResult<ImportServerResult> {
            SafeZipArchive::extract_to_directory(zip_path, &staging)?;
            let effective_root = unwrap_single_nested_dir(&staging);
            if fs::rename(&effective_root, &dest_dir).is_err() {
                SafeFileSystem::resolve_stable_directory(&dest_dir, true)?;
                SafeFileSystem::copy_tree_bounded(&effective_root, &dest_dir, 100_000, 64)?;
            }
            let mut imported = Self::finalize_imported_dir(
                &stable_root,
                &dest_dir,
                name,
                minecraft_version,
                loader_override,
                String::new(),
            )?;
            if transfer_mode == ImportTransferMode::Move {
                let (removed, note) =
                    Self::remove_source_after_move(zip_path, &dest_dir, &stable_root);
                imported.source_removed = removed;
                imported.transfer_note = note;
            }
            Ok(imported)
        })();
        let _ = fs::remove_dir_all(&staging);
        res
    }

    /// 遷移模式成功匯入後安全移除原始來源（資料夾或壓縮檔），避免刪除目標目錄或根目錄。
    pub fn remove_source_after_move(
        source_path: &Path,
        dest_dir: &Path,
        servers_root: &Path,
    ) -> (bool, Option<String>) {
        if msm_win32::fs_handle::is_reparse_point(source_path).unwrap_or(true) {
            return (
                false,
                Some("安全保護：拒絕移除符號連結或無法確認的原來源".to_owned()),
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
                Some("安全保護：已保留原來源，避免刪除伺服器目標目錄".to_owned()),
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
                    format!("遷移模式已安全移除原來源：{}", source_path.display()),
                );
                (true, Some("已於遷移後移除原來源檔案".to_owned()))
            }
            Err(err) => {
                crate::logging::AppLogger::warn(
                    "import",
                    format!(
                        "伺服器已匯入完成，但無法移除原來源 ({})：{err}",
                        source_path.display()
                    ),
                );
                (
                    false,
                    Some(format!(
                        "伺服器已匯入，但原來源刪除失敗（可能正被佔用）：{err}"
                    )),
                )
            }
        }
    }

    /// 從 .mrpack 建立伺服器目錄並提取 overrides/（待下載檔案清單回傳給上層執行驗證下載）。
    pub fn prepare_from_mrpack(
        servers_root: &Path,
        mrpack_path: &Path,
        name: ServerName,
    ) -> CoreResult<(ImportServerResult, crate::servers::mrpack::MrpackManifest)> {
        let manifest = MrpackPackageReader::inspect(mrpack_path)?;
        let stable_root = SafeFileSystem::resolve_stable_directory(servers_root, true)?;
        if ServerRegistryStore::new(&stable_root)
            .find_by_str(name.as_str())?
            .is_some()
        {
            return Err(CoreError::validation(format!(
                "伺服器名稱已存在：{}，請改用其他名稱以避免覆寫既有設定",
                name.as_str()
            )));
        }
        let dest_dir = stable_root.join(name.as_str());
        if dest_dir.exists() {
            return Err(CoreError::validation(format!(
                "伺服器目錄已存在：{}",
                dest_dir.display()
            )));
        }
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
                        format!("MRPack 準備失敗後清理清單登記失敗：{rerr}"),
                    );
                }
                if dest_dir.is_dir()
                    && let Err(rerr) = fs::remove_dir_all(&dest_dir)
                {
                    crate::logging::AppLogger::warn(
                        "import",
                        format!(
                            "MRPack 準備失敗後清理目錄失敗 ({})：{rerr}",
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
                .unwrap_or_else(|| MinecraftVersion::parse("1.21.4").expect("預設版本合法")),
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
            jvm_args: Vec::new(),
            backup_path: String::new(),
            java_path: String::new(),
            backup_interval_hours: 0,
        })?;

        if let Some(target) = detected.launch_target {
            let eff_min =
                resolve_effective_min_memory_mb(config.memory_min_mb(), config.memory_max_mb());
            let start_bat = server_dir.join("start_server.bat");
            if start_bat.is_file()
                && let Err(err) = fs::copy(&start_bat, server_dir.join("start_server.bat.bak"))
            {
                crate::AppLogger::warn("import", format!("備份舊 start_server.bat 失敗：{err}"));
            }
            if let Err(err) = StartScriptWriter::write_start_bat(
                server_dir,
                &crate::config::StartScriptParams {
                    launch_target: &target,
                    memory_max_mb: config.memory_max_mb(),
                    memory_min_mb: eff_min,
                    java_path: ServerDefaults::DEFAULT_JAVA_COMMAND,
                    jvm_args: &[],
                    loader: config.loader_type(),
                    java_major: None,
                },
            ) {
                crate::AppLogger::warn("import", format!("寫入 start_server.bat 失敗：{err}"));
            }
            cleanup_redundant_startup_scripts(server_dir);
        }

        let store = ServerRegistryStore::new(servers_root);
        store.set(&config)?;
        Ok(ImportServerResult {
            config,
            server_dir: server_dir.to_path_buf(),
            source_removed: false,
            transfer_note: None,
        })
    }

    /// 以 4 執行緒平行下載並驗證 .mrpack 的 files[]（略過不安全或無 HTTPS 來源）。
    pub fn download_mrpack_files(
        manifest: &crate::servers::mrpack::MrpackManifest,
        dest_dir: &Path,
    ) -> CoreResult<usize> {
        use msm_core::{DownloadExpectation, HashAlgorithm, HttpPort};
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

        std::thread::scope(|scope| {
            for _ in 0..worker_count {
                scope.spawn(|| {
                    let http = match crate::http::HttpDownloadClient::new(
                        "MinecraftServerManager/3.0",
                        Duration::from_secs(45),
                    ) {
                        Ok(client) => client,
                        Err(err) => {
                            if let Ok(mut g) = first_error.lock()
                                && g.is_none()
                            {
                                *g = Some(format!("建立 MRPack 下載用戶端失敗：{err}"));
                            }
                            return;
                        }
                    };
                    loop {
                        let i = next_idx.fetch_add(1, Ordering::Relaxed);
                        if i >= entries.len() {
                            break;
                        }
                        let entry = entries[i];
                        let Ok(rel) = SafeFileSystem::sanitize_relative_path(&entry.path, false)
                        else {
                            if let Ok(mut g) = first_error.lock()
                                && g.is_none()
                            {
                                *g = Some(format!("拒絕不安全的模組包路徑：{}", entry.path));
                            }
                            continue;
                        };
                        let target = stable_dest.join(rel);
                        if let Some(parent) = target.parent()
                            && let Err(err) = SafeFileSystem::resolve_stable_directory(parent, true)
                        {
                            if let Ok(mut g) = first_error.lock()
                                && g.is_none()
                            {
                                *g = Some(err.to_string());
                            }
                            continue;
                        }

                        if entry.file_size > MAX_MRPACK_SINGLE_FILE_BYTES {
                            if let Ok(mut g) = first_error.lock()
                                && g.is_none()
                            {
                                *g = Some(format!(
                                    "拒絕下載超過單檔上限 (256 MiB) 的模組包檔案：{}（{} bytes）",
                                    entry.path, entry.file_size
                                ));
                            }
                            continue;
                        }
                        let reserved = total_bytes.fetch_add(entry.file_size, Ordering::Relaxed);
                        if reserved.saturating_add(entry.file_size) > MAX_MRPACK_TOTAL_BYTES {
                            total_bytes.fetch_sub(entry.file_size, Ordering::Relaxed);
                            if let Ok(mut g) = first_error.lock()
                                && g.is_none()
                            {
                                *g = Some(
                                    "模組包累積下載大小超過安全上限 (4 GiB)，已中止下載".to_owned(),
                                );
                            }
                            break;
                        }
                        let max_bytes = entry
                            .file_size
                            .saturating_add(1024)
                            .min(MAX_MRPACK_SINGLE_FILE_BYTES);
                        let mut ok = false;
                        let mut last_err = String::new();
                        for url in &entry.downloads {
                            if !url.starts_with("https://") {
                                continue;
                            }
                            let res = http.download_verified(
                                url,
                                &target,
                                ALLOWED_HOSTS,
                                &DownloadExpectation {
                                    algorithm: HashAlgorithm::Sha512,
                                    expected_hex: entry.sha512.clone(),
                                    max_bytes,
                                },
                            );
                            match res {
                                Ok(()) => {
                                    ok = true;
                                    downloaded.fetch_add(1, Ordering::Relaxed);
                                    break;
                                }
                                Err(err) => {
                                    last_err = err.to_string();
                                }
                            }
                        }
                        if !ok {
                            crate::logging::AppLogger::warn(
                                "mrpack",
                                format!("下載 {} 失敗：{last_err}", entry.path),
                            );
                            if let Ok(mut g) = first_error.lock()
                                && g.is_none()
                            {
                                *g = Some(format!("下載 {} 失敗：{last_err}", entry.path));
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
                "模組包資源未完整下載（{ok_count}/{}）：{msg}",
                entries.len()
            )));
        }
        Ok(ok_count)
    }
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

/// 從匯入來源路徑推導預設伺服器名稱（資料夾名稱、壓縮檔去副檔名，或 .mrpack 模組包名稱）。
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

/// 刪除匯入伺服器頂層的重複舊啟動腳本。
/// 僅保留受管的 `start_server.bat` 與 `start_server.bat.bak`。
fn cleanup_redundant_startup_scripts(server_dir: &Path) {
    const KNOWN_STEMS: &[&str] = &[
        "start",
        "run",
        "server",
        "launch",
        "startserver",
        "serverstart",
        "minecraft_server",
        "play",
    ];
    const EXTS: &[&str] = &["bat", "cmd", "ps1", "sh"];

    let Ok(entries) = fs::read_dir(server_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if file_name.eq_ignore_ascii_case("start_server.bat")
            || file_name.eq_ignore_ascii_case("start_server.bat.bak")
        {
            continue;
        }
        let ext_ok = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)));
        let stem_ok = path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| KNOWN_STEMS.iter().any(|x| s.eq_ignore_ascii_case(x)));
        if ext_ok && stem_ok {
            let _ = fs::remove_file(&path);
        }
    }
}
