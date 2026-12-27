//! 建立伺服器、匯入伺服器與管理伺服器的純業務流程控制器。

use msm_infra::logging::AppLogger;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use msm_core::JavaDetectorPort;
use msm_core::{
    CoreError, CoreResult, JvmOptionPolicy, RunningServerRegistryPort, ServerRegistryPort,
    resolve_effective_min_memory_mb,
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
use msm_infra::{
    RunningServerRegistry, SafeFileSystem, SafeScriptValidator, ServerRegistryStore,
    StartScriptWriter,
};

pub use crate::server_pages_backup::{
    BackupListEntry, create_live_backup, create_offline_backup, delete_server_backup,
    delete_server_backups_for, get_server_backup_files_if_any, list_server_backup_entries,
    require_configured_backup_dir, restore_server_backup, save_server_backup_path,
};
pub use crate::server_pages_properties::{
    AdvancedPropertyEntry, ServerPropertiesForm, apply_advanced_property_entries_to_raw,
    build_advanced_property_entries, load_properties_text, save_properties_text,
};

/// 介面支援建立的 5 種伺服器載入器（順序對應 UI 選項索引）。
pub const CREATABLE_LOADERS: [LoaderKind; 5] = [
    LoaderKind::Paper,
    LoaderKind::Fabric,
    LoaderKind::Quilt,
    LoaderKind::Forge,
    LoaderKind::NeoForge,
];

/// 建立伺服器表單輸入。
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

/// 匯入來源類型。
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

/// 匯入伺服器表單輸入。
#[derive(Debug, Clone)]
pub struct ImportServerFormInput {
    pub source_kind: ImportSourceKind,
    pub source_path: String,
    pub name: String,
    pub minecraft_version: String,
    pub loader_override_index: i32,
    pub transfer_mode: ImportTransferMode,
}

/// 匯入完成摘要。
#[derive(Debug, Clone)]
pub struct ImportServerOutcome {
    pub server_name: String,
    pub server_dir: PathBuf,
    pub loader_display: String,
    pub minecraft_version: String,
    pub pending_mrpack_files: usize,
    pub source_removed: bool,
    pub transfer_note: Option<String>,
}

/// 管理頁伺服器列表列摘要。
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

/// 建立新伺服器目錄、設定檔、啟動腳本並登記至 servers.json。
pub fn create_server(
    servers_root: &Path,
    input: &CreateServerFormInput,
) -> CoreResult<CreateServerResult> {
    let name = ServerName::parse(input.name.trim())
        .map_err(|e| CoreError::validation(format!("伺服器名稱無效：{e}")))?;
    let minecraft_version = MinecraftVersion::parse(input.minecraft_version.trim())
        .map_err(|e| CoreError::validation(format!("Minecraft 版本無效：{e}")))?;
    let loader_type = loader_from_index(input.loader_index)?;
    let (memory_max_mb, memory_min_mb) =
        parse_memory_pair(&input.memory_max_mb_text, &input.memory_min_mb_text)?;
    validate_memory_against_system(memory_max_mb, memory_min_mb)?;

    let jvm_args = JvmOptionPolicy::normalize_jvm_args(&input.jvm_args_text);
    SafeScriptValidator::validate_jvm_args(&jvm_args)?;

    let java_path = input.java_path.trim().to_owned();
    let launch_target = if loader_type.descriptor().uses_user_jvm_args_file {
        String::new()
    } else {
        ServerDefaults::SERVER_JAR_FILE.to_owned()
    };

    ServerCreationWorkflow::initialize_server(
        servers_root,
        CreateServerRequest {
            name,
            minecraft_version,
            loader_type,
            loader_version: input.loader_version.trim().to_owned(),
            memory_max_mb,
            memory_min_mb,
            jvm_args,
            backup_path: input.backup_path.trim().to_owned(),
            java_path,
            java_major: None,
            launch_target,
            accept_eula: input.accept_eula,
        },
    )
}

/// 從資料夾、ZIP 或 .mrpack 匯入既有伺服器。
pub fn import_server(
    servers_root: &Path,
    input: &ImportServerFormInput,
) -> CoreResult<ImportServerOutcome> {
    import_server_with_progress(servers_root, input, |_, _| {})
}

/// 從資料夾、ZIP 或 .mrpack 匯入既有伺服器，並透過 `on_progress(percent, message)` 回報進度。
pub fn import_server_with_progress<F>(
    servers_root: &Path,
    input: &ImportServerFormInput,
    on_progress: F,
) -> CoreResult<ImportServerOutcome>
where
    F: Fn(i32, &str),
{
    let source_raw = input.source_path.trim();
    if source_raw.is_empty() {
        return Err(CoreError::validation("請先輸入匯入來源路徑"));
    }
    let source_path = PathBuf::from(source_raw);
    let name = ServerName::parse(input.name.trim())
        .map_err(|e| CoreError::validation(format!("伺服器名稱無效：{e}")))?;

    let loader_override = match input.loader_override_index {
        0 => None,
        idx => Some(loader_from_index(idx - 1)?),
    };

    match input.source_kind {
        ImportSourceKind::Mrpack => {
            on_progress(10, "正在讀取並解壓縮 .mrpack 模組包...");
            let (imported, manifest) =
                ServerImportWorkflow::prepare_from_mrpack(servers_root, &source_path, &name)?;
            on_progress(100, "模組包準備完成");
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
                source_removed: imported.source_removed,
                transfer_note: imported.transfer_note,
            })
        }
        ImportSourceKind::Directory | ImportSourceKind::Zip => {
            let trimmed_mc = input.minecraft_version.trim();
            let mc_ver = if trimmed_mc.is_empty() {
                None
            } else {
                Some(
                    MinecraftVersion::parse(trimmed_mc)
                        .map_err(|e| CoreError::validation(format!("Minecraft 版本無效：{e}")))?,
                )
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
                source_removed: imported.source_removed,
                transfer_note: imported.transfer_note,
            })
        }
    }
}

/// 列出所有已登記伺服器、執行中狀態與目錄完整性摘要。
pub fn list_servers(
    user_data_dir: &Path,
    servers_root: &Path,
) -> CoreResult<Vec<ServerSummaryRow>> {
    list_servers_internal(user_data_dir, servers_root, None)
}

