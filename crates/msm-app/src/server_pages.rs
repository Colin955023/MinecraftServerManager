use msm_infra::logging::AppLogger;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use msm_core::JavaDetectorPort;
use msm_core::{
    CoreError, CoreResult, JvmOptionPolicy, ServerRegistryPort, resolve_effective_min_memory_mb,
};
use msm_domain::{
    LoaderKind, MinecraftVersion, ServerConfig, ServerConfigParams, ServerDefaults, ServerName,
};
use msm_infra::java::JavaRuntimeDetector;
use msm_infra::loaders::{
    CreateServerRequest, CreateServerResult, LoaderCatalogClient, LoaderInstallerService,
    MinecraftJavaRequirementService, ServerCreationWorkflow, ServerIntegrityService,
    detect_launch_target,
};
use msm_infra::servers::{
    ImportTransferMode, RealUpgradeHooks, ServerBackupService, ServerImportWorkflow,
    ServerInspector, ServerScanReport, ServerUpgradeWorkflow, ServersRootRelocator, UpgradeOutcome,
};
use msm_infra::{SafeFileSystem, SafeScriptValidator, ServerRegistryStore, StartScriptWriter};

pub use crate::server_pages_backup::{
    BackupListEntry, create_backup_with_mode, create_backup_with_note,
    create_config_backup_with_note, delete_server_backup, delete_server_backups_for,
    get_server_backup_files_if_any, list_server_backup_entries, require_configured_backup_dir,
    restore_server_backup, save_server_backup_path,
};
pub use crate::server_pages_init::{
    InitBootEvent, InitialBootVerification, create_server_online_and_verify_with_events,
    finalize_imported_server_init_with_events, format_init_failure_tail,
    has_active_init_verification, has_exact_java_runtime, verify_server_initial_boot_with_events,
};
pub use crate::server_pages_properties::{
    AdvancedPropertyEntry, ServerPropertiesForm, apply_advanced_property_entries_to_raw,
    build_advanced_property_entries, load_properties_text, save_properties_text,
};

pub const CREATABLE_LOADERS: [LoaderKind; 5] = [
    LoaderKind::Paper,
    LoaderKind::Fabric,
    LoaderKind::Quilt,
    LoaderKind::Forge,
    LoaderKind::NeoForge,
];