/// 快速列出伺服器清單（使用記憶體容量快取或顯示「計算中...」，避免於 UI 主執行緒同步遞迴掃描磁碟）。
pub fn list_servers_with_size_cache(
    user_data_dir: &Path,
    servers_root: &Path,
    size_cache: &HashMap<String, String>,
) -> CoreResult<Vec<ServerSummaryRow>> {
    list_servers_internal(user_data_dir, servers_root, Some(size_cache))
}

fn list_servers_internal(
    user_data_dir: &Path,
    servers_root: &Path,
    size_cache: Option<&HashMap<String, String>>,
) -> CoreResult<Vec<ServerSummaryRow>> {
    let store = ServerRegistryStore::new(servers_root);
    let configs = store.get_all()?;

    let running_registry = RunningServerRegistry::with_win32(user_data_dir);
    let running_names: BTreeSet<String> = running_registry
        .find_orphans()
        .unwrap_or_default()
        .into_iter()
        .map(|entry| entry.server_name.to_ascii_lowercase())
        .collect();

    let cache_dir = user_data_dir.join("Cache").join("versions");
    let detected_javas = JavaRuntimeDetector::with_system_defaults(cache_dir)
        .detect_all()
        .unwrap_or_default();

    let rows = configs
        .into_iter()
        .map(|cfg| {
            let server_dir = Path::new(cfg.path());
            let report = ServerIntegrityService::inspect(server_dir, cfg.loader_type());
            let integrity_summary = if report.is_valid {
                "結構完整".to_owned()
            } else if let Some(first) = report.missing_items.first() {
                first.clone()
            } else {
                "結構異常".to_owned()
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
            let (java_ready, java_status_label) = if !custom_java.is_empty() {
                if Path::new(custom_java).is_file() {
                    if let Some(req) = required_java {
                        (true, format!("Java {req}（已自訂）"))
                    } else {
                        (true, "已自訂 Java".to_owned())
                    }
                } else {
                    (false, "自訂 Java 路徑不存在".to_owned())
                }
            } else if let Some(req) = required_java {
                if detected_javas
                    .iter()
                    .any(|rt| rt.major_version == req && Path::new(&rt.path).is_file())
                {
                    (true, format!("Java {req} 已就緒"))
                } else {
                    (false, format!("缺少 Java {req}"))
                }
            } else {
                (true, "Java 需求未快取".to_owned())
            };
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
                size_label: match size_cache {
                    Some(cache) => cache
                        .get(&cfg.path().to_ascii_lowercase())
                        .cloned()
                        .unwrap_or_else(|| "計算中...".to_owned()),
                    None => msm_infra::servers::format_size_bytes(
                        msm_infra::servers::calculate_directory_size_bytes(server_dir),
                    ),
                },
            }
        })
        .collect();

    Ok(rows)
}

/// 更新指定伺服器設定的輸入參數。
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

/// 更新指定伺服器的記憶體、JVM 參數、Java 與備份路徑，並於偵測到啟動目標時同步更新啟動腳本。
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
        jvm_args: jvm_args.clone(),
        backup_path: trimmed_backup,
        java_path: trimmed_java.clone(),
        backup_interval_hours: existing.backup_interval_hours(),
    })?;

    store.set(&updated)?;

    let server_dir = Path::new(updated.path());
    if server_dir.is_dir() {
        let eff_min = resolve_effective_min_memory_mb(memory_min_mb, memory_max_mb);
        if updated.loader_type().descriptor().uses_user_jvm_args_file
            && let Err(err) = StartScriptWriter::write_user_jvm_args(
                server_dir,
                memory_max_mb,
                memory_min_mb,
                &jvm_args,
                updated.loader_type(),
                None,
            )
        {
            msm_infra::AppLogger::warn(
                "server_pages",
                format!("寫入 user_jvm_args.txt 失敗：{err}"),
            );
        }
        if let Some(target) = detect_launch_target(server_dir, updated.loader_type()) {
            let detected_java = if trimmed_java.is_empty() {
                match auto_detect_java_for_mc_with_network(
                    user_data_dir,
                    updated.minecraft_version().as_str(),
                    false,
                ) {
                    Ok((path, _)) => Some(path),
                    Err(err) => {
                        log_missing_java_once(
                            updated.name().as_str(),
                            updated.minecraft_version().as_str(),
                            &err.to_string(),
                        );
                        None
                    }
                }
            } else {
                None
            };
            let java_cmd = if !trimmed_java.is_empty() {
                trimmed_java.as_str()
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
                    jvm_args: &jvm_args,
                    loader: updated.loader_type(),
                    java_major: None,
                },
            )?;
        }
    }

    Ok(updated)
}

/// 移除伺服器登記；delete_files 為 true 時會先驗證路徑位於 servers_root 內才刪除資料夾。
pub fn delete_server(servers_root: &Path, server_name: &str, delete_files: bool) -> CoreResult<()> {
    let store = ServerRegistryStore::new(servers_root);
    let existing = require_server_config(&store, server_name)?;

    if delete_files {
        let stable_root = SafeFileSystem::resolve_stable_directory(servers_root, true)?;
        let candidate = PathBuf::from(existing.path());
        if candidate.exists() {
            let stable_target = SafeFileSystem::resolve_stable_directory(&candidate, false)?;
            if !SafeFileSystem::is_strict_descendant(&stable_target, &stable_root) {
                return Err(CoreError::validation("拒絕刪除伺服器根目錄以外的資料夾"));
            }
            fs::remove_dir_all(&stable_target)
                .map_err(|e| CoreError::io(format!("刪除伺服器資料夾失敗：{e}")))?;
        }
    }

    store.remove_by_name(existing.name().as_str())
}

/// 同一伺服器＋MC 版本缺少相容 Java 時僅記錄一次警告，避免介面連續觸發時洗版。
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
        format!("更新啟動腳本時找不到相容 Java，暫時保留預設指令：{detail}"),
    );
}

/// 確認新的 `start_server.bat` 已驗證無誤後，僅清理經內容確認屬於啟動用途的舊腳本（非啟動輔助腳本保留不動）。
fn cleanup_legacy_startup_scripts(
    server_dir: &Path,
    expected_target: &str,
    expected_min_mb: u32,
    expected_max_mb: u32,
    expected_jvm_args: &[String],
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
    ) {
        msm_infra::AppLogger::warn_with_detail(
            "server_pages",
            "統一啟動腳本驗證失敗，已保留舊啟動腳本",
            &err,
        );
    }
}

/// 遷移伺服器根目錄並更新 servers.json 與 user_settings.json。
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
        .ok_or_else(|| CoreError::validation(format!("不支援的載入器索引：{index}")))?;
    Ok(CREATABLE_LOADERS[idx])
}

/// 依系統實體總記憶體計算建議最大記憶體（總量一半、無條件捨去至 256 MB 倍數、下限 1024 MB）。
pub fn suggested_max_memory_mb(sys_total_mb: u64) -> u32 {
    (((sys_total_mb / 2).max(1024) / 256) * 256) as u32
}

/// 驗證最大／最小記憶體是否超過系統實體總記憶體（超過時強制阻擋）。
pub fn validate_memory_against_system(max_mb: u32, min_mb: Option<u32>) -> CoreResult<()> {
    if let Some(min) = min_mb
        && min > max_mb
    {
        return Err(CoreError::validation(format!(
            "最小記憶體 ({min} MB) 不可大於最大記憶體 ({max_mb} MB)"
        )));
    }
    let sys_total_mb = msm_win32::process_safety::query_system_total_memory_mb();
    if sys_total_mb > 0 && u64::from(max_mb) > sys_total_mb {
        let suggested = suggested_max_memory_mb(sys_total_mb);
        return Err(CoreError::validation(format!(
            "最大記憶體 ({max_mb} MB) 超過系統實體總記憶體 ({sys_total_mb} MB)。請至少保留 2–4 GB 給 Windows（建議約 {suggested} MB）"
        )));
    }
    Ok(())
}

fn parse_memory_pair(max_text: &str, min_text: &str) -> CoreResult<(u32, Option<u32>)> {
    let max_mb: u32 = max_text
        .trim()
        .parse()
        .map_err(|_| CoreError::validation("最大記憶體必須為正整數（單位 MB）"))?;
    if max_mb == 0 {
        return Err(CoreError::validation("最大記憶體必須大於 0 MB"));
    }

    let min_trimmed = min_text.trim();
    let min_mb = if min_trimmed.is_empty() {
        None
    } else {
        let val: u32 = min_trimmed
            .parse()
            .map_err(|_| CoreError::validation("最小記憶體必須為正整數（單位 MB）"))?;
        if val == 0 {
            return Err(CoreError::validation("最小記憶體必須大於 0 MB"));
        }
        if val > max_mb {
            return Err(CoreError::validation("最小記憶體不可大於最大記憶體"));
        }
        Some(val)
    };

    Ok((max_mb, min_mb))
}

pub(crate) fn require_server_config(
    store: &ServerRegistryStore,
    name: &str,
) -> CoreResult<ServerConfig> {
    let target = name.trim();
    if target.is_empty() {
        return Err(CoreError::validation("尚未選取伺服器"));
    }
    store
        .find_by_str(target)?
        .ok_or_else(|| CoreError::validation(format!("找不到伺服器：{target}")))
}

/// 產生建立伺服器預設名稱。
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

/// 取得版本快取目錄（<user_data_dir>/Cache/versions）。
pub fn versions_cache_dir(user_data_dir: &Path) -> PathBuf {
    user_data_dir.join("Cache").join("versions")
}

/// 同步讀取指定載入器的快取 Minecraft 版本清單（記憶體 → 磁碟，0ms 秒切用）。
pub fn try_read_cached_mc_versions(user_data_dir: &Path, loader_index: i32) -> Option<Vec<String>> {
    let loader = loader_from_index(loader_index).ok()?;
    let cache_dir = versions_cache_dir(user_data_dir);
    msm_infra::loaders::read_mc_versions_cache(&cache_dir, loader, false)
        .map(|items| items.into_iter().map(|v| v.version).collect())
}

/// 同步讀取指定載入器與 MC 版本的記憶體快取建置清單（含建議／最新標註，0ms 秒切用）。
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

/// 查詢指定載入器支援的 Minecraft 版本清單（優先讀快取，缺少／過期／強制重整時才連線並寫入快取 JSON）。
pub fn fetch_mc_versions_for_loader_cached(
    user_data_dir: &Path,
    loader_index: i32,
    force_reload: bool,
) -> CoreResult<Vec<String>> {
    let loader = loader_from_index(loader_index)?;
    let cache_dir = versions_cache_dir(user_data_dir);
    LoaderCatalogClient::new()?.fetch_minecraft_versions_cached(&cache_dir, loader, force_reload)
}

/// 查詢指定載入器與 Minecraft 版本對應的載入器版本清單（優先讀快取，含建議／最新標註）。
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

/// 啟動時預抓所有載入器與原版 MC 版本快取至 <user_data_dir>/Cache/versions/，避免切換載入器時等待。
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
                            "啟動預載 {} 版本快取失敗：{err}",
                            loader.descriptor().display_name
                        ),
                    );
                }
            });
        }
    });
}

/// 依 Mojang 官方 JSON 解析指定 Minecraft 版本所需 Java 主版本，並找出本機對應之絕對 java.exe。
pub fn resolve_java_exe_for_mc(
    user_data_dir: &Path,
    mc_version: &str,
    custom_java_path: &str,
) -> CoreResult<(PathBuf, u32)> {
    let cache_dir = user_data_dir.join("Cache").join("versions");
    let req_service = MinecraftJavaRequirementService::new(&cache_dir);
    let required_major = req_service.resolve_required_major(mc_version)?;

    let custom_trimmed = custom_java_path.trim();
    if !custom_trimmed.is_empty() {
        let p = PathBuf::from(custom_trimmed);
        if !p.is_file() {
            return Err(CoreError::java(format!(
                "找不到指定的自訂 Java 執行檔：{custom_trimmed}"
            )));
        }
        return Ok((p, required_major));
    }

    let detector = JavaRuntimeDetector::with_system_defaults(cache_dir);
    let runtimes = detector.detect_all()?;
    let matched = runtimes
        .into_iter()
        .find(|rt| rt.major_version == required_major && rt.is_64_bit)
        .ok_or_else(|| {
            CoreError::java(format!(
                "Minecraft {mc_version} 需要 64 位元 Java {required_major}，請先至「Java 管理」頁面安裝對應版本或手動指定路徑。"
            ))
        })?;
    Ok((PathBuf::from(matched.path), required_major))
}