#[derive(Debug, Clone)]
pub struct CreateServerFormInput {
    pub name: String,
    pub minecraft_version: String,
    pub loader_index: i32,
    pub loader_version: String,
    pub memory_max_mb_text: String,
    pub memory_min_mb_text: String,
    pub jvm_args_text: String,
    pub java_path: String,
    pub backup_path: String,
    pub accept_eula: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportSourceKind {
    Directory,
    Zip,
    Mrpack,
}

impl ImportSourceKind {
    pub const fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Zip,
            2 => Self::Mrpack,
            _ => Self::Directory,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ImportServerFormInput {
    pub source_kind: ImportSourceKind,
    pub source_path: String,
    pub name: String,
    pub minecraft_version: String,
    pub loader_override_index: i32,
    pub transfer_mode: ImportTransferMode,
}

#[derive(Debug, Clone)]
pub struct ImportServerOutcome {
    pub server_name: String,
    pub server_dir: PathBuf,
    pub loader_display: String,
    pub minecraft_version: String,
    pub pending_mrpack_files: usize,
    pub transfer_note: Option<String>,
    pub init_verified_ready: Option<bool>,
    pub is_mrpack: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSummaryRow {
    pub name: String,
    pub loader_display: String,
    pub minecraft_version: String,
    pub loader_version: String,
    pub memory_max_mb: u32,
    pub memory_min_mb: Option<u32>,
    pub memory_label: String,
    pub path: String,
    pub backup_path: String,
    pub java_path: String,
    pub jvm_args_joined: String,
    pub is_running: bool,
    pub integrity_ok: bool,
    pub integrity_summary: String,
    pub java_ready: bool,
    pub java_status_label: String,
    pub backup_interval_hours: u32,
    pub required_java_major: Option<u32>,
    pub has_exact_64bit_java: bool,
    pub size_label: String,
}

pub fn import_server_with_progress<F>(
    servers_root: &Path,
    input: &ImportServerFormInput,
    on_progress: F,
) -> CoreResult<ImportServerOutcome>
where
    F: Fn(i32, &str),
{
    let lang = crate::i18n::active_language();
    let source_raw = input.source_path.trim();
    if source_raw.is_empty() {
        return Err(CoreError::validation(
            lang.tr("請先輸入匯入來源路徑", "Please enter an import source path"),
        ));
    }
    let source_path = PathBuf::from(source_raw);
    let name = ServerName::parse(input.name.trim()).map_err(|e| {
        let detail = crate::i18n::format_domain_error(&e, lang);
        CoreError::validation(if lang.is_english() {
            format!("Invalid server name: {detail}")
        } else {
            format!("伺服器名稱無效：{detail}")
        })
    })?;

    let loader_override = match input.loader_override_index {
        0 => None,
        idx => Some(loader_from_index(idx - 1)?),
    };

    match input.source_kind {
        ImportSourceKind::Mrpack => {
            on_progress(
                10,
                lang.tr(
                    "正在讀取並解壓縮 .mrpack 模組包...",
                    "Reading and extracting .mrpack modpack...",
                ),
            );
            let (imported, manifest) =
                ServerImportWorkflow::prepare_from_mrpack(servers_root, &source_path, &name)?;
            on_progress(
                100,
                lang.tr("模組包準備完成", "Modpack preparation complete"),
            );
            Ok(ImportServerOutcome {
                server_name: imported.config.name().as_str().to_owned(),
                server_dir: imported.server_dir,
                loader_display: imported
                    .config
                    .loader_type()
                    .descriptor()
                    .display_name
                    .to_owned(),
                minecraft_version: imported.config.minecraft_version().as_str().to_owned(),
                pending_mrpack_files: manifest.files.len(),
                transfer_note: imported.transfer_note,
                init_verified_ready: None,
                is_mrpack: true,
            })
        }
        ImportSourceKind::Directory | ImportSourceKind::Zip => {
            let trimmed_mc = input.minecraft_version.trim();
            let mc_ver = if trimmed_mc.is_empty() {
                None
            } else {
                Some(MinecraftVersion::parse(trimmed_mc).map_err(|e| {
                    let detail = crate::i18n::format_domain_error(&e, lang);
                    CoreError::validation(if lang.is_english() {
                        format!("Invalid Minecraft version: {detail}")
                    } else {
                        format!("Minecraft 版本無效：{detail}")
                    })
                })?)
            };
            let imported = match input.source_kind {
                ImportSourceKind::Directory => {
                    ServerImportWorkflow::import_from_directory_with_progress(
                        servers_root,
                        &source_path,
                        name,
                        mc_ver,
                        loader_override,
                        input.transfer_mode,
                        on_progress,
                    )?
                }
                ImportSourceKind::Zip => ServerImportWorkflow::import_from_zip_with_progress(
                    servers_root,
                    &source_path,
                    name,
                    mc_ver,
                    loader_override,
                    input.transfer_mode,
                    on_progress,
                )?,
                ImportSourceKind::Mrpack => unreachable!(),
            };
            Ok(ImportServerOutcome {
                server_name: imported.config.name().as_str().to_owned(),
                server_dir: imported.server_dir,
                loader_display: imported
                    .config
                    .loader_type()
                    .descriptor()
                    .display_name
                    .to_owned(),
                minecraft_version: imported.config.minecraft_version().as_str().to_owned(),
                pending_mrpack_files: 0,
                transfer_note: imported.transfer_note,
                init_verified_ready: None,
                is_mrpack: false,
            })
        }
    }
}

static CACHED_RUNNING_NAMES: std::sync::OnceLock<std::sync::Mutex<BTreeSet<String>>> =
    std::sync::OnceLock::new();

pub fn set_cached_running_names(names: BTreeSet<String>) {
    let lock = CACHED_RUNNING_NAMES.get_or_init(|| std::sync::Mutex::new(BTreeSet::new()));
    if let Ok(mut guard) = lock.lock() {
        *guard = names;
    }
}

pub fn list_servers_with_size_cache(
    user_data_dir: &Path,
    servers_root: &Path,
    size_cache: &HashMap<String, String>,
) -> CoreResult<Vec<ServerSummaryRow>> {
    let store = ServerRegistryStore::new(servers_root);
    let configs = store.get_all()?;

    let running_names: BTreeSet<String> = CACHED_RUNNING_NAMES
        .get()
        .and_then(|lock| lock.lock().ok().map(|g| g.clone()))
        .unwrap_or_default();

    let cache_dir = user_data_dir.join("Cache").join("versions");
    let cached_javas = JavaRuntimeDetector::with_system_defaults(cache_dir).load_cached_only();
    let java_cache_ready = cached_javas.is_some();
    let detected_javas = cached_javas.unwrap_or_default();

    let lang = crate::i18n::active_language();
    let is_en = lang.is_english();
    let rows = configs
        .into_iter()
        .map(|cfg| {
            let server_dir = Path::new(cfg.path());
            let report = ServerIntegrityService::inspect(server_dir, cfg.loader_type());
            let integrity_summary = if report.is_valid {
                if report.warnings.is_empty() {
                    lang.tr("結構完整", "Intact").to_owned()
                } else if is_en {
                    format!("Intact (Note: {})", report.warnings.join(", "))
                } else {
                    format!("結構完整（提醒：{}）", report.warnings.join("、"))
                }
            } else if let Some(first) = report.missing_items.first() {
                first.clone()
            } else {
                lang.tr("結構異常", "Incomplete").to_owned()
            };
            let required_java = resolve_required_java_major_cached_only(
                user_data_dir,
                cfg.minecraft_version().as_str(),
            );
            let has_exact_64bit_java = required_java.is_some_and(|req| {
                detected_javas.iter().any(|rt| {
                    rt.major_version == req && rt.is_64_bit && Path::new(&rt.path).is_file()
                })
            });
            let custom_java = cfg.java_path().trim();
            let (java_ready, java_status_label) = evaluate_java_status(
                custom_java,
                required_java,
                java_cache_ready,
                &detected_javas,
            );
            let min_mb = cfg.effective_min_memory_mb();
            let memory_label = format!("{min_mb} / {} MB", cfg.memory_max_mb());
            let name_str = cfg.name().as_str().to_owned();
            let is_running = running_names.contains(&name_str.to_ascii_lowercase());

            ServerSummaryRow {
                name: name_str,
                loader_display: cfg.loader_type().descriptor().display_name.to_owned(),
                minecraft_version: cfg.minecraft_version().as_str().to_owned(),
                loader_version: cfg.loader_version().to_owned(),
                memory_max_mb: cfg.memory_max_mb(),
                memory_min_mb: cfg.memory_min_mb(),
                memory_label,
                path: cfg.path().to_owned(),
                backup_path: cfg.backup_path().to_owned(),
                java_path: cfg.java_path().to_owned(),
                jvm_args_joined: cfg.jvm_args().join(" "),
                is_running,
                integrity_ok: report.is_valid,
                integrity_summary,
                java_ready,
                java_status_label,
                backup_interval_hours: cfg.backup_interval_hours(),
                required_java_major: required_java,
                has_exact_64bit_java,
                size_label: size_cache
                    .get(&cfg.path().to_ascii_lowercase())
                    .cloned()
                    .unwrap_or_else(|| lang.tr("計算中...", "Calculating...").to_owned()),
            }
        })
        .collect();

    Ok(rows)
}

pub struct UpdateServerSettingsInput<'a> {
    pub servers_root: &'a Path,
    pub user_data_dir: &'a Path,
    pub server_name: &'a str,
    pub memory_max_text: &'a str,
    pub memory_min_text: &'a str,
    pub jvm_args_text: &'a str,
    pub backup_path: &'a str,
    pub java_path: &'a str,
}

pub fn update_server_settings(input: &UpdateServerSettingsInput<'_>) -> CoreResult<ServerConfig> {
    let UpdateServerSettingsInput {
        servers_root,
        user_data_dir,
        server_name,
        memory_max_text,
        memory_min_text,
        jvm_args_text,
        backup_path,
        java_path,
    } = *input;
    let store = ServerRegistryStore::new(servers_root);
    let existing = require_server_config(&store, server_name)?;

    let (memory_max_mb, memory_min_mb) = parse_memory_pair(memory_max_text, memory_min_text)?;
    validate_memory_against_system(memory_max_mb, memory_min_mb)?;
    let jvm_args = JvmOptionPolicy::normalize_jvm_args(jvm_args_text);
    SafeScriptValidator::validate_jvm_args(&jvm_args)?;

    let trimmed_java = java_path.trim().to_owned();
    let trimmed_backup = backup_path.trim().to_owned();
    if !trimmed_backup.is_empty() {
        ServerBackupService::new(servers_root).validate_strict_backup_dir(
            Path::new(existing.path()),
            Path::new(&trimmed_backup),
            user_data_dir,
        )?;
    }

    let updated = ServerConfig::new(ServerConfigParams {
        name: existing.name().clone(),
        minecraft_version: existing.minecraft_version().clone(),
        loader_type: existing.loader_type(),
        loader_version: existing.loader_version().to_owned(),
        memory_max_mb,
        memory_min_mb,
        path: existing.path().to_owned(),
        jvm_args,
        backup_path: trimmed_backup,
        java_path: trimmed_java,
        backup_interval_hours: existing.backup_interval_hours(),
    })?;

    store.set(&updated)?;

    let server_dir = Path::new(updated.path());
    if server_dir.is_dir() {
        let _ = write_managed_start_scripts(server_dir, user_data_dir, &updated)?;
    }

    Ok(updated)
}

pub fn rebuild_server_start_scripts(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
) -> CoreResult<String> {
    let store = ServerRegistryStore::new(servers_root);
    let cfg = require_server_config(&store, server_name)?;
    let server_dir = Path::new(cfg.path());
    let lang = crate::i18n::active_language();
    if !server_dir.is_dir() {
        return Err(CoreError::validation(
            lang.tr("伺服器資料夾不存在", "Server directory does not exist"),
        ));
    }
    write_managed_start_scripts(server_dir, user_data_dir, &cfg)?.ok_or_else(|| {
        let loader_name = cfg.loader_type().descriptor().display_name;
        let msg = if lang.is_english() {
            format!(
                "Cannot rebuild start_server.bat: core launch file or arguments file not found for {loader_name}"
            )
        } else {
            format!("找不到 {loader_name} 的核心啟動檔或引數檔，無法重建 start_server.bat")
        };
        CoreError::validation(msg)
    })
}

pub fn set_server_eula_accepted(
    servers_root: &Path,
    server_name: &str,
    accepted: bool,
) -> CoreResult<()> {
    let store = ServerRegistryStore::new(servers_root);
    let cfg = require_server_config(&store, server_name)?;
    msm_infra::loaders::set_eula_accepted(Path::new(cfg.path()), accepted)
}

fn write_managed_start_scripts(
    server_dir: &Path,
    user_data_dir: &Path,
    cfg: &ServerConfig,
) -> CoreResult<Option<String>> {
    let memory_max_mb = cfg.memory_max_mb();
    let memory_min_mb = cfg.memory_min_mb();
    let eff_min = resolve_effective_min_memory_mb(memory_min_mb, memory_max_mb);
    let target_opt = detect_launch_target(server_dir, cfg.loader_type());
    let uses_win_args = target_opt
        .as_deref()
        .is_some_and(|t| t.to_ascii_lowercase().contains("win_args.txt"));
    if (cfg.loader_type().descriptor().uses_user_jvm_args_file
        && (uses_win_args || target_opt.is_none()))
        && let Err(err) = StartScriptWriter::write_user_jvm_args(
            server_dir,
            memory_max_mb,
            memory_min_mb,
            cfg.jvm_args(),
            cfg.loader_type(),
            None,
        )
    {
        msm_infra::AppLogger::warn(
            "server_pages",
            format!("Failed to write user_jvm_args.txt: {err}"),
        );
    }
    let Some(target) = target_opt else {
        return Ok(None);
    };
    let trimmed_java = cfg.java_path().trim();
    let detected_java = if trimmed_java.is_empty() {
        match auto_detect_java_for_mc_with_network(
            user_data_dir,
            cfg.minecraft_version().as_str(),
            false,
        ) {
            Ok((path, _)) => Some(path),
            Err(err) => {
                log_missing_java_once(
                    cfg.name().as_str(),
                    cfg.minecraft_version().as_str(),
                    &err.to_string(),
                );
                None
            }
        }
    } else {
        None
    };
    let java_cmd = if !trimmed_java.is_empty() {
        trimmed_java
    } else if let Some(ref abs_path) = detected_java {
        abs_path.as_str()
    } else {
        ServerDefaults::DEFAULT_JAVA_COMMAND
    };
    StartScriptWriter::write_start_bat(
        server_dir,
        &msm_infra::config::StartScriptParams {
            launch_target: &target,
            memory_max_mb,
            memory_min_mb: eff_min,
            java_path: java_cmd,
            jvm_args: cfg.jvm_args(),
            loader: cfg.loader_type(),
            java_major: None,
        },
    )?;
    Ok(Some(target))
}

pub fn delete_server(servers_root: &Path, server_name: &str, delete_files: bool) -> CoreResult<()> {
    let store = ServerRegistryStore::new(servers_root);
    let existing = require_server_config(&store, server_name)?;

    if delete_files {
        let stable_root = SafeFileSystem::resolve_stable_directory(servers_root, true)?;
        let candidate = PathBuf::from(existing.path());
        if candidate.exists() {
            let stable_target = SafeFileSystem::resolve_stable_directory(&candidate, false)?;
            SafeFileSystem::remove_dir_under_root(&stable_root, &stable_target)?;
        }
    }

    store.remove_by_name(existing.name().as_str())
}

fn log_missing_java_once(server_name: &str, mc_version: &str, detail: &str) {
    static WARNED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    let key = format!("{}|{mc_version}", server_name.to_ascii_lowercase());
    let set = WARNED.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
    if let Ok(mut guard) = set.lock()
        && !guard.insert(key)
    {
        return;
    }
    msm_infra::AppLogger::warn(
        "server_pages",
        format!(
            "No compatible Java found while updating startup script; keeping default command: {detail}"
        ),
    );
}

pub(crate) fn cleanup_legacy_startup_scripts(
    server_dir: &Path,
    expected_target: &str,
    expected_min_mb: u32,
    expected_max_mb: u32,
    expected_jvm_args: &[String],
    log_tag: &str,
) {
    let extracted =
        msm_infra::config::analyze_server_startup_scripts(server_dir, Some(expected_target));
    if extracted.matched_scripts.is_empty() {
        return;
    }
    if let Err(err) = msm_infra::config::verify_and_cleanup_startup_scripts(
        server_dir,
        &extracted.matched_scripts,
        expected_target,
        expected_min_mb,
        expected_max_mb,
        expected_jvm_args,
        log_tag,
    ) {
        msm_infra::AppLogger::warn_with_detail(
            log_tag,
            "Unified startup script verification failed; keeping legacy startup scripts",
            &err,
        );
    }
}

pub fn relocate_servers_root(
    user_data_dir: &Path,
    old_root: &Path,
    new_root: &Path,
) -> CoreResult<usize> {
    ServersRootRelocator::relocate(user_data_dir, old_root, new_root)
}

pub fn loader_from_index(index: i32) -> CoreResult<LoaderKind> {
    let idx = usize::try_from(index)
        .ok()
        .filter(|&i| i < CREATABLE_LOADERS.len())
        .ok_or_else(|| {
            let msg = if crate::i18n::is_english_active() {
                format!("Unsupported loader index: {index}")
            } else {
                format!("不支援的載入器索引：{index}")
            };
            CoreError::validation(msg)
        })?;
    Ok(CREATABLE_LOADERS[idx])
}

pub fn suggested_max_memory_mb(sys_total_mb: u64) -> u32 {
    (((sys_total_mb / 2).max(1024) / 256) * 256) as u32
}

pub fn validate_memory_against_system(max_mb: u32, min_mb: Option<u32>) -> CoreResult<()> {
    let is_en = crate::i18n::is_english_active();
    if let Some(min) = min_mb
        && min > max_mb
    {
        let msg = if is_en {
            format!("Minimum memory ({min} MB) cannot exceed maximum memory ({max_mb} MB)")
        } else {
            format!("最小記憶體 ({min} MB) 不可大於最大記憶體 ({max_mb} MB)")
        };
        return Err(CoreError::validation(msg));
    }
    let sys_total_mb = msm_win32::process_safety::query_system_total_memory_mb();
    if sys_total_mb > 0 && u64::from(max_mb) > sys_total_mb {
        let suggested = suggested_max_memory_mb(sys_total_mb);
        let msg = if is_en {
            format!(
                "Maximum memory ({max_mb} MB) exceeds total system RAM ({sys_total_mb} MB). Reserve at least 2-4 GB for Windows (recommended: ~{suggested} MB)."
            )
        } else {
            format!(
                "最大記憶體 ({max_mb} MB) 超過系統實體總記憶體 ({sys_total_mb} MB)。請至少保留 2–4 GB 給 Windows（建議約 {suggested} MB）"
            )
        };
        return Err(CoreError::validation(msg));
    }
    Ok(())
}

pub fn parse_memory_pair(max_text: &str, min_text: &str) -> CoreResult<(u32, Option<u32>)> {
    let lang = crate::i18n::active_language();
    let max_mb: u32 = max_text.trim().parse().map_err(|_| {
        CoreError::validation(lang.tr(
            "最大記憶體必須為正整數（單位 MB）",
            "Maximum memory must be a positive integer (in MB)",
        ))
    })?;
    if max_mb == 0 {
        return Err(CoreError::validation(lang.tr(
            "最大記憶體必須大於 0 MB",
            "Maximum memory must be greater than 0 MB",
        )));
    }

    let min_trimmed = min_text.trim();
    let min_mb = if min_trimmed.is_empty() {
        None
    } else {
        let val: u32 = min_trimmed.parse().map_err(|_| {
            CoreError::validation(lang.tr(
                "最小記憶體必須為正整數（單位 MB）",
                "Minimum memory must be a positive integer (in MB)",
            ))
        })?;
        if val == 0 {
            return Err(CoreError::validation(lang.tr(
                "最小記憶體必須大於 0 MB",
                "Minimum memory must be greater than 0 MB",
            )));
        }
        if val > max_mb {
            return Err(CoreError::validation(lang.tr(
                "最小記憶體不可大於最大記憶體",
                "Minimum memory cannot exceed maximum memory",
            )));
        }
        Some(val)
    };

    Ok((max_mb, min_mb))
}

pub(crate) fn require_server_config(
    store: &ServerRegistryStore,
    name: &str,
) -> CoreResult<ServerConfig> {
    let lang = crate::i18n::active_language();
    let target = name.trim();
    if target.is_empty() {
        return Err(CoreError::validation(
            lang.tr("尚未選取伺服器", "No server selected"),
        ));
    }
    store.find_by_str(target)?.ok_or_else(|| {
        let msg = if lang.is_english() {
            format!("Server not found: {target}")
        } else {
            format!("找不到伺服器：{target}")
        };
        CoreError::validation(msg)
    })
}

pub fn default_server_name_for(loader_index: i32, mc_version: &str) -> String {
    let loader_name = loader_from_index(loader_index)
        .map(|l| l.descriptor().display_name)
        .unwrap_or("Paper");
    let mc = mc_version.trim();
    if mc.is_empty() {
        loader_name.to_owned()
    } else {
        format!("{loader_name}-{mc}")
    }
}

pub fn versions_cache_dir(user_data_dir: &Path) -> PathBuf {
    user_data_dir.join("Cache").join("versions")
}

pub fn try_read_cached_mc_versions(user_data_dir: &Path, loader_index: i32) -> Option<Vec<String>> {
    let loader = loader_from_index(loader_index).ok()?;
    let cache_dir = versions_cache_dir(user_data_dir);
    msm_infra::loaders::read_mc_versions_cache(&cache_dir, loader, false)
        .map(|items| items.into_iter().map(|v| v.version).collect())
}

pub fn try_read_cached_loader_versions(
    user_data_dir: &Path,
    loader_index: i32,
    mc_version: &str,
) -> Option<Vec<String>> {
    let loader = loader_from_index(loader_index).ok()?;
    let cache_dir = versions_cache_dir(user_data_dir);
    msm_infra::loaders::read_loader_build_entries_memory(&cache_dir, loader, mc_version).map(
        |items| {
            items
                .iter()
                .map(msm_infra::loaders::format_loader_version_display)
                .collect()
        },
    )
}

pub fn fetch_mc_versions_for_loader_cached(
    user_data_dir: &Path,
    loader_index: i32,
    force_reload: bool,
) -> CoreResult<Vec<String>> {
    let loader = loader_from_index(loader_index)?;
    let cache_dir = versions_cache_dir(user_data_dir);
    LoaderCatalogClient::new()?.fetch_minecraft_versions_cached(&cache_dir, loader, force_reload)
}

pub fn fetch_loader_versions_for_mc_cached(
    user_data_dir: &Path,
    loader_index: i32,
    mc_version: &str,
    force_reload: bool,
) -> CoreResult<Vec<String>> {
    let loader = loader_from_index(loader_index)?;
    let cache_dir = versions_cache_dir(user_data_dir);
    Ok(LoaderCatalogClient::new()?
        .fetch_loader_build_entries_cached(&cache_dir, loader, mc_version, force_reload)?
        .iter()
        .map(msm_infra::loaders::format_loader_version_display)
        .collect())
}

pub fn prewarm_version_caches(user_data_dir: &Path) {
    let cache_dir = versions_cache_dir(user_data_dir);
    let Ok(client) = LoaderCatalogClient::new() else {
        return;
    };
    let loaders = [
        LoaderKind::Vanilla,
        LoaderKind::Paper,
        LoaderKind::Fabric,
        LoaderKind::Quilt,
        LoaderKind::Forge,
        LoaderKind::NeoForge,
    ];
    std::thread::scope(|s| {
        for loader in loaders {
            let client_ref = &client;
            let cache_ref = &cache_dir;
            s.spawn(move || {
                if let Err(err) =
                    client_ref.fetch_minecraft_versions_cached(cache_ref, loader, false)
                {
                    msm_infra::AppLogger::warn(
                        "catalog_prewarm",
                        format!(
                            "Failed to prewarm {} version cache on startup: {err}",
                            loader.descriptor().display_name
                        ),
                    );
                }
            });
        }
    });
}

pub fn resolve_java_exe_for_mc(
    user_data_dir: &Path,
    mc_version: &str,
    custom_java_path: &str,
) -> CoreResult<(PathBuf, u32)> {
    let cache_dir = user_data_dir.join("Cache").join("versions");
    let req_service = MinecraftJavaRequirementService::new(&cache_dir);
    let required_major = req_service.resolve_required_major(mc_version)?;

    let is_en = crate::i18n::is_english_active();
    let custom_trimmed = custom_java_path.trim();
    if !custom_trimmed.is_empty() {
        let p = PathBuf::from(custom_trimmed);
        if !p.is_file() {
            let msg = if is_en {
                format!("Custom Java executable not found: {custom_trimmed}")
            } else {
                format!("找不到指定的自訂 Java 執行檔：{custom_trimmed}")
            };
            return Err(CoreError::java(msg));
        }
        return Ok((p, required_major));
    }

    let detector = JavaRuntimeDetector::with_system_defaults(cache_dir);
    let runtimes = detector.detect_all()?;
    let matched = runtimes
        .into_iter()
        .find(|rt| rt.major_version == required_major && rt.is_64_bit)
        .ok_or_else(|| {
            let msg = if is_en {
                format!(
                    "Minecraft {mc_version} requires 64-bit Java {required_major}. Please install it from the Java Manager page or specify a path manually."
                )
            } else {
                format!(
                    "Minecraft {mc_version} 需要 64 位元 Java {required_major}，請先至「Java 管理」頁面安裝對應版本或手動指定路徑。"
                )
            };
            CoreError::java(msg)
        })?;
    Ok((PathBuf::from(matched.path), required_major))
}

pub fn evaluate_java_status(
    custom_java: &str,
    required_java: Option<u32>,
    java_cache_ready: bool,
    detected_javas: &[msm_core::JavaRuntimeInfo],
) -> (bool, String) {
    let lang = crate::i18n::active_language();
    let is_en = lang.is_english();
    if !custom_java.is_empty() {
        if Path::new(custom_java).is_file() {
            if let Some(req) = required_java {
                let label = if is_en {
                    format!("Java {req} (Custom)")
                } else {
                    format!("Java {req}（已自訂）")
                };
                (true, label)
            } else {
                (true, lang.tr("已自訂 Java", "Custom Java").to_owned())
            }
        } else {
            (
                false,
                lang.tr("自訂 Java 路徑不存在", "Custom Java path not found")
                    .to_owned(),
            )
        }
    } else if let Some(req) = required_java {
        if !java_cache_ready {
            (
                true,
                lang.tr("Java 偵測中...", "Detecting Java...").to_owned(),
            )
        } else if detected_javas
            .iter()
            .any(|rt| rt.major_version == req && Path::new(&rt.path).is_file())
        {
            let label = if is_en {
                format!("Java {req} Ready")
            } else {
                format!("Java {req} 已就緒")
            };
            (true, label)
        } else {
            let label = if is_en {
                format!("Missing Java {req}")
            } else {
                format!("缺少 Java {req}")
            };
            (false, label)
        }
    } else {
        (
            true,
            lang.tr("Java 需求未快取", "Java requirement uncached")
                .to_owned(),
        )
    }
}

pub fn create_server_online_with_progress<F>(
    servers_root: &Path,
    user_data_dir: &Path,
    input: &CreateServerFormInput,
    on_progress: F,
) -> CoreResult<CreateServerResult>
where
    F: Fn(i32, &str) + Send + Sync,
{
    let lang = crate::i18n::active_language();
    let name = ServerName::parse(input.name.trim()).map_err(|e| {
        let detail = crate::i18n::format_domain_error(&e, lang);
        CoreError::validation(if lang.is_english() {
            format!("Invalid server name: {detail}")
        } else {
            format!("伺服器名稱無效：{detail}")
        })
    })?;
    let minecraft_version =
        MinecraftVersion::parse(input.minecraft_version.trim()).map_err(|e| {
            let detail = crate::i18n::format_domain_error(&e, lang);
            CoreError::validation(if lang.is_english() {
                format!("Invalid Minecraft version: {detail}")
            } else {
                format!("Minecraft 版本無效：{detail}")
            })
        })?;
    let loader_type = loader_from_index(input.loader_index)?;
    let (memory_max_mb, memory_min_mb) =
        parse_memory_pair(&input.memory_max_mb_text, &input.memory_min_mb_text)?;
    validate_memory_against_system(memory_max_mb, memory_min_mb)?;

    let jvm_args = JvmOptionPolicy::normalize_jvm_args(&input.jvm_args_text);
    SafeScriptValidator::validate_jvm_args(&jvm_args)?;

    let (java_exe, java_major) =
        resolve_java_exe_for_mc(user_data_dir, minecraft_version.as_str(), &input.java_path)?;

    let stable_root = SafeFileSystem::resolve_stable_directory(servers_root, true)?;
    let server_dir = stable_root.join(name.as_str());
    if server_dir.exists() {
        let msg = if lang.is_english() {
            format!("Server directory already exists: {}", server_dir.display())
        } else {
            format!("伺服器目錄已存在：{}", server_dir.display())
        };
        return Err(CoreError::validation(msg));
    }
    SafeFileSystem::resolve_stable_directory(&server_dir, true)?;

    let install_res = LoaderInstallerService::install_loader_with_progress(
        &server_dir,
        loader_type,
        minecraft_version.as_str(),
        input.loader_version.trim(),
        &java_exe,
        on_progress,
    );
    let launch_target = match install_res {
        Ok(target) => target,
        Err(err) => {
            if let Err(err) = SafeFileSystem::remove_dir_under_root(&stable_root, &server_dir) {
                AppLogger::warn(
                    "server",
                    format!(
                        "Failed to clean up leftover directory after creation failure ({}): {err}",
                        server_dir.display()
                    ),
                );
            }
            return Err(err);
        }
    };

    let created = match ServerCreationWorkflow::initialize_server(
        &stable_root,
        CreateServerRequest {
            name,
            minecraft_version,
            loader_type,
            loader_version: input.loader_version.trim().to_owned(),
            memory_max_mb,
            memory_min_mb,
            jvm_args,
            backup_path: input.backup_path.trim().to_owned(),
            java_path: input.java_path.trim().to_owned(),
            java_major: Some(java_major),
            launch_target: launch_target.clone(),
            accept_eula: input.accept_eula,
        },
    ) {
        Ok(created) => created,
        Err(err) => {
            if let Err(rm_err) = SafeFileSystem::remove_dir_under_root(&stable_root, &server_dir) {
                AppLogger::warn(
                    "server",
                    format!(
                        "Failed to clean up leftover directory after initialization failure ({}): {rm_err}",
                        server_dir.display()
                    ),
                );
            }
            return Err(err);
        }
    };
    let eff_min = resolve_effective_min_memory_mb(
        created.config.memory_min_mb(),
        created.config.memory_max_mb(),
    );
    cleanup_legacy_startup_scripts(
        &created.server_dir,
        &launch_target,
        eff_min,
        created.config.memory_max_mb(),
        created.config.jvm_args(),
        "create",
    );
    Ok(created)
}

pub fn import_server_online_with_events<F, E>(
    servers_root: &Path,
    user_data_dir: &Path,
    input: &ImportServerFormInput,
    on_progress: F,
    mut on_boot_event: E,
) -> CoreResult<ImportServerOutcome>
where
    F: Fn(i32, &str) + Send + Sync,
    E: FnMut(InitBootEvent) + Send + Sync,
{
    if input.source_kind != ImportSourceKind::Mrpack {
        return import_server_with_progress(servers_root, input, on_progress);
    }
    let lang = crate::i18n::active_language();
    let source_raw = input.source_path.trim();
    if source_raw.is_empty() {
        return Err(CoreError::validation(lang.tr(
            "請先選擇 .mrpack 模組包檔案",
            "Please select a .mrpack modpack file",
        )));
    }
    let name = ServerName::parse(input.name.trim()).map_err(|e| {
        let detail = crate::i18n::format_domain_error(&e, lang);
        CoreError::validation(if lang.is_english() {
            format!("Invalid server name: {detail}")
        } else {
            format!("伺服器名稱無效：{detail}")
        })
    })?;
    on_progress(
        5,
        lang.tr(
            "正在讀取並解壓縮 .mrpack 覆寫檔...",
            "Reading and extracting .mrpack overrides...",
        ),
    );
    let (imported, manifest) =
        ServerImportWorkflow::prepare_from_mrpack(servers_root, Path::new(source_raw), &name)?;

    let finish_res =
        install_mrpack_loader_and_scripts(user_data_dir, &imported, &manifest, &on_progress);

    let downloaded_count = match finish_res {
        Ok(count) => count,
        Err(err) => {
            cleanup_failed_mrpack_import(servers_root, &imported);
            return Err(err);
        }
    };

    let mut extra_notes: Vec<String> = Vec::new();
    let init_verified_ready: Option<bool> = None;
    let _ = &mut on_boot_event;
    if manifest.loader_type.descriptor().supports_creation {
        extra_notes.push(
            lang.tr(
                "已完成 .mrpack 匯入；為確保安全，不會自動啟動模組包內容，請先確認 EULA 與設定後於監控頁手動啟動",
                ".mrpack import completed. For security, modpack servers are not auto-started; review EULA and settings, then start manually from Monitor.",
            )
            .to_owned(),
        );
    }

    let (_, transfer_note) = if input.transfer_mode == ImportTransferMode::Move {
        ServerImportWorkflow::remove_source_after_move(
            Path::new(source_raw),
            &imported.server_dir,
            servers_root,
        )
    } else {
        (false, None)
    };
    let mut combined_note = transfer_note.into_iter().collect::<Vec<_>>();
    combined_note.extend(extra_notes);
    let final_note = if combined_note.is_empty() {
        None
    } else {
        Some(combined_note.join(if lang.is_english() { "; " } else { "；" }))
    };
    Ok(ImportServerOutcome {
        server_name: imported.config.name().as_str().to_owned(),
        server_dir: imported.server_dir,
        loader_display: manifest.loader_type.descriptor().display_name.to_owned(),
        minecraft_version: manifest.minecraft_version.as_str().to_owned(),
        pending_mrpack_files: manifest.files.len().saturating_sub(downloaded_count),
        transfer_note: final_note,
        init_verified_ready,
        is_mrpack: true,
    })
}

fn install_mrpack_loader_and_scripts<F>(
    user_data_dir: &Path,
    imported: &msm_infra::servers::ImportServerResult,
    manifest: &msm_infra::servers::mrpack::MrpackManifest,
    on_progress: &F,
) -> CoreResult<usize>
where
    F: Fn(i32, &str) + Send + Sync,
{
    on_progress(
        20,
        crate::i18n::tr_active(
            "正在平行下載 .mrpack 模組資源...",
            "Downloading .mrpack mod files in parallel...",
        ),
    );
    let downloaded_count =
        ServerImportWorkflow::download_mrpack_files(manifest, &imported.server_dir)?;

    if manifest.loader_type.descriptor().supports_creation {
        on_progress(
            55,
            crate::i18n::tr_active(
                "正在驗證 Java 並安裝載入器核心...",
                "Verifying Java and installing loader core...",
            ),
        );
        let (java_exe, java_major) =
            resolve_java_exe_for_mc(user_data_dir, manifest.minecraft_version.as_str(), "")?;
        let launch_target = LoaderInstallerService::install_loader_with_progress(
            &imported.server_dir,
            manifest.loader_type,
            manifest.minecraft_version.as_str(),
            &manifest.loader_version,
            &java_exe,
            |inst_pct, inst_msg| {
                let mapped = 55 + ((inst_pct.clamp(0, 100) * 40) / 100);
                on_progress(mapped, inst_msg);
            },
        )?;
        let eff_min = resolve_effective_min_memory_mb(
            imported.config.memory_min_mb(),
            imported.config.memory_max_mb(),
        );
        let java_exe_text = java_exe.to_string_lossy();
        if manifest.loader_type.descriptor().uses_user_jvm_args_file
            && let Err(err) = StartScriptWriter::write_user_jvm_args(
                &imported.server_dir,
                imported.config.memory_max_mb(),
                imported.config.memory_min_mb(),
                imported.config.jvm_args(),
                manifest.loader_type,
                Some(java_major),
            )
        {
            AppLogger::warn_with_detail(
                "import",
                "Failed to write user_jvm_args.txt after .mrpack import",
                &err,
            );
        }
        StartScriptWriter::write_start_bat(
            &imported.server_dir,
            &msm_infra::config::StartScriptParams {
                launch_target: &launch_target,
                memory_max_mb: imported.config.memory_max_mb(),
                memory_min_mb: eff_min,
                java_path: &java_exe_text,
                jvm_args: imported.config.jvm_args(),
                loader: manifest.loader_type,
                java_major: Some(java_major),
            },
        )?;
        cleanup_legacy_startup_scripts(
            &imported.server_dir,
            &launch_target,
            eff_min,
            imported.config.memory_max_mb(),
            imported.config.jvm_args(),
            "import",
        );
    }
    Ok(downloaded_count)
}

fn cleanup_failed_mrpack_import(
    servers_root: &Path,
    imported: &msm_infra::servers::ImportServerResult,
) {
    if let Err(rerr) =
        ServerRegistryStore::new(servers_root).remove_by_name(imported.config.name().as_str())
    {
        msm_infra::AppLogger::warn(
            "import",
            format!("Failed to remove registry entry after .mrpack import failure: {rerr}"),
        );
    }
    if imported.server_dir.is_dir()
        && let Err(rerr) = SafeFileSystem::remove_dir_under_root(servers_root, &imported.server_dir)
    {
        msm_infra::AppLogger::warn(
            "import",
            format!(
                "Failed to remove temporary directory after .mrpack import failure ({}): {rerr}",
                imported.server_dir.display()
            ),
        );
    }
}

pub fn upgrade_server_core(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
    target_mc: &str,
    target_loader_ver: &str,
    retention_count: u32,
) -> CoreResult<UpgradeOutcome> {
    let store = ServerRegistryStore::new(servers_root);
    let current = require_server_config(&store, server_name)?;
    let lang = crate::i18n::active_language();
    let parsed_mc = MinecraftVersion::parse(target_mc.trim()).map_err(|e| {
        let detail = crate::i18n::format_domain_error(&e, lang);
        CoreError::validation(if lang.is_english() {
            format!("Invalid target Minecraft version: {detail}")
        } else {
            format!("目標 Minecraft 版本無效：{detail}")
        })
    })?;
    let (java_exe, java_major) =
        resolve_java_exe_for_mc(user_data_dir, parsed_mc.as_str(), current.java_path())?;
    let backup_root = require_configured_backup_dir(
        servers_root,
        user_data_dir,
        Path::new(current.path()),
        current.backup_path(),
    )?;
    let hooks = RealUpgradeHooks {
        servers_root: servers_root.to_path_buf(),
        backup_root,
        java_exe,
        java_major: Some(java_major),
        retention_count,
    };
    ServerUpgradeWorkflow::execute(
        servers_root,
        &current,
        parsed_mc,
        target_loader_ver.trim(),
        &hooks,
    )
}

pub fn auto_detect_java_for_mc(
    user_data_dir: &Path,
    mc_version: &str,
) -> CoreResult<(String, String)> {
    auto_detect_java_for_mc_with_network(user_data_dir, mc_version, true)
}

fn auto_detect_java_for_mc_with_network(
    user_data_dir: &Path,
    mc_version: &str,
    allow_network: bool,
) -> CoreResult<(String, String)> {
    let required = if allow_network {
        resolve_required_java_major(user_data_dir, mc_version)
    } else {
        resolve_required_java_major_cached_only(user_data_dir, mc_version)
    };
    let cache_dir = user_data_dir.join("Cache").join("versions");
    let detector = JavaRuntimeDetector::with_system_defaults(cache_dir);
    let mut runtimes = detector.detect_all().unwrap_or_default();
    runtimes.retain(|rt| rt.is_64_bit && Path::new(&rt.path).is_file());
    let lang = crate::i18n::active_language();
    let is_en = lang.is_english();
    if let Some(req) = required {
        if let Some(matched) = runtimes.iter().find(|rt| rt.major_version == req) {
            let ver = if matched.detailed_version.is_empty() {
                format!("Java {}", matched.major_version)
            } else {
                matched.detailed_version.clone()
            };
            let hint = if is_en {
                format!("Requires Java {req} · Ready locally ({ver})")
            } else {
                format!("需要 Java {req} · 本機已就緒 ({ver})")
            };
            return Ok((matched.path.clone(), hint));
        }
        let msg = if is_en {
            format!("Missing Java {req} · Install from Java Manager on the left or browse manually")
        } else {
            format!("缺少 Java {req} · 請至左側「Java 管理」安裝或手動瀏覽指定")
        };
        return Err(CoreError::validation(msg));
    }
    if let Some(first) = runtimes.first() {
        let ver = if first.detailed_version.is_empty() {
            format!("Java {}", first.major_version)
        } else {
            first.detailed_version.clone()
        };
        AppLogger::warn(
            "java",
            format!(
                "Could not determine official Java requirement for MC {mc_version} from Mojang metadata; tentatively using first detected Java ({ver})"
            ),
        );
        let hint = if is_en {
            format!(
                "⚠️ Could not verify official Java requirement; tentatively selected {ver} (verify compatibility)"
            )
        } else {
            format!("⚠️ 無法確認官方 Java 需求，暫選 {ver}（請確認是否相容）")
        };
        return Ok((first.path.clone(), hint));
    }
    Err(CoreError::validation(lang.tr(
        "未偵測到本機 Java，請至左側「Java 管理」安裝或手動瀏覽指定",
        "No local Java detected. Install one from Java Manager or browse manually.",
    )))
}

pub fn preview_java_and_recommended_jvm(
    user_data_dir: &Path,
    mc_version: &str,
    java_path: &str,
    memory_max_mb: u32,
    loader_index: i32,
) -> (String, String) {
    let loader = loader_from_index(loader_index).unwrap_or(LoaderKind::Paper);
    let required = resolve_required_java_major_cached_only(user_data_dir, mc_version);
    let cache_dir = user_data_dir.join("Cache").join("versions");
    let detector = JavaRuntimeDetector::with_system_defaults(cache_dir);
    let runtimes = detector.detect_all().unwrap_or_default();

    let lang = crate::i18n::active_language();
    let is_en = lang.is_english();
    let trimmed_java = java_path.trim();
    let (recommended_major, java_hint) = if !trimmed_java.is_empty() {
        let matched = runtimes
            .iter()
            .find(|rt| rt.path.eq_ignore_ascii_case(trimmed_java));
        match (required, matched) {
            (Some(req), Some(rt)) if rt.major_version == req => (
                Some(req),
                if is_en {
                    format!("Requires Java {req} · Selected (Java {})", rt.major_version)
                } else {
                    format!("需要 Java {req} · 已指定 (Java {})", rt.major_version)
                },
            ),
            (Some(req), Some(rt)) => (
                Some(req),
                if is_en {
                    format!(
                        "Requires Java {req} · Currently Java {} (Java {req} recommended; click Auto-Detect to switch)",
                        rt.major_version
                    )
                } else {
                    format!(
                        "需要 Java {req} · 目前指定為 Java {}（建議使用 Java {req}，可點「自動偵測」切換）",
                        rt.major_version
                    )
                },
            ),
            (Some(req), None) => (
                Some(req),
                if is_en {
                    format!("Requires Java {req} · Custom Java path")
                } else {
                    format!("需要 Java {req} · 已自訂 Java 路徑")
                },
            ),
            (None, Some(rt)) => (
                Some(rt.major_version),
                if is_en {
                    format!("Selected Java {}", rt.major_version)
                } else {
                    format!("已指定 Java {}", rt.major_version)
                },
            ),
            (None, None) => (
                None,
                lang.tr("已自訂 Java 路徑", "Custom Java path").to_owned(),
            ),
        }
    } else if let Some(req) = required {
        if let Some(rt) = runtimes.iter().find(|r| r.major_version == req) {
            let ver = if rt.detailed_version.is_empty() {
                format!("Java {}", rt.major_version)
            } else {
                rt.detailed_version.clone()
            };
            (
                Some(req),
                if is_en {
                    format!("Requires Java {req} · Ready locally ({ver}); auto-selected if blank")
                } else {
                    format!("需要 Java {req} · 本機已就緒 ({ver})，留空將自動使用")
                },
            )
        } else {
            (
                Some(req),
                if is_en {
                    format!("Missing Java {req} · Install from Java Manager or browse manually")
                } else {
                    format!("缺少 Java {req} · 請至「Java 管理」安裝或手動瀏覽指定")
                },
            )
        }
    } else if !mc_version.trim().is_empty() {
        (
            None,
            lang.tr(
                "正在取得此版本官方 Java 需求...",
                "Fetching official Java requirement for this version...",
            )
            .to_owned(),
        )
    } else {
        (
            None,
            lang.tr(
                "留空將自動偵測並使用本機相容 Java",
                "Leave blank to auto-detect a compatible local Java",
            )
            .to_owned(),
        )
    };

    let rec_args =
        JvmOptionPolicy::recommend_gc_args(memory_max_mb, recommended_major, loader, None);
    let gc_mode = if rec_args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("-XX:+UseZGC"))
    {
        lang.tr("Java 21+ 推薦 ZGC", "Java 21+ recommended ZGC")
    } else if recommended_major.is_some() {
        lang.tr(
            "Java 8–17 推薦 G1GC (Aikar's Flags)",
            "Java 8-17 recommended G1GC (Aikar's Flags)",
        )
    } else {
        lang.tr(
            "預設推薦 G1GC (Aikar's Flags)",
            "Default recommended G1GC (Aikar's Flags)",
        )
    };
    let preview = if is_en {
        format!("{gc_mode}: {}", rec_args.join(" "))
    } else {
        format!("{gc_mode}：{}", rec_args.join(" "))
    };
    (java_hint, preview)
}

pub fn combine_recommended_and_custom_jvm_args(
    user_data_dir: &Path,
    mc_version: &str,
    java_path: &str,
    memory_max_mb: u32,
    loader: LoaderKind,
    use_recommended: bool,
    custom_args_text: &str,
) -> CoreResult<String> {
    let custom_tokens = JvmOptionPolicy::normalize_jvm_args(custom_args_text);
    SafeScriptValidator::validate_jvm_args(&custom_tokens)?;
    if !use_recommended {
        return Ok(custom_tokens.join(" "));
    }
    let required = resolve_required_java_major_cached_only(user_data_dir, mc_version);
    let detected_major = if !java_path.trim().is_empty() {
        JavaRuntimeDetector::with_system_defaults(user_data_dir.join("Cache").join("versions"))
            .detect_all()
            .unwrap_or_default()
            .into_iter()
            .find(|rt| rt.path.eq_ignore_ascii_case(java_path.trim()))
            .map(|rt| rt.major_version)
            .or(required)
    } else {
        required
    };
    let mut merged = JvmOptionPolicy::recommend_gc_args(
        memory_max_mb,
        detected_major,
        loader,
        Some(&custom_tokens),
    );
    for token in custom_tokens {
        if !merged
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&token))
        {
            merged.push(token);
        }
    }
    Ok(merged.join(" "))
}