/// 完整線上建立伺服器：驗證 Mojang 官方 Java 需求 → 下載安裝 5 大載入器核心 → 寫入 start_server.bat 與 servers.json。
pub fn create_server_online(
    servers_root: &Path,
    user_data_dir: &Path,
    input: &CreateServerFormInput,
) -> CoreResult<CreateServerResult> {
    create_server_online_with_progress(servers_root, user_data_dir, input, |_, _| {})
}

/// 完整線上建立伺服器，並透過 `on_progress(percent, message)` 回報下載與安裝器進度。
pub fn create_server_online_with_progress<F>(
    servers_root: &Path,
    user_data_dir: &Path,
    input: &CreateServerFormInput,
    on_progress: F,
) -> CoreResult<CreateServerResult>
where
    F: Fn(i32, &str) + Send + Sync,
{
    let name = ServerName::parse(input.name.trim())
        .map_err(|e| CoreError::validation(format!("伺服器名稱無效：{e}")))?;
    let minecraft_version = MinecraftVersion::parse(input.minecraft_version.trim())
        .map_err(|e| CoreError::validation(format!("Minecraft 版本無效：{e}")))?;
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
        return Err(CoreError::validation(format!(
            "伺服器目錄已存在：{}",
            server_dir.display()
        )));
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
            if let Err(err) = fs::remove_dir_all(&server_dir) {
                AppLogger::warn(
                    "server",
                    format!(
                        "建立失敗後清理殘留資料夾失敗 ({})：{err}",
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
            java_path: java_exe.to_string_lossy().into_owned(),
            java_major: Some(java_major),
            launch_target: launch_target.clone(),
            accept_eula: input.accept_eula,
        },
    ) {
        Ok(created) => created,
        Err(err) => {
            if let Err(rm_err) = fs::remove_dir_all(&server_dir) {
                AppLogger::warn(
                    "server",
                    format!(
                        "初始化失敗後清理殘留資料夾失敗 ({})：{rm_err}",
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
    );
    Ok(created)
}

/// 完整線上匯入伺服器（.mrpack 模式會平行下載所有模組資源並安裝載入器核心）。
pub fn import_server_online(
    servers_root: &Path,
    user_data_dir: &Path,
    input: &ImportServerFormInput,
) -> CoreResult<ImportServerOutcome> {
    import_server_online_with_progress(servers_root, user_data_dir, input, |_, _| {})
}

/// 完整線上匯入伺服器並透過 `on_progress(percent, message)` 回報百分比進度。
pub fn import_server_online_with_progress<F>(
    servers_root: &Path,
    user_data_dir: &Path,
    input: &ImportServerFormInput,
    on_progress: F,
) -> CoreResult<ImportServerOutcome>
where
    F: Fn(i32, &str) + Send + Sync,
{
    import_server_online_with_events(servers_root, user_data_dir, input, on_progress, |_| {})
}

/// 完整線上匯入伺服器，並透過 `on_progress` 與 `on_boot_event` 即時回報進度與初次啟動主控台輸出。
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
    let source_raw = input.source_path.trim();
    if source_raw.is_empty() {
        return Err(CoreError::validation("請先選擇 .mrpack 模組包檔案"));
    }
    let name = ServerName::parse(input.name.trim())
        .map_err(|e| CoreError::validation(format!("伺服器名稱無效：{e}")))?;
    on_progress(5, "正在讀取並解壓縮 .mrpack 覆寫檔...");
    let (imported, manifest) =
        ServerImportWorkflow::prepare_from_mrpack(servers_root, Path::new(source_raw), &name)?;

    let finish_res: CoreResult<usize> = (|| {
        on_progress(20, "正在平行下載 .mrpack 模組資源...");
        let downloaded_count =
            ServerImportWorkflow::download_mrpack_files(&manifest, &imported.server_dir)?;

        if manifest.loader_type.descriptor().supports_creation {
            on_progress(55, "正在驗證 Java 並安裝載入器核心...");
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
                    "匯入 .mrpack 後寫入 user_jvm_args.txt 失敗",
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
            );
        }
        Ok(downloaded_count)
    })();

    let downloaded_count = match finish_res {
        Ok(count) => count,
        Err(err) => {
            if let Err(rerr) = ServerRegistryStore::new(servers_root)
                .remove_by_name(imported.config.name().as_str())
            {
                msm_infra::AppLogger::warn(
                    "import",
                    format!("MRPack 匯入失敗後清理清單登記失敗：{rerr}"),
                );
            }
            if imported.server_dir.is_dir()
                && let Err(rerr) = std::fs::remove_dir_all(&imported.server_dir)
            {
                msm_infra::AppLogger::warn(
                    "import",
                    format!(
                        "MRPack 匯入失敗後清理暫存目錄失敗 ({})：{rerr}",
                        imported.server_dir.display()
                    ),
                );
            }
            return Err(err);
        }
    };

    let mut extra_notes: Vec<String> = Vec::new();
    if manifest.loader_type.descriptor().supports_creation {
        on_progress(96, "正在執行 .mrpack 初始化啟動驗證...");
        let eula_accepted = msm_infra::loaders::is_eula_accepted(&imported.server_dir);
        if eula_accepted {
            match verify_server_initial_boot_with_events(
                servers_root,
                user_data_dir,
                imported.config.name().as_str(),
                &imported.server_dir,
                |msg| on_progress(98, msg),
                &mut on_boot_event,
            ) {
                Ok(report) => {
                    if !report.verified_ready {
                        AppLogger::warn(
                            "import",
                            format!(
                                "MRPack 初始化驗證未就緒（已保留檔案供檢查）：{} — {}",
                                imported.config.name().as_str(),
                                report.summary
                            ),
                        );
                    }
                    extra_notes.push(report.summary);
                }
                Err(err) => {
                    let msg = format!("初始化啟動驗證失敗（已保留檔案供檢查）：{err}");
                    AppLogger::warn_with_detail("import", &msg, &err);
                    extra_notes.push(msg);
                }
            }
        } else {
            extra_notes.push(
                "尚未同意 EULA（eula.txt），已略過自動初始化啟動驗證；請先同意 EULA 後於監控頁啟動檢查"
                    .to_owned(),
            );
        }
    }

    let (source_removed, transfer_note) = if input.transfer_mode == ImportTransferMode::Move {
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
        Some(combined_note.join("；"))
    };
    Ok(ImportServerOutcome {
        server_name: imported.config.name().as_str().to_owned(),
        server_dir: imported.server_dir,
        loader_display: manifest.loader_type.descriptor().display_name.to_owned(),
        minecraft_version: manifest.minecraft_version.as_str().to_owned(),
        pending_mrpack_files: manifest.files.len().saturating_sub(downloaded_count),
        source_removed,
        transfer_note: final_note,
    })
}

/// 執行伺服器核心一鍵安全升級（驗證 Java、強制備份、下載新核心、驗證完整性、失敗自動回復）。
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
    let parsed_mc = MinecraftVersion::parse(target_mc.trim())
        .map_err(|e| CoreError::validation(format!("目標 Minecraft 版本無效：{e}")))?;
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

/// 依 Minecraft 版本自動偵測本機最相容的 Java 執行檔路徑與提示文字（快取未命中時自動補抓單筆 Mojang 官方 JSON）。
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
    if let Some(req) = required {
        if let Some(matched) = runtimes.iter().find(|rt| rt.major_version == req) {
            let ver = if matched.detailed_version.is_empty() {
                format!("Java {}", matched.major_version)
            } else {
                matched.detailed_version.clone()
            };
            let hint = format!("需要 Java {req} · 本機已就緒 ({ver})");
            return Ok((matched.path.clone(), hint));
        }
        return Err(CoreError::validation(format!(
            "缺少 Java {req} · 請至左側「Java 管理」安裝或手動瀏覽指定"
        )));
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
                "無法自 Mojang 官方 JSON 確認 MC {mc_version} 所需 Java 主版本，暫時挑選偵測到的第一個 Java ({ver})，請確認相容性"
            ),
        );
        return Ok((
            first.path.clone(),
            format!("⚠️ 無法確認官方 Java 需求，暫選 {ver}（請確認是否相容）"),
        ));
    }
    Err(CoreError::validation(
        "未偵測到本機 Java，請至左側「Java 管理」安裝或手動瀏覽指定",
    ))
}

/// 依目前 Minecraft 版本、自訂 Java 路徑、記憶體與載入器，產生即時 Java 需求提示與系統推薦 JVM 參數預覽。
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

    let trimmed_java = java_path.trim();
    // 推薦 JVM 參數一律以 MC 版本官方所需 Java 為準；僅在尚未取得官方需求時才退回手動指定之 Java 版本
    let (recommended_major, java_hint) = if !trimmed_java.is_empty() {
        let matched = runtimes
            .iter()
            .find(|rt| rt.path.eq_ignore_ascii_case(trimmed_java));
        match (required, matched) {
            (Some(req), Some(rt)) if rt.major_version == req => (
                Some(req),
                format!("需要 Java {req} · 已指定 (Java {})", rt.major_version),
            ),
            (Some(req), Some(rt)) => (
                Some(req),
                format!(
                    "需要 Java {req} · 目前指定為 Java {}（建議使用 Java {req}，可點「自動偵測」切換）",
                    rt.major_version
                ),
            ),
            (Some(req), None) => (Some(req), format!("需要 Java {req} · 已自訂 Java 路徑")),
            (None, Some(rt)) => (
                Some(rt.major_version),
                format!("已指定 Java {}", rt.major_version),
            ),
            (None, None) => (None, "已自訂 Java 路徑".to_owned()),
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
                format!("需要 Java {req} · 本機已就緒 ({ver})，留空將自動使用"),
            )
        } else {
            (
                Some(req),
                format!("缺少 Java {req} · 請至「Java 管理」安裝或手動瀏覽指定"),
            )
        }
    } else if !mc_version.trim().is_empty() {
        (None, "正在取得此版本官方 Java 需求...".to_owned())
    } else {
        (None, "留空將自動偵測並使用本機相容 Java".to_owned())
    };

    let rec_args =
        JvmOptionPolicy::recommend_gc_args(memory_max_mb, recommended_major, loader, None);
    let gc_mode = if rec_args
        .iter()
        .any(|a| a.eq_ignore_ascii_case("-XX:+UseZGC"))
    {
        "Java 21+ 推薦 ZGC"
    } else if recommended_major.is_some() {
        "Java 8–17 推薦 G1GC (Aikar's Flags)"
    } else {
        "預設推薦 G1GC (Aikar's Flags)"
    };
    let preview = format!("{gc_mode}：{}", rec_args.join(" "));
    (java_hint, preview)
}

/// 組合系統推薦 JVM 參數與使用者自訂參數（自動去重並套用安全過濾）。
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

/// 依 Mojang 官方版本 JSON 快取解析所需 Java 主版本（僅讀快取，絕不發起網路請求）。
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

/// 依 Mojang 官方版本 JSON 快取解析所需 Java 主版本（絕不以 MC 版號硬猜）。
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
                format!("查詢 Minecraft {trimmed} 官方 Java 需求失敗"),
                &err,
            );
            None
        }
    }
}

/// 建立伺服器後初次啟動初始化驗證結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitialBootVerification {
    /// 是否偵測到伺服器成功就緒（Done (...)）並平順停止。
    pub verified_ready: bool,
    /// 給使用者的摘要說明。
    pub summary: String,
}