pub fn resolve_required_java_major_cached_only(
    user_data_dir: &Path,
    mc_version: &str,
) -> Option<u32> {
    let trimmed = mc_version.trim();
    if trimmed.is_empty() {
        return None;
    }
    let svc = MinecraftJavaRequirementService::new(&user_data_dir.join("Cache").join("versions"));
    svc.get_cached_only(trimmed)
}

pub fn resolve_required_java_major(user_data_dir: &Path, mc_version: &str) -> Option<u32> {
    let trimmed = mc_version.trim();
    if trimmed.is_empty() {
        return None;
    }
    let svc = MinecraftJavaRequirementService::new(&user_data_dir.join("Cache").join("versions"));
    match svc.resolve_required_major(trimmed) {
        Ok(major) => Some(major),
        Err(err) => {
            AppLogger::warn_with_detail(
                "java_req",
                format!("Failed to fetch official Java requirement for Minecraft {trimmed}"),
                &err,
            );
            None
        }
    }
}

pub fn redetect_single_server(servers_root: &Path, server_name: &str) -> CoreResult<ServerConfig> {
    let store = ServerRegistryStore::new(servers_root);
    let existing = require_server_config(&store, server_name)?;
    let server_dir = Path::new(existing.path());
    let lang = crate::i18n::active_language();
    if !server_dir.is_dir() {
        return Err(CoreError::validation(lang.tr(
            "重新偵測失敗：伺服器目錄不存在",
            "Re-detection failed: server directory does not exist",
        )));
    }

    let detected = ServerInspector::inspect_directory(server_dir);
    let has_valid = detected.launch_target.is_some()
        || detected.loader_type != LoaderKind::Unknown
        || server_dir
            .join(ServerDefaults::SERVER_PROPERTIES_FILE)
            .is_file();
    if !has_valid {
        return Err(CoreError::validation(lang.tr(
            "重新偵測失敗：目錄不包含有效的 Minecraft 伺服器檔案",
            "Re-detection failed: directory does not contain valid Minecraft server files",
        )));
    }

    let next_loader = if detected.loader_type != LoaderKind::Unknown {
        detected.loader_type
    } else {
        existing.loader_type()
    };
    let next_mc = detected
        .minecraft_version
        .as_deref()
        .and_then(|v| MinecraftVersion::parse(v).ok())
        .unwrap_or_else(|| existing.minecraft_version().clone());

    let updated = ServerConfig::new(ServerConfigParams {
        name: existing.name().clone(),
        minecraft_version: next_mc,
        loader_type: next_loader,
        loader_version: existing.loader_version().to_owned(),
        memory_max_mb: detected.memory_max_mb.unwrap_or(existing.memory_max_mb()),
        memory_min_mb: detected.memory_min_mb.or(existing.memory_min_mb()),
        path: existing.path().to_owned(),
        jvm_args: existing.jvm_args().to_vec(),
        backup_path: existing.backup_path().to_owned(),
        java_path: existing.java_path().to_owned(),
        backup_interval_hours: existing.backup_interval_hours(),
    })?;
    store.set(&updated)?;
    Ok(updated)
}

pub fn scan_servers_directory(servers_root: &Path) -> CoreResult<ServerScanReport> {
    ServerInspector::scan_servers_root(servers_root)
}