/// 檢查本機是否已安裝符合指定主版本的有效 64 位元 Java 執行檔（精確比對主版本）。
pub fn has_exact_java_runtime(user_data_dir: &Path, required_major: u32) -> bool {
    let cache_dir = user_data_dir.join("Cache").join("versions");
    let detected = JavaRuntimeDetector::with_system_defaults(cache_dir)
        .detect_all()
        .unwrap_or_default();
    detected.iter().any(|rt| {
        rt.major_version == required_major && rt.is_64_bit && Path::new(&rt.path).is_file()
    })
}

/// 初始化啟動驗證期間推送給 UI 的事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitBootEvent {
    /// 已進入初次啟動驗證階段（UI 可自動切換至監控頁並鎖定操作）。
    Started {
        server_name: String,
        server_dir: PathBuf,
    },
    /// 階段提示訊息更新。
    Stage(String),
    /// 新收到的主控台輸出行（stdout / stderr）。
    ConsoleLines(Vec<String>),
    /// 驗證結束（已就緒並停止、逾時已終止或提前結束）。
    Finished {
        verified_ready: bool,
        summary: String,
    },
}

const INIT_LOG_TAIL_RING_CAP: usize = 60;
const INIT_LOG_TAIL_FORMAT_LINES: usize = 30;
const INIT_LOG_TAIL_MAX_BYTES: usize = 4096;

/// 將初始化失敗時的尾端主控台輸出整理為 UTF-8 安全的精簡診斷文字。
pub fn format_init_failure_tail(
    lines: &VecDeque<String>,
    max_lines: usize,
    max_bytes: usize,
) -> String {
    if lines.is_empty() || max_lines == 0 || max_bytes == 0 {
        return "（無主控台輸出）".to_owned();
    }
    let skip = lines.len().saturating_sub(max_lines);
    let mut joined = lines
        .iter()
        .skip(skip)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n");
    if joined.len() > max_bytes {
        let mut start = joined.len() - max_bytes;
        while start < joined.len() && !joined.is_char_boundary(start) {
            start += 1;
        }
        joined = format!("...(已截斷前段)\n{}", &joined[start..]);
    }
    joined
}

fn push_init_tail(tail: &mut VecDeque<String>, lines: &[String]) {
    for line in lines {
        if tail.len() >= INIT_LOG_TAIL_RING_CAP {
            tail.pop_front();
        }
        tail.push_back(line.clone());
    }
}

/// 匯入伺服器同意 EULA 後補跑初始化：若缺少核心結構先安裝載入器並寫入啟動腳本，再執行啟動就緒驗證。
pub fn finalize_imported_server_init<F>(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
    server_dir: &Path,
    on_progress: F,
) -> CoreResult<InitialBootVerification>
where
    F: Fn(i32, &str) + Send + Sync,
{
    finalize_imported_server_init_with_events(
        servers_root,
        user_data_dir,
        server_name,
        server_dir,
        on_progress,
        |_| {},
    )
}

/// 匯入伺服器同意 EULA 後補跑初始化並透過 `on_boot_event` 即時串流初次啟動主控台輸出。
pub fn finalize_imported_server_init_with_events<F, E>(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
    server_dir: &Path,
    on_progress: F,
    mut on_boot_event: E,
) -> CoreResult<InitialBootVerification>
where
    F: Fn(i32, &str) + Send + Sync,
    E: FnMut(InitBootEvent) + Send + Sync,
{
    let store = ServerRegistryStore::new(servers_root);
    let cfg = store
        .find_by_str(server_name)?
        .ok_or_else(|| CoreError::validation(format!("找不到伺服器：{server_name}")))?;
    let loader = cfg.loader_type();
    if loader.descriptor().supports_creation
        && !msm_infra::loaders::ServerIntegrityService::inspect(server_dir, loader).is_valid
    {
        on_progress(15, "正在驗證 Java 並補裝載入器核心結構...");
        let (java_exe, java_major) = resolve_java_exe_for_mc(
            user_data_dir,
            cfg.minecraft_version().as_str(),
            cfg.java_path(),
        )?;
        let launch_target = LoaderInstallerService::install_loader_with_progress(
            server_dir,
            loader,
            cfg.minecraft_version().as_str(),
            cfg.loader_version(),
            &java_exe,
            |inst_pct, inst_msg| {
                let mapped = 15 + ((inst_pct.clamp(0, 100) * 60) / 100);
                on_progress(mapped, inst_msg);
            },
        )?;
        let eff_min = resolve_effective_min_memory_mb(cfg.memory_min_mb(), cfg.memory_max_mb());
        let java_exe_text = java_exe.to_string_lossy();
        if loader.descriptor().uses_user_jvm_args_file
            && let Err(err) = StartScriptWriter::write_user_jvm_args(
                server_dir,
                cfg.memory_max_mb(),
                cfg.memory_min_mb(),
                cfg.jvm_args(),
                loader,
                Some(java_major),
            )
        {
            AppLogger::warn_with_detail(
                "import",
                "匯入補裝核心後寫入 user_jvm_args.txt 失敗",
                &err,
            );
        }
        StartScriptWriter::write_start_bat(
            server_dir,
            &msm_infra::config::StartScriptParams {
                launch_target: &launch_target,
                memory_max_mb: cfg.memory_max_mb(),
                memory_min_mb: eff_min,
                java_path: &java_exe_text,
                jvm_args: cfg.jvm_args(),
                loader,
                java_major: Some(java_major),
            },
        )?;
        cleanup_legacy_startup_scripts(
            server_dir,
            &launch_target,
            eff_min,
            cfg.memory_max_mb(),
            cfg.jvm_args(),
        );
    }

    on_progress(80, "正在執行初次啟動驗證...");
    verify_server_initial_boot_with_events(
        servers_root,
        user_data_dir,
        server_name,
        server_dir,
        |msg| {
            on_progress(92, msg);
        },
        &mut on_boot_event,
    )
}

static ACTIVE_INIT_VERIFICATIONS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// 回報目前是否正在執行伺服器初次啟動初始化驗證（防止關窗強殺留下半套檔案）。
pub fn has_active_init_verification() -> bool {
    ACTIVE_INIT_VERIFICATIONS.load(std::sync::atomic::Ordering::Acquire) > 0
}

struct InitVerificationGuard;

impl InitVerificationGuard {
    fn acquire() -> Self {
        ACTIVE_INIT_VERIFICATIONS.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        Self
    }
}

impl Drop for InitVerificationGuard {
    fn drop(&mut self) {
        ACTIVE_INIT_VERIFICATIONS.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

/// 執行伺服器初次啟動初始化驗證（等待 `"Done ("` / `"Done in "` 後平順停止）。
pub fn verify_server_initial_boot<F>(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
    server_dir: &Path,
    on_stage: F,
) -> CoreResult<InitialBootVerification>
where
    F: FnMut(&str) + Send + Sync,
{
    verify_server_initial_boot_with_events(
        servers_root,
        user_data_dir,
        server_name,
        server_dir,
        on_stage,
        |_| {},
    )
}

/// 執行伺服器初次啟動初始化驗證，即時推送主控台輸出事件並於失敗／逾時記錄尾端診斷輸出。
pub fn verify_server_initial_boot_with_events<F, E>(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
    server_dir: &Path,
    mut on_stage: F,
    mut on_boot_event: E,
) -> CoreResult<InitialBootVerification>
where
    F: FnMut(&str) + Send + Sync,
    E: FnMut(InitBootEvent) + Send + Sync,
{
    let _init_guard = InitVerificationGuard::acquire();
    let stage_msg = "正在檢查通訊埠並初次啟動伺服器以初始化檔案...";
    on_stage(stage_msg);
    crate::monitor_view::ServerMonitorSession::check_port_available(server_dir)?;
    on_boot_event(InitBootEvent::Started {
        server_name: server_name.to_owned(),
        server_dir: server_dir.to_path_buf(),
    });
    on_boot_event(InitBootEvent::Stage(stage_msg.to_owned()));

    let mut session = crate::monitor_view::ServerMonitorSession::new(
        server_name.to_owned(),
        server_dir.to_path_buf(),
    );
    if let Err(err) = session.start_server(servers_root, user_data_dir) {
        AppLogger::warn_with_detail(
            "init",
            format!("初始化啟動伺服器失敗（{server_name}）"),
            &err,
        );
        on_boot_event(InitBootEvent::Finished {
            verified_ready: false,
            summary: format!("啟動失敗：{err}"),
        });
        return Err(err);
    }

    let mut tail_lines: VecDeque<String> = VecDeque::with_capacity(INIT_LOG_TAIL_RING_CAP);
    let boot_deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
    let mut ready_detected = false;
    while std::time::Instant::now() < boot_deadline {
        let delta = session.poll_process_detailed(user_data_dir);
        if !delta.raw_output_lines.is_empty() {
            push_init_tail(&mut tail_lines, &delta.raw_output_lines);
            on_boot_event(InitBootEvent::ConsoleLines(delta.raw_output_lines));
        }
        if session.is_ready() {
            ready_detected = true;
            break;
        }
        if !session.is_running() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }

    if ready_detected {
        let stop_msg = "伺服器已就緒，正在平順停止以完成初始化...";
        on_stage(stop_msg);
        on_boot_event(InitBootEvent::Stage(stop_msg.to_owned()));
        if let Err(err) = session.stop_server() {
            AppLogger::warn_with_detail(
                "init",
                format!("初始化驗證送出 stop 指令失敗（{server_name}）"),
                &err,
            );
        }
        let stop_deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while session.is_running() && std::time::Instant::now() < stop_deadline {
            let delta = session.poll_process_detailed(user_data_dir);
            if !delta.raw_output_lines.is_empty() {
                push_init_tail(&mut tail_lines, &delta.raw_output_lines);
                on_boot_event(InitBootEvent::ConsoleLines(delta.raw_output_lines));
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        if session.is_running() {
            let pre_kill_delta = session.poll_process_detailed(user_data_dir);
            if !pre_kill_delta.raw_output_lines.is_empty() {
                push_init_tail(&mut tail_lines, &pre_kill_delta.raw_output_lines);
                on_boot_event(InitBootEvent::ConsoleLines(pre_kill_delta.raw_output_lines));
            }
            let kill_res = session.force_kill(user_data_dir);
            let final_delta = session.poll_process_detailed(user_data_dir);
            if !final_delta.raw_output_lines.is_empty() {
                push_init_tail(&mut tail_lines, &final_delta.raw_output_lines);
                on_boot_event(InitBootEvent::ConsoleLines(final_delta.raw_output_lines));
            }
            if let Err(err) = kill_res {
                let tail = format_init_failure_tail(
                    &tail_lines,
                    INIT_LOG_TAIL_FORMAT_LINES,
                    INIT_LOG_TAIL_MAX_BYTES,
                );
                AppLogger::error_with_detail(
                    "init",
                    format!(
                        "初始化驗證就緒後強制終止伺服器失敗（{server_name}）｜最後輸出：\n{tail}"
                    ),
                    &err,
                );
            }
        }
        if session.is_running() {
            let tail = format_init_failure_tail(
                &tail_lines,
                INIT_LOG_TAIL_FORMAT_LINES,
                INIT_LOG_TAIL_MAX_BYTES,
            );
            AppLogger::error(
                "init",
                format!(
                    "初始化驗證後仍有伺服器行程無法終止（{server_name}），請至監控頁或工作管理員手動確認｜最後輸出：\n{tail}"
                ),
            );
            let summary =
                "伺服器已就緒，但初始化結束後未能確認停止行程，請檢查監控視窗或手動結束 Java 行程"
                    .to_owned();
            on_boot_event(InitBootEvent::Finished {
                verified_ready: false,
                summary: summary.clone(),
            });
            return Ok(InitialBootVerification {
                verified_ready: false,
                summary,
            });
        }
        let summary = "已完成初次啟動初始化並驗證伺服器可正常啟動".to_owned();
        on_boot_event(InitBootEvent::Finished {
            verified_ready: true,
            summary: summary.clone(),
        });
        return Ok(InitialBootVerification {
            verified_ready: true,
            summary,
        });
    }

    if session.is_running() {
        let pre_kill_delta = session.poll_process_detailed(user_data_dir);
        if !pre_kill_delta.raw_output_lines.is_empty() {
            push_init_tail(&mut tail_lines, &pre_kill_delta.raw_output_lines);
            on_boot_event(InitBootEvent::ConsoleLines(pre_kill_delta.raw_output_lines));
        }
        let kill_res = session.force_kill(user_data_dir);
        let final_delta = session.poll_process_detailed(user_data_dir);
        if !final_delta.raw_output_lines.is_empty() {
            push_init_tail(&mut tail_lines, &final_delta.raw_output_lines);
            on_boot_event(InitBootEvent::ConsoleLines(final_delta.raw_output_lines));
        }
        let tail = format_init_failure_tail(
            &tail_lines,
            INIT_LOG_TAIL_FORMAT_LINES,
            INIT_LOG_TAIL_MAX_BYTES,
        );
        let summary = match kill_res {
            Ok(()) => {
                AppLogger::warn(
                    "init",
                    format!(
                        "初始化啟動逾時（{server_name}，超過 180 秒尚未就緒，已強制終止）｜最後輸出：\n{tail}"
                    ),
                );
                "初次啟動初始化逾時（超過 180 秒尚未就緒），請於監控視窗檢查日誌".to_owned()
            }
            Err(err) => {
                AppLogger::error_with_detail(
                    "init",
                    format!(
                        "初次啟動逾時後強制停止伺服器失敗（{server_name}）｜最後輸出：\n{tail}"
                    ),
                    &err,
                );
                "初次啟動初始化逾時（超過 180 秒尚未就緒），且無法確認停止行程，請手動結束 Java 行程"
                    .to_owned()
            }
        };
        on_boot_event(InitBootEvent::Finished {
            verified_ready: false,
            summary: summary.clone(),
        });
        return Ok(InitialBootVerification {
            verified_ready: false,
            summary,
        });
    }

    let tail = format_init_failure_tail(
        &tail_lines,
        INIT_LOG_TAIL_FORMAT_LINES,
        INIT_LOG_TAIL_MAX_BYTES,
    );
    AppLogger::warn(
        "init",
        format!("初始化啟動提前結束（{server_name}，已保留伺服器檔案供檢查）｜最後輸出：\n{tail}"),
    );
    let summary =
        "伺服器結構已建立，但初次啟動提前結束；請檢視監控主控台或 logs/latest.log 錯誤訊息"
            .to_owned();
    on_boot_event(InitBootEvent::Finished {
        verified_ready: false,
        summary: summary.clone(),
    });
    Ok(InitialBootVerification {
        verified_ready: false,
        summary,
    })
}

/// 完整線上建立伺服器並執行初次啟動初始化驗證。
pub fn create_server_online_and_verify<F>(
    servers_root: &Path,
    user_data_dir: &Path,
    input: &CreateServerFormInput,
    on_stage: F,
) -> CoreResult<(CreateServerResult, InitialBootVerification)>
where
    F: FnMut(&str) + Send + Sync,
{
    create_server_online_and_verify_with_events(
        servers_root,
        user_data_dir,
        input,
        on_stage,
        |_| {},
    )
}

/// 完整線上建立伺服器並執行初次啟動初始化驗證，即時推送主控台輸出事件。
pub fn create_server_online_and_verify_with_events<F, E>(
    servers_root: &Path,
    user_data_dir: &Path,
    input: &CreateServerFormInput,
    mut on_stage: F,
    mut on_boot_event: E,
) -> CoreResult<(CreateServerResult, InitialBootVerification)>
where
    F: FnMut(&str) + Send + Sync,
    E: FnMut(InitBootEvent) + Send + Sync,
{
    let accept_eula = input.accept_eula;
    on_stage("步驟 1/3：正在驗證 Java 並下載安裝載入器核心...");
    let on_stage_ref = std::sync::Mutex::new(&mut on_stage);
    let created =
        create_server_online_with_progress(servers_root, user_data_dir, input, |pct, msg| {
            if let Ok(mut guard) = on_stage_ref.lock() {
                guard(&format!("步驟 1/3（{pct}%）：{msg}"));
            }
        })?;

    if !accept_eula {
        return Ok((
            created,
            InitialBootVerification {
                verified_ready: false,
                summary: "尚未勾選同意 EULA，已略過初次啟動初始化驗證".to_owned(),
            },
        ));
    }

    on_stage("步驟 2/3：正在初次啟動伺服器以初始化檔案並確認可正常啟動...");
    let report = verify_server_initial_boot_with_events(
        servers_root,
        user_data_dir,
        created.config.name().as_str(),
        &created.server_dir,
        |stage| {
            if stage.starts_with("伺服器已就緒") {
                on_stage(&format!("步驟 3/3：{stage}"));
            } else {
                on_stage(&format!("步驟 2/3：{stage}"));
            }
        },
        &mut on_boot_event,
    )?;
    Ok((created, report))
}

/// 重新偵測單一已登記伺服器的核心載入器與 Minecraft 版本並寫回 servers.json。
pub fn redetect_single_server(servers_root: &Path, server_name: &str) -> CoreResult<ServerConfig> {
    let store = ServerRegistryStore::new(servers_root);
    let existing = require_server_config(&store, server_name)?;
    let server_dir = Path::new(existing.path());
    if !server_dir.is_dir() {
        return Err(CoreError::validation("重新偵測失敗：伺服器目錄不存在"));
    }

    let detected = ServerInspector::inspect_directory(server_dir);
    let has_valid = detected.launch_target.is_some()
        || detected.loader_type != LoaderKind::Unknown
        || server_dir
            .join(ServerDefaults::SERVER_PROPERTIES_FILE)
            .is_file();
    if !has_valid {
        return Err(CoreError::validation(
            "重新偵測失敗：目錄不包含有效的 Minecraft 伺服器檔案",
        ));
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

/// 掃描伺服器存放區域。
pub fn scan_servers_directory(servers_root: &Path) -> CoreResult<ServerScanReport> {
    ServerInspector::scan_servers_root(servers_root)
}
