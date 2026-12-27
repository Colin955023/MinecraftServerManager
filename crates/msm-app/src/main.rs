#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! msm-app：MinecraftServerManager 桌面程式進入點。

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

mod handlers;
mod ui_helpers;
mod ui_sync_mods;
mod ui_sync_monitor;
mod ui_sync_servers;
use ui_helpers::{
    format_backup_schedule_status, open_directory_in_explorer, to_empty_model, to_model,
    to_slint_color, to_string_model, to_ui_server_item,
};
use ui_sync_mods::*;
use ui_sync_monitor::*;
use ui_sync_servers::*;

use msm_app::app_shell::{AppShellState, NavPage, SINGLE_INSTANCE_MUTEX_NAME, ToastSeverity};
use msm_app::java_and_settings::{
    JavaCandidateRow, UpdateCheckStatus, check_java_updates_winget, detect_java_runtimes,
    download_and_apply_update, fetch_latest_release_status, install_java_major_with_vendor,
    uninstall_java_package, upgrade_java_package,
};
use msm_app::mods_page::{
    ModInstallQueue, batch_set_mods_enabled, check_modrinth_updates_for_selection,
    delete_server_mod, export_server_mods_to_file, install_modrinth_version,
    list_modrinth_project_versions_with_deps, scan_server_mods, search_modrinth_paged,
    toggle_server_mod,
};
use msm_app::monitor_view::{
    MonitorPollDelta, PlayerListKind, ServerMonitorSession, add_player_to_list,
    build_player_roster, delete_crash_report, list_crash_reports, load_player_lists_summary,
    read_crash_report, read_server_bind_endpoint, remove_player_from_list,
};
use msm_app::server_pages::{
    AdvancedPropertyEntry, CreateServerFormInput, ImportServerFormInput, ImportSourceKind,
    InitBootEvent, ServerPropertiesForm, apply_advanced_property_entries_to_raw,
    auto_detect_java_for_mc, build_advanced_property_entries,
    combine_recommended_and_custom_jvm_args, create_backup_with_mode,
    create_server_online_and_verify_with_events, default_server_name_for, delete_server,
    delete_server_backup, delete_server_backups_for, fetch_loader_versions_for_mc_cached,
    fetch_mc_versions_for_loader_cached, finalize_imported_server_init_with_events,
    get_server_backup_files_if_any, import_server_online_with_events, list_servers_with_size_cache,
    load_properties_text, loader_from_index, preview_java_and_recommended_jvm,
    prewarm_version_caches, relocate_servers_root, restore_server_backup, save_properties_text,
    try_read_cached_loader_versions, try_read_cached_mc_versions, update_server_settings,
    upgrade_server_core,
};
use msm_app::server_pages::{
    UpdateServerSettingsInput, redetect_single_server, save_server_backup_path,
    scan_servers_directory,
};
use msm_app::theme::{DEFAULT_ACCENT_HEX, ResolvedTheme, ThemeMode};
use msm_core::{RunningServerRegistryPort, ScheduledBackupPolicy};
use msm_domain::LoaderKind;
use msm_infra::loaders::consolidate_all_legacy_loader_caches;
use msm_infra::mods::ModListExportFormat;
use msm_infra::servers::{ImportTransferMode, suggest_import_server_name};
use msm_infra::updater::{AppUpdateService, AvailableUpdateInfo};
use msm_infra::{AppLogger, RuntimePaths, ServerRegistryStore};
use msm_infra::{NetworkFilterMode, NetworkProbeService};
use msm_win32::copy_text_to_clipboard;
use msm_win32::{
    RectPx, SingleInstanceGuard, SystemSoundKind, WindowResizeEdge, WindowVisualCapabilities,
    apply_process_mitigations, apply_window_icon_from_resource, apply_window_placement,
    apply_window_visual_style, begin_window_drag, begin_window_resize, close_window,
    compute_initial_window_bounds, confirm_yes_no, enumerate_displays, get_window_dpi_scale,
    get_window_normal_placement, get_window_rect_px, is_system_dark_mode, is_window_maximized,
    is_window_minimized, load_icon_rgba_from_resource, minimize_window, monitor_scale_for_rect,
    notify_existing_instance, pick_folder, pick_open_file, pick_save_file, play_system_sound,
    primary_display, restore_and_focus_window, set_current_process_eco_qos, show_error_message_box,
    spawn_wakeup_listener, toggle_maximize_window,
};

const SINGLE_INSTANCE_WAKEUP_PIPE: &str = r"\\.\pipe\MinecraftServerManager_Wakeup_v3";
static UPDATE_CHECK_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static NETWORK_PROBE_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static NETWORK_PROBE_PENDING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static MODS_QUEUE_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static SERVER_SIZE_SCAN_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static SERVER_RUNTIME_REFRESH_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static MONITOR_META_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static MONITOR_META_PENDING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static EDIT_JVM_PREVIEW_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static EDIT_JVM_PREVIEW_PENDING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static BACKUP_LIST_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static BACKUP_LIST_PENDING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static CREATE_JVM_PREVIEW_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static CREATE_JVM_PREVIEW_PENDING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static QUEUE_COMPAT_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static QUEUE_COMPAT_PENDING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static MODS_SCAN_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static MODS_SCAN_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct AtomicFlagGuard(&'static std::sync::atomic::AtomicBool);

impl Drop for AtomicFlagGuard {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

struct PendingLiveBackup {
    server_name: String,
    root: PathBuf,
    user_dir: PathBuf,
    retention: u32,
    deadline: std::time::Instant,
    fell_back_save_all: bool,
    scheduled_key: Option<String>,
    coordinator: msm_core::LiveBackupCoordinator,
}

impl PendingLiveBackup {
    fn new(
        server_name: String,
        root: PathBuf,
        user_dir: PathBuf,
        retention: u32,
        scheduled_key: Option<String>,
    ) -> (Self, Vec<&'static str>) {
        let mut coordinator = msm_core::LiveBackupCoordinator::new(Duration::from_secs(30));
        let mut cmds = Vec::with_capacity(2);
        if let Ok(pause_cmd) = coordinator.begin_pause_save() {
            cmds.push(pause_cmd);
        }
        if let Ok(flush_cmd) = coordinator.begin_flush_save() {
            cmds.push(flush_cmd);
        }
        let job = Self {
            server_name,
            root,
            user_dir,
            retention,
            deadline: std::time::Instant::now() + coordinator.save_timeout(),
            fell_back_save_all: false,
            scheduled_key,
            coordinator,
        };
        (job, cmds)
    }
}

type ModsListCacheEntry = (
    String,
    msm_app::mods_page::ModTargetServer,
    Vec<msm_infra::mods::InstalledModInfo>,
);

thread_local! {
    static MODS_ITEMS_MODEL: RefCell<Option<Rc<VecModel<UiModItem>>>> = const { RefCell::new(None) };
    static MODS_LIST_CACHE: RefCell<Option<ModsListCacheEntry>> = const { RefCell::new(None) };
    static CREATE_CATALOG_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static CREATE_JVM_PREVIEW_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static EDIT_JVM_PREVIEW_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static BACKUP_LIST_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static MONITOR_META_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static MODRINTH_SEARCH_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static MONITOR_FILTER_TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
    static PLAYER_REFRESH_TIMER_600: RefCell<Option<Timer>> = const { RefCell::new(None) };
    static PLAYER_REFRESH_TIMER_1500: RefCell<Option<Timer>> = const { RefCell::new(None) };
    static INSTANCE_GUARD: RefCell<Option<SingleInstanceGuard>> = const { RefCell::new(None) };
    static SKIP_SAVE_ON_CLOSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SHUTDOWN_IN_FLIGHT_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static CLOSE_CONFIRMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static WINDOW_PLACEMENT_SAVED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MODS_UPDATE_CANDIDATES_CACHE: RefCell<(String, Vec<msm_app::mods_page::ModUpdateCandidate>)> =
        const { RefCell::new((String::new(), Vec::new())) };
    static MODS_FILTER_DEBOUNCE_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static PENDING_LIVE_BACKUPS: RefCell<Vec<PendingLiveBackup>> = const { RefCell::new(Vec::new()) };
    static ACTIVE_LIVE_BACKUPS: RefCell<std::collections::HashSet<String>> =
        RefCell::new(std::collections::HashSet::new());
    static PENDING_SAVE_ON_RETRY: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{
    ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, Timer,
    TimerMode, VecModel,
};

slint::include_modules!();

enum PendingConfirmAction {
    DeleteServer {
        name: String,
        delete_files: bool,
    },
    DeleteServerBackups {
        server_name: String,
        backup_dir: PathBuf,
    },
    DeleteMods {
        dir: PathBuf,
        file_names: Vec<String>,
    },
    RestoreBackup {
        server_name: String,
        file_name: String,
    },
    DeleteBackup {
        server_name: String,
        file_name: String,
    },
    DeleteCrashReport {
        dir: PathBuf,
        file_name: String,
    },
    ForceKillMonitorServer,
    ResetCreateForm,
    ResetAccentColor,
    ApplyUiScaleAndRestart {
        percent: Option<u32>,
        previous_index: i32,
    },
    ShutdownWithRunningServers,
    ConfirmForceKillShutdown,
    EnterTrialMode,
    CloseTrialMode,
    OpenJavaPageForInstall {
        required_major: u32,
    },
    PromptAppUpdate {
        release_page_url: String,
    },
    TerminateOrphanServers {
        orphans: Vec<msm_core::TrackedServerProcess>,
    },
}

fn send_command_to_running_session(
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
    bg_monitors: &Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
    server_name: &str,
    cmd: &str,
) -> bool {
    if let Some(session) = monitor.borrow_mut().as_mut()
        && session.server_name().eq_ignore_ascii_case(server_name)
        && session.is_running()
    {
        return session.send_command(cmd).is_ok();
    }
    let key = server_name.to_ascii_lowercase();
    if let Some(session) = bg_monitors.borrow_mut().get_mut(&key)
        && session.is_running()
    {
        return session.send_command(cmd).is_ok();
    }
    false
}

fn is_server_running_in_monitors(
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
    bg_monitors: &Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
    server_name: &str,
) -> bool {
    monitor
        .borrow()
        .as_ref()
        .is_some_and(|s| s.server_name().eq_ignore_ascii_case(server_name) && s.is_running())
        || bg_monitors
            .borrow()
            .get(&server_name.to_ascii_lowercase())
            .is_some_and(ServerMonitorSession::is_running)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let force_software = args.iter().any(|a| a == "--force-software");
    let smoke_test = args.iter().any(|a| a == "--smoke-test");

    if force_software {
        // Safety: 程式啟動最前端、尚未建立任何執行緒時設定渲染後端環境變數。
        unsafe {
            std::env::set_var("SLINT_BACKEND", "winit-software");
        }
    }

    let mitigations = apply_process_mitigations();
    if !mitigations.no_remote_images || !mitigations.disable_extension_points {
        eprintln!(
            "部分行程安全性緩解措施未套用：no_remote_images={}, disable_extension_points={}",
            mitigations.no_remote_images, mitigations.disable_extension_points
        );
    }
    if let Ok(current_exe) = std::env::current_exe() {
        AppUpdateService::cleanup_stale_backup(&current_exe);
    }

    let instance_guard = if !smoke_test {
        match SingleInstanceGuard::try_acquire(SINGLE_INSTANCE_MUTEX_NAME) {
            Ok(Some(guard)) => Some(guard),
            Ok(None) => {
                notify_existing_instance(SINGLE_INSTANCE_WAKEUP_PIPE);
                return;
            }
            Err(_) => None,
        }
    } else {
        None
    };
    INSTANCE_GUARD.with(|cell| {
        *cell.borrow_mut() = instance_guard;
    });

    let backend_name = if force_software
        || std::env::var("SLINT_BACKEND")
            .map(|v| v.contains("software"))
            .unwrap_or(false)
    {
        "Software Renderer（備援）"
    } else {
        "FemtoVG（硬體優先）"
    };

    let caps = WindowVisualCapabilities::detect_current();
    let user_data_dir = match RuntimePaths::user_data_dir() {
        Ok(dir) => dir,
        Err(err) => {
            if !smoke_test {
                show_error_message_box(
                    "Minecraft 伺服器管理器啟動失敗",
                    &format!("無法解析使用者資料目錄：\n{err}"),
                );
            }
            std::process::exit(1);
        }
    };

    if std::env::var_os("SLINT_SCALE_FACTOR").is_none()
        && let Ok(settings) = msm_infra::SettingsManager::new(&user_data_dir).load()
        && let Some(scale_percent) = settings.window_preferences.ui_scale
    {
        let factor = match scale_percent {
            90 => Some("0.9"),
            100 => Some("1.0"),
            110 => Some("1.1"),
            125 => Some("1.25"),
            150 => Some("1.5"),
            _ => None,
        };
        if let Some(val) = factor {
            // Safety: 程式啟動最前端、尚未建立任何執行緒與視窗之前設定 Slint 縮放倍率。
            unsafe {
                std::env::set_var("SLINT_SCALE_FACTOR", val);
            }
        }
    }

    if !smoke_test {
        let log_dir = user_data_dir.join("Logs");
        if let Err(err) = AppLogger::init_global(&log_dir) {
            eprintln!("初始化全域日誌系統失敗 ({})：{err}", log_dir.display());
        }
        AppLogger::info(
            "startup",
            format!(
                "啟動 MinecraftServerManager v{}（Build {}，{}，資料目錄：{}）",
                env!("CARGO_PKG_VERSION"),
                caps.build_number,
                backend_name,
                user_data_dir.display()
            ),
        );
        let versions_cache_dir = user_data_dir.join("Cache").join("versions");
        consolidate_all_legacy_loader_caches(&versions_cache_dir);
        std::panic::set_hook(Box::new(|info| {
            let msg = format!("未預期異常（panic）：{info}");
            AppLogger::error("panic", &msg);
            let log_hint = AppLogger::current_log_path()
                .map(|p| format!("\n\n診斷日誌：\n{}", p.display()))
                .unwrap_or_default();
            show_error_message_box(
                "Minecraft 伺服器管理器發生錯誤",
                &format!("{msg}{log_hint}"),
            );
        }));
    }

    let shell = match AppShellState::bootstrap(&user_data_dir) {
        Ok(state) => state,
        Err(err) => {
            AppLogger::error("startup", format!("初始化主視窗狀態失敗：{err}"));
            if !smoke_test {
                show_error_message_box(
                    "Minecraft 伺服器管理器啟動失敗",
                    &format!("無法載入應用程式設定：\n{err}"),
                );
            }
            std::process::exit(1);
        }
    };

    if smoke_test {
        if let Err(err) = run_smoke_test(&shell, caps, backend_name) {
            eprintln!("smoke test error: {err}");
            std::process::exit(1);
        }
        return;
    }

    let gui_res = run_gui(shell, caps, backend_name);
    if let Err(ref err) = gui_res {
        AppLogger::error("runtime", format!("主視窗執行錯誤：{err}"));
        show_error_message_box(
            "Minecraft 伺服器管理器執行錯誤",
            &format!("視窗執行期間發生錯誤：\n{err}"),
        );
    }
    AppLogger::mark_clean_shutdown();
    if gui_res.is_err() {
        std::process::exit(1);
    }
}

fn run_smoke_test(
    shell: &AppShellState,
    caps: WindowVisualCapabilities,
    backend_name: &str,
) -> Result<(), slint::PlatformError> {
    let resolved = resolve_current_theme(shell);
    let window = MainWindow::new()?;
    attach_embedded_app_icon(&window);
    sync_static_metadata(&window, shell, backend_name);
    apply_theme_to_ui(&window, &resolved, &caps);

    // 驗證主要頁面（含匯入、監控、Java 管理）索引切換與屬性初始化
    for page in [
        NavPage::Create,
        NavPage::Manage,
        NavPage::Mods,
        NavPage::AboutPreferences,
        NavPage::Import,
        NavPage::Monitor,
        NavPage::Java,
    ] {
        window.set_active_page(page.as_index());
        assert_eq!(window.get_active_page(), page.as_index());
    }
    assert_eq!(window.get_server_count(), shell.server_count() as i32);

    // 真正顯示視窗並短暫執行事件迴圈，確保不會於啟動或渲染時閃退
    window.show()?;
    let timer = Timer::default();
    timer.start(TimerMode::SingleShot, Duration::from_millis(150), || {
        let _ = slint::quit_event_loop();
    });
    slint::run_event_loop()?;
    window.hide()?;
    Ok(())
}

fn run_gui(
    shell: AppShellState,
    caps: WindowVisualCapabilities,
    backend_name: &str,
) -> Result<(), slint::PlatformError> {
    let window = MainWindow::new()?;
    attach_embedded_app_icon(&window);
    let state = Rc::new(RefCell::new(shell));
    let monitor: Rc<RefCell<Option<ServerMonitorSession>>> = Rc::new(RefCell::new(None));
    let background_monitors: Rc<RefCell<std::collections::BTreeMap<String, ServerMonitorSession>>> =
        Rc::new(RefCell::new(std::collections::BTreeMap::new()));
    let mods_queue: Rc<RefCell<ModInstallQueue>> = Rc::new(RefCell::new(ModInstallQueue::new()));
    let mods_keyword: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
    let mods_status_filter: Rc<RefCell<i32>> = Rc::new(RefCell::new(0));
    let pending_confirm: Rc<RefCell<Option<PendingConfirmAction>>> = Rc::new(RefCell::new(None));
    let pending_update: std::sync::Arc<std::sync::Mutex<Option<AvailableUpdateInfo>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let restored_bounds: Rc<RefCell<Option<RectPx>>> = Rc::new(RefCell::new(None));

    {
        let borrowed = state.borrow();
        let resolved = resolve_current_theme(&borrowed);
        sync_static_metadata(&window, &borrowed, backend_name);
        apply_theme_to_ui(&window, &resolved, &caps);
        window.set_active_page(borrowed.active_page().as_index());
        window.set_ui_scale_index(match borrowed.ui_scale() {
            Some(90) => 1,
            Some(100) => 2,
            Some(110) => 3,
            Some(125) => 4,
            Some(150) => 5,
            _ => 0,
        });
        let sys_scale_pct =
            (msm_win32::window_layout::primary_display().scale * 100.0).round() as i32;
        window.set_system_scale_percent(sys_scale_pct.max(100));
        let total_mem_mb = msm_win32::process_safety::query_system_total_memory_mb();
        window.set_system_total_memory_mb(total_mem_mb.min(i32::MAX as u64) as i32);
        window.set_needs_initial_setup(borrowed.needs_initial_setup());
        window.set_initial_setup_path("".into());
        let initial_sound = borrowed.sound_effects_enabled();
        window.set_sound_enabled(initial_sound);
        AppLogger::info(
            "shell",
            format!(
                "主視窗初始化完成：伺服器根目錄={}，提示音效={}，啟動前自動備份={}，備份保留份數={}",
                borrowed.servers_root_path().display(),
                initial_sound,
                borrowed.settings().auto_backup_before_start,
                borrowed.settings().backup_retention_count
            ),
        );
        window.set_auto_update_enabled(borrowed.settings().auto_update_enabled);
        window.set_auto_backup_before_start(borrowed.settings().auto_backup_before_start);
        window.set_backup_retention_input(
            borrowed
                .settings()
                .backup_retention_count
                .to_string()
                .into(),
        );
    }
    refresh_server_list(&window, &state, None);

    if let Some(settings_warn) = msm_infra::config::take_settings_load_warning() {
        show_toast(
            &window,
            "設定檔損毀警告",
            &settings_warn,
            ToastSeverity::Warning,
        );
    }

    // 啟動時偵測殘留的孤兒伺服器行程並警示使用者（對齊 C#：標註備份中斷並提供強制終止／暫不處理確認）
    {
        let user_dir_orphan = state.borrow().user_data_dir().clone();
        match msm_infra::RunningServerRegistry::with_win32(&user_dir_orphan).find_orphans() {
            Ok(orphans) if !orphans.is_empty() => {
                let bullet_list = orphans
                    .iter()
                    .map(|o| format!("• {}（PID {}）", o.server_name, o.pid))
                    .collect::<Vec<_>>()
                    .join("\n");
                let interrupted_backups: Vec<String> = orphans
                    .iter()
                    .filter(|o| o.live_backup_active)
                    .map(|o| format!("「{}」", o.server_name))
                    .collect();
                let backup_note = if interrupted_backups.is_empty() {
                    String::new()
                } else {
                    format!(
                        "\n\n{}的備份中斷，自動存檔可能仍是關閉狀態，建議結束伺服器後重新啟動。",
                        interrupted_backups.join("、")
                    )
                };
                AppLogger::warn(
                    "startup",
                    format!(
                        "偵測到先前未關閉的伺服器行程：{}",
                        orphans
                            .iter()
                            .map(|o| format!(
                                "{} (PID {}, live_backup_active={})",
                                o.server_name, o.pid, o.live_backup_active
                            ))
                            .collect::<Vec<_>>()
                            .join("、")
                    ),
                );
                if !window.get_needs_initial_setup()
                    && !window.get_confirm_visible()
                    && pending_confirm.borrow().is_none()
                {
                    let message = format!(
                        "偵測到上次程式未正常結束時遺留的伺服器行程，仍在背景執行且無法從本程式控制：\n{bullet_list}\n\n強制終止可能導致尚未寫入的世界資料遺失；若暫不處理，這些伺服器在行程結束前無法再次啟動。{backup_note}"
                    );
                    *pending_confirm.borrow_mut() =
                        Some(PendingConfirmAction::TerminateOrphanServers { orphans });
                    show_confirm(
                        &window,
                        "偵測到遺留的伺服器行程",
                        &message,
                        "強制終止",
                        true,
                    );
                    window.set_confirm_cancel_text("暫不處理".into());
                } else {
                    let summary = orphans
                        .iter()
                        .map(|o| format!("{} (PID {})", o.server_name, o.pid))
                        .collect::<Vec<_>>()
                        .join("、");
                    show_toast(
                        &window,
                        "偵測到執行中殘留伺服器",
                        &format!("{summary}{backup_note}"),
                        ToastSeverity::Warning,
                    );
                }
            }
            Ok(_) => {}
            Err(err) => {
                AppLogger::warn_with_detail("startup", "檢查殘留孤兒伺服器行程失敗", &err);
                show_toast(
                    &window,
                    "檢查殘留伺服器失敗",
                    &err.to_string(),
                    ToastSeverity::Warning,
                );
            }
        }
    }

    // 啟動時依設定背景自動檢查更新（開啟自動更新時自動觸發，關閉時不主動檢查）
    let mut _startup_update_timer: Option<Rc<RefCell<Option<Timer>>>> = None;
    if state.borrow().settings().auto_update_enabled
        && !UPDATE_CHECK_IN_FLIGHT.swap(true, std::sync::atomic::Ordering::AcqRel)
    {
        window.set_update_check_status("正在檢查更新...".into());
        window.set_update_status_kind(0);
        let weak_upd = window.as_weak();
        let pending_upd = pending_update.clone();
        let confirm_upd = pending_confirm.clone();
        let current_ver = env!("CARGO_PKG_VERSION");
        let (upd_tx, upd_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let res = fetch_latest_release_status(current_ver);
            let _ = upd_tx.send(res);
        });
        let upd_timer_slot: Rc<RefCell<Option<Timer>>> = Rc::new(RefCell::new(None));
        let upd_timer_weak = Rc::downgrade(&upd_timer_slot);
        let upd_timer = Timer::default();
        upd_timer.start(TimerMode::Repeated, Duration::from_millis(150), move || {
            let res = match upd_rx.try_recv() {
                Ok(r) => r,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    UPDATE_CHECK_IN_FLIGHT.store(false, std::sync::atomic::Ordering::Release);
                    if let Some(slot) = upd_timer_weak.upgrade()
                        && let Some(t) = slot.borrow_mut().take()
                    {
                        t.stop();
                    }
                    let msg = "自動檢查更新失敗：背景檢查異常中止";
                    AppLogger::warn("updater", msg);
                    if let Some(w) = weak_upd.upgrade() {
                        w.set_update_check_status(msg.into());
                        w.set_update_status_kind(0);
                    }
                    return;
                }
            };
            UPDATE_CHECK_IN_FLIGHT.store(false, std::sync::atomic::Ordering::Release);
            if let Some(slot) = upd_timer_weak.upgrade()
                && let Some(t) = slot.borrow_mut().take()
            {
                t.stop();
            }
            let Some(w) = weak_upd.upgrade() else {
                return;
            };
            match res {
                Ok(UpdateCheckStatus::UpToDate) => {
                    if let Ok(mut slot) = pending_upd.lock() {
                        *slot = None;
                    }
                    let msg = format!("目前已是最新版本（v{current_ver}）");
                    w.set_update_available(false);
                    w.set_update_check_status(msg.clone().into());
                    w.set_update_status_kind(1);
                    AppLogger::info("updater", &msg);
                }
                Ok(UpdateCheckStatus::UpdateAvailable(info)) => {
                    let tag = info.tag_name.clone();
                    let info_for_dialog = info.clone();
                    if let Ok(mut slot) = pending_upd.lock() {
                        *slot = Some(info);
                    }
                    w.set_update_available(true);
                    w.set_update_check_status(format!("發現新版本 {tag}（不可變正式版）").into());
                    w.set_update_status_kind(2);
                    AppLogger::info("updater", format!("發現新版本 {tag}"));
                    if w.get_confirm_visible()
                        || confirm_upd.borrow().is_some()
                        || w.get_needs_initial_setup()
                    {
                        show_toast(
                            &w,
                            "發現新版本",
                            &format!("{tag} 已發布，請至「設定與關於」檢視更新說明並進行更新"),
                            ToastSeverity::Info,
                        );
                    } else {
                        show_update_available_dialog(
                            &w,
                            &confirm_upd,
                            current_ver,
                            &info_for_dialog,
                        );
                    }
                }
                Err(err) => {
                    let msg = format!("自動檢查更新失敗：{err}");
                    w.set_update_check_status(msg.clone().into());
                    w.set_update_status_kind(0);
                    AppLogger::warn("updater", &msg);
                }
            }
        });
        *upd_timer_slot.borrow_mut() = Some(upd_timer);
        _startup_update_timer = Some(upd_timer_slot);
    }

    // 初次啟動伺服器存放位置引導回呼
    bind_pick_path(
        &window,
        MainWindow::on_initial_setup_browse_requested,
        |hwnd, _| pick_folder(hwnd, "選擇 Minecraft 伺服器存放主資料夾"),
        MainWindow::set_initial_setup_path,
    );
    {
        let state_init = state.clone();
        let weak_init = window.as_weak();
        window.on_initial_setup_confirm_requested(move |raw_path| {
            let Some(w) = weak_init.upgrade() else {
                return;
            };
            let trimmed = raw_path.trim();
            if trimmed.is_empty() {
                show_toast(
                    &w,
                    "路徑不可為空",
                    "請先選擇或輸入有效的伺服器存放根目錄。",
                    ToastSeverity::Warning,
                );
                return;
            }
            let chosen_path = PathBuf::from(trimmed);
            if !chosen_path.is_absolute() {
                show_toast(
                    &w,
                    "路徑格式無效",
                    "請輸入完整的絕對路徑（例如 C:\\Users\\...\\servers）。",
                    ToastSeverity::Warning,
                );
                return;
            }
            if chosen_path.is_file() {
                show_toast(
                    &w,
                    "路徑無效",
                    "指定路徑是一個檔案，請選擇資料夾。",
                    ToastSeverity::Warning,
                );
                return;
            }
            let res = state_init.borrow_mut().complete_initial_setup(&chosen_path);
            match res {
                Ok(chosen) => {
                    let chosen_str = chosen.display().to_string();
                    w.set_servers_root_label(chosen_str.clone().into());
                    w.set_needs_initial_setup(false);
                    refresh_server_list(&w, &state_init, None);
                    AppLogger::info("setup", format!("完成初次設定，伺服器根目錄：{chosen_str}"));
                }
                Err(err) => {
                    AppLogger::warn("setup", format!("初次設定路徑無效：{err}"));
                    show_toast(&w, "無法建立資料夾", &err.to_string(), ToastSeverity::Error);
                }
            }
        });
    }

    {
        let confirm_trial = pending_confirm.clone();
        let weak_trial = window.as_weak();
        window.on_initial_setup_trial_requested(move || {
            if let Some(w) = weak_trial.upgrade() {
                *confirm_trial.borrow_mut() = Some(PendingConfirmAction::EnterTrialMode);
                w.set_confirm_title("進入試用模式確認".into());
                w.set_confirm_message(
                    "試用模式會將所有設定、快取、日誌與伺服器全數隔離存放於系統暫存資料夾（%TEMP%\\MinecraftServerManager-Trial-...），不會修改您現有的正式資料。\n\n提醒：試用期間不支援需自動重新啟動程式的設定（例如「介面縮放倍率」）。\n\n關閉程式時可選擇「清除並關閉」或「保留並關閉」；若之後想轉為正式使用，只需重新啟動並選擇正式伺服器存放目錄即可。"
                        .into(),
                );
                w.set_confirm_ok_text("開始試用".into());
                w.set_confirm_secondary_text("".into());
                w.set_confirm_cancel_text("取消".into());
                w.set_confirm_danger(false);
                w.set_confirm_visible(true);
            }
        });
    }

    // 原生檔案／資料夾瀏覽按鈕回呼（共用 helper）
    const JAVA_FILTERS: &[(&str, &str)] = &[("Java 執行檔", "java.exe"), ("所有檔案", "*.*")];
    const BACKUP_TITLE: &str = "選擇外部備份目錄";
    bind_pick_path(
        &window,
        MainWindow::on_browse_create_java_requested,
        |hwnd, _| pick_open_file(hwnd, "選擇 java.exe", JAVA_FILTERS),
        MainWindow::set_create_java_path,
    );
    {
        let weak_imp = window.as_weak();
        window.on_browse_import_source_requested(move || {
            let Some(w) = weak_imp.upgrade() else {
                return;
            };
            let hwnd = window_hwnd(&w).unwrap_or(0);
            let picked = match ImportSourceKind::from_index(w.get_import_source_kind()) {
                ImportSourceKind::Directory => pick_folder(hwnd, "選擇既有伺服器資料夾"),
                ImportSourceKind::Zip => {
                    pick_open_file(hwnd, "選擇伺服器 ZIP 壓縮檔", &[("ZIP 壓縮檔", "*.zip")])
                }
                ImportSourceKind::Mrpack => pick_open_file(
                    hwnd,
                    "選擇 .mrpack 模組包",
                    &[("Modrinth 模組包", "*.mrpack")],
                ),
            };
            if let Some(path) = picked {
                let path_str = path.display().to_string();
                w.set_import_source_path(path_str.into());
                let is_mrpack = matches!(
                    ImportSourceKind::from_index(w.get_import_source_kind()),
                    ImportSourceKind::Mrpack
                );
                if let Some(suggested) = suggest_import_server_name(&path, is_mrpack) {
                    w.set_import_server_name(suggested.into());
                }
            }
        });
    }
    bind_pick_path(
        &window,
        MainWindow::on_browse_new_root_requested,
        |hwnd, _| pick_folder(hwnd, "選擇新的伺服器根目錄"),
        MainWindow::set_new_root_input,
    );
    bind_pick_path(
        &window,
        MainWindow::on_browse_manage_java_requested,
        |hwnd, _| pick_open_file(hwnd, "選擇 java.exe", JAVA_FILTERS),
        MainWindow::set_edit_java_path,
    );
    bind_pick_path(
        &window,
        MainWindow::on_browse_manage_backup_requested,
        |hwnd, _| pick_folder(hwnd, BACKUP_TITLE),
        MainWindow::set_edit_backup_path,
    );
    bind_pick_path(
        &window,
        MainWindow::on_browse_mod_jar_requested,
        |hwnd, _| pick_open_file(hwnd, "選擇模組或外掛 JAR 檔案", &[("JAR 檔案", "*.jar")]),
        MainWindow::set_mods_local_jar_input,
    );

    // 導覽切換
    {
        const MAX_NAV_HISTORY: usize = 32;
        let nav_back: Rc<RefCell<Vec<NavPage>>> = Rc::new(RefCell::new(Vec::new()));
        let nav_forward: Rc<RefCell<Vec<NavPage>>> = Rc::new(RefCell::new(Vec::new()));
        let sync_page = {
            let state_sync = state.clone();
            let mods_q_sync = mods_queue.clone();
            let mods_kw_sync = mods_keyword.clone();
            move |w: &MainWindow, page: NavPage| {
                state_sync.borrow_mut().set_active_page(page);
                w.set_active_page(page.as_index());
                if page == NavPage::Manage {
                    refresh_server_list(w, &state_sync, None);
                } else if page == NavPage::Mods {
                    refresh_mods_ui(w, &state_sync, &mods_q_sync, &mods_kw_sync, None);
                } else if page == NavPage::Java {
                    let user_dir = state_sync.borrow().user_data_dir().clone();
                    let _ =
                        handlers::java_settings::refresh_java_install_versions(w, &user_dir, None);
                    spawn_java_scan(w, &state_sync, false);
                } else if page == NavPage::AboutPreferences {
                    let user_dir = state_sync.borrow().user_data_dir().clone();
                    spawn_data_dir_sizes_refresh(w, &user_dir);
                }
            }
        };

        let state_nav = state.clone();
        let back_nav = nav_back.clone();
        let fwd_nav = nav_forward.clone();
        let sync_nav = sync_page.clone();
        let weak_nav = window.as_weak();
        window.on_navigate_requested(move |index| {
            let target = NavPage::from_index(index);
            let current = state_nav.borrow().active_page();
            if target != current {
                let mut back = back_nav.borrow_mut();
                if back.len() >= MAX_NAV_HISTORY {
                    back.remove(0);
                }
                back.push(current);
                fwd_nav.borrow_mut().clear();
            }
            if let Some(w) = weak_nav.upgrade() {
                w.set_can_go_back(!back_nav.borrow().is_empty());
                w.set_can_go_forward(!fwd_nav.borrow().is_empty());
                sync_nav(&w, target);
            }
        });

        let state_back = state.clone();
        let back_cb = nav_back.clone();
        let fwd_cb = nav_forward.clone();
        let sync_back = sync_page.clone();
        let weak_back = window.as_weak();
        window.on_nav_back_requested(move || {
            let Some(prev) = back_cb.borrow_mut().pop() else {
                return;
            };
            let current = state_back.borrow().active_page();
            fwd_cb.borrow_mut().push(current);
            if let Some(w) = weak_back.upgrade() {
                w.set_can_go_back(!back_cb.borrow().is_empty());
                w.set_can_go_forward(!fwd_cb.borrow().is_empty());
                sync_back(&w, prev);
            }
        });

        let state_fwd = state.clone();
        let back_f = nav_back;
        let fwd_f = nav_forward;
        let sync_fwd = sync_page.clone();
        let weak_fwd = window.as_weak();
        window.on_nav_forward_requested(move || {
            let Some(next) = fwd_f.borrow_mut().pop() else {
                return;
            };
            let current = state_fwd.borrow().active_page();
            back_f.borrow_mut().push(current);
            if let Some(w) = weak_fwd.upgrade() {
                w.set_can_go_back(!back_f.borrow().is_empty());
                w.set_can_go_forward(!fwd_f.borrow().is_empty());
                sync_fwd(&w, next);
            }
        });
    }

    // 快捷動作：開啟伺服器根目錄
    {
        let state_folder = state.clone();
        let weak_folder = window.as_weak();
        window.on_open_folder_requested(move || {
            let root_path = state_folder.borrow().servers_root_path();
            if let Some(w) = weak_folder.upgrade() {
                open_dir_with_toast(&w, &root_path);
            }
        });
    }

    // 設定頁：點選主程式資料路徑開啟檔案總管
    {
        let state_data_dir = state.clone();
        let weak_data_dir = window.as_weak();
        window.on_open_data_dir_requested(move || {
            let data_dir = state_data_dir.borrow().user_data_dir().clone();
            if let Some(w) = weak_data_dir.upgrade() {
                open_dir_with_toast(&w, &data_dir);
            }
        });
    }

    // 主題模式切換
    {
        let state_theme = state.clone();
        let weak_theme = window.as_weak();
        window.on_theme_mode_selected(move |index| {
            let mode = ThemeMode::from_index(index);
            let (save_res, resolved) = {
                let mut borrowed = state_theme.borrow_mut();
                let res = borrowed.set_theme_mode(mode);
                let resolved = resolve_current_theme(&borrowed);
                (res, resolved)
            };
            if let Some(w) = weak_theme.upgrade() {
                apply_theme_to_ui(&w, &resolved, &caps);
                match save_res {
                    Ok(()) => {}
                    Err(err) => {
                        show_toast(&w, "儲存主題失敗", &err.to_string(), ToastSeverity::Error);
                    }
                }
            }
        });
    }

    // 介面縮放倍率切換（透過 SLINT_SCALE_FACTOR，確認後儲存並自動重新啟動生效）
    {
        let state_scale = state.clone();
        let confirm_scale = pending_confirm.clone();
        let weak_scale = window.as_weak();
        window.on_ui_scale_selected(move |index| {
            let Some(w) = weak_scale.upgrade() else {
                return;
            };
            let previous_percent = state_scale.borrow().ui_scale();
            let previous_index = match previous_percent {
                Some(90) => 1,
                Some(100) => 2,
                Some(110) => 3,
                Some(125) => 4,
                Some(150) => 5,
                _ => 0,
            };
            if state_scale.borrow().is_trial_mode() {
                w.set_ui_scale_index(previous_index);
                show_toast(
                    &w,
                    "試用模式不支援變更",
                    "變更介面縮放倍率需自動重新啟動程式，請切換至正式模式後再調整。",
                    ToastSeverity::Warning,
                );
                return;
            }
            let percent = match index {
                1 => Some(90),
                2 => Some(100),
                3 => Some(110),
                4 => Some(125),
                5 => Some(150),
                _ => None,
            };
            if percent == previous_percent {
                return;
            }
            let label = percent
                .map(|p| format!("{p}%"))
                .unwrap_or_else(|| format!("跟隨系統 ({}%)", w.get_system_scale_percent()));
            *confirm_scale.borrow_mut() = Some(PendingConfirmAction::ApplyUiScaleAndRestart {
                percent,
                previous_index,
            });
            show_confirm(
                &w,
                "變更介面縮放倍率",
                &format!(
                    "將介面縮放倍率變更為「{label}」需要自動重新啟動程式才會套用。\n\n確定要儲存並立即重新啟動嗎？"
                ),
                "儲存並重新啟動",
                false,
            );
        });
    }

    // 強調色切換
    {
        let state_accent = state.clone();
        let weak_accent = window.as_weak();
        window.on_accent_color_selected(move |raw_hex| {
            let input = raw_hex.trim().to_owned();
            let opt = (!input.is_empty()).then_some(input);
            let (save_res, resolved) = {
                let mut borrowed = state_accent.borrow_mut();
                let res = borrowed.set_accent_color(opt.as_deref());
                let resolved = resolve_current_theme(&borrowed);
                (res, resolved)
            };
            if let Some(w) = weak_accent.upgrade() {
                match save_res {
                    Ok(_) => {
                        apply_theme_to_ui(&w, &resolved, &caps);
                    }
                    Err(err) => {
                        show_toast(&w, "色碼格式錯誤", &err.to_string(), ToastSeverity::Warning);
                    }
                }
            }
        });
    }

    // 系統提示音開關
    {
        let state_sound = state.clone();
        let weak_sound = window.as_weak();
        window.on_sound_toggled(move |enabled| {
            let res = state_sound.borrow_mut().set_sound_effects(enabled);
            if let Some(w) = weak_sound.upgrade() {
                match res {
                    Ok(()) => {
                        AppLogger::info("settings", format!("已變更系統提示音開關：{enabled}"));
                    }
                    Err(err) => {
                        show_toast(&w, "儲存設定失敗", &err.to_string(), ToastSeverity::Error);
                    }
                }
            }
        });
    }

    // 試聽系統提示音
    {
        let state_test_sound = state.clone();
        let weak_test_sound = window.as_weak();
        window.on_test_sound_requested(move || {
            let enabled = state_test_sound.borrow().sound_effects_enabled();
            let played = play_system_sound(SystemSoundKind::Info, enabled);
            if let Some(w) = weak_test_sound.upgrade() {
                if !enabled {
                    show_toast(
                        &w,
                        "提示音已關閉",
                        "請先開啟系統提示音開關後再試聽。",
                        ToastSeverity::Warning,
                    );
                } else if !played {
                    show_toast(
                        &w,
                        "無法播放提示音",
                        "系統目前未回應提示音請求。",
                        ToastSeverity::Warning,
                    );
                }
            }
        });
    }

    // 啟動時於背景預熱版本快取
    {
        let user_dir_prewarm = state.borrow().user_data_dir().clone();
        let initial_loader_idx = window.get_create_loader_index();
        if let Some(cached_mc) = try_read_cached_mc_versions(&user_dir_prewarm, initial_loader_idx)
        {
            let picked = cached_mc.first().cloned().unwrap_or_default();
            let mc_model: Vec<SharedString> = cached_mc.into_iter().map(Into::into).collect();
            window.set_create_mc_versions(to_model(mc_model));
            if !picked.is_empty() {
                window.set_create_mc_version(picked.clone().into());
                if window.get_create_name().trim().is_empty() {
                    window.set_create_name(
                        default_server_name_for(initial_loader_idx, &picked).into(),
                    );
                }
            }
        } else if window.get_create_name().trim().is_empty() {
            window.set_create_name(
                default_server_name_for(
                    initial_loader_idx,
                    window.get_create_mc_version().as_str(),
                )
                .into(),
            );
        }
        let weak_prewarm = window.as_weak();
        let user_dir_prewarm_ui = user_dir_prewarm.clone();
        let weak_java_req = window.as_weak();
        let user_dir_java_req = user_dir_prewarm.clone();
        std::thread::spawn(move || {
            let versions_cache_dir = user_dir_java_req.join("Cache").join("versions");
            let svc = msm_infra::loaders::MinecraftJavaRequirementService::new(&versions_cache_dir);
            if let Ok(added) = svc.preload_all_stable_requirements()
                && added > 0
            {
                AppLogger::info(
                    "java_req",
                    format!("背景預載完成，新增 {added} 筆官方 Java 版本需求快取"),
                );
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak_java_req.upgrade() {
                        refresh_create_jvm_preview(&w, &user_dir_java_req);
                        let _ = handlers::java_settings::refresh_java_install_versions(
                            &w,
                            &user_dir_java_req,
                            None,
                        );
                    }
                });
            }
        });
        std::thread::spawn(move || {
            prewarm_version_caches(&user_dir_prewarm);
            let mc_opt = try_read_cached_mc_versions(&user_dir_prewarm, initial_loader_idx);
            if let Some(mc_list) = mc_opt
                && !mc_list.is_empty()
            {
                let picked = mc_list.first().cloned().unwrap_or_default();
                let lv = fetch_loader_versions_for_mc_cached(
                    &user_dir_prewarm,
                    initial_loader_idx,
                    &picked,
                    false,
                )
                .unwrap_or_default();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak_prewarm.upgrade() {
                        let current_idx = w.get_create_loader_index();
                        if current_idx == initial_loader_idx {
                            let mc_model: Vec<SharedString> =
                                mc_list.into_iter().map(Into::into).collect();
                            let lv_model: Vec<SharedString> =
                                lv.iter().cloned().map(Into::into).collect();
                            w.set_create_mc_versions(to_model(mc_model));
                            if !picked.is_empty() {
                                w.set_create_mc_version_index(0);
                                w.set_create_mc_version(picked.clone().into());
                                maybe_apply_default_server_name(&w, initial_loader_idx, &picked);
                            }
                            w.set_create_loader_versions(to_model(lv_model));
                            w.set_create_loader_version(
                                lv.first().cloned().unwrap_or_default().into(),
                            );
                            refresh_create_jvm_preview(&w, &user_dir_prewarm_ui);
                        }
                    }
                });
            }
        });
    }

    let ctx = handlers::AppContext {
        window: &window,
        state: &state,
        monitor: &monitor,
        background_monitors: &background_monitors,
        mods_queue: &mods_queue,
        mods_keyword: &mods_keyword,
        mods_status_filter: &mods_status_filter,
        pending_confirm: &pending_confirm,
        pending_update: &pending_update,
        restored_bounds: &restored_bounds,
        caps,
    };
    let _timers = handlers::register_all(&ctx);
    // 標題列原生控制回呼（支援 Win10 / Win11 拖曳、Aero Snap、最大化與關閉）
    {
        let weak_drag = window.as_weak();
        window.on_titlebar_drag_requested(move || {
            if let Some(w) = weak_drag.upgrade()
                && let Some(hwnd) = window_hwnd(&w)
            {
                begin_window_drag(hwnd);
                w.set_window_maximized(is_window_maximized(hwnd));
            }
        });
    }
    {
        let weak_resize = window.as_weak();
        window.on_window_resize_requested(move |edge_code| {
            if let Some(w) = weak_resize.upgrade()
                && let Some(hwnd) = window_hwnd(&w)
                && let Some(edge) = WindowResizeEdge::from_hit_code(edge_code)
            {
                begin_window_resize(hwnd, edge);
                w.set_window_maximized(is_window_maximized(hwnd));
            }
        });
    }
    {
        let weak_min = window.as_weak();
        window.on_titlebar_minimize_requested(move || {
            if let Some(w) = weak_min.upgrade()
                && let Some(hwnd) = window_hwnd(&w)
            {
                minimize_window(hwnd);
            }
        });
    }
    {
        let weak_max = window.as_weak();
        window.on_titlebar_toggle_maximize_requested(move || {
            if let Some(w) = weak_max.upgrade()
                && let Some(hwnd) = window_hwnd(&w)
            {
                let maximized = toggle_maximize_window(hwnd);
                w.set_window_maximized(maximized);
            }
        });
    }
    {
        let weak_close = window.as_weak();
        let state_close = state.clone();
        let monitor_close = monitor.clone();
        let bg_mon_close = background_monitors.clone();
        let confirm_close = pending_confirm.clone();
        let bounds_close = restored_bounds.clone();
        window.on_titlebar_close_requested(move || {
            if let Some(w) = weak_close.upgrade() {
                if !handle_close_request(
                    &w,
                    &state_close,
                    &monitor_close,
                    &bg_mon_close,
                    &confirm_close,
                ) {
                    return;
                }
                if !window_hwnd(&w).is_some_and(close_window) {
                    if !SKIP_SAVE_ON_CLOSE.with(std::cell::Cell::get)
                        && let Some(hwnd) = window_hwnd(&w)
                    {
                        save_main_window_placement(hwnd, &state_close, &bounds_close);
                    }
                    let _ = w.hide();
                    let _ = slint::quit_event_loop();
                }
            }
        });
    }
    {
        let weak_sys_close = window.as_weak();
        let state_sys_close = state.clone();
        let monitor_sys_close = monitor.clone();
        let bg_mon_sys_close = background_monitors.clone();
        let confirm_sys_close = pending_confirm.clone();
        let bounds_sys_close = restored_bounds.clone();
        window.window().on_close_requested(move || {
            if let Some(w) = weak_sys_close.upgrade() {
                if !handle_close_request(
                    &w,
                    &state_sys_close,
                    &monitor_sys_close,
                    &bg_mon_sys_close,
                    &confirm_sys_close,
                ) {
                    return slint::CloseRequestResponse::KeepWindowShown;
                }
                if !SKIP_SAVE_ON_CLOSE.with(std::cell::Cell::get)
                    && let Some(hwnd) = window_hwnd(&w)
                {
                    save_main_window_placement(hwnd, &state_sys_close, &bounds_sys_close);
                }
            }
            slint::CloseRequestResponse::HideWindow
        });
    }

    fn handle_close_request(
        w: &MainWindow,
        state: &Rc<RefCell<AppShellState>>,
        monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
        bg_mon: &Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
        confirm_slot: &Rc<RefCell<Option<PendingConfirmAction>>>,
    ) -> bool {
        let is_running = monitor
            .borrow()
            .as_ref()
            .is_some_and(ServerMonitorSession::is_running)
            || bg_mon
                .borrow()
                .values()
                .any(ServerMonitorSession::is_running);
        match msm_app::app_shell::decide_close_request(
            CLOSE_CONFIRMED.with(std::cell::Cell::get),
            is_shutdown_in_flight(),
            msm_app::server_pages::has_active_init_verification(),
            state.borrow().is_trial_mode(),
            is_running,
        ) {
            msm_app::app_shell::CloseRequestDecision::AllowClose => true,
            msm_app::app_shell::CloseRequestDecision::BlockShutdownInFlight => {
                show_toast(
                    w,
                    "正在安全關閉中",
                    "伺服器正在存檔與安全停止中，請稍候完成，避免強制終止導致資料損毀。",
                    ToastSeverity::Warning,
                );
                false
            }
            msm_app::app_shell::CloseRequestDecision::BlockInitVerification => {
                show_toast(
                    w,
                    "正在初始化伺服器",
                    "伺服器正在進行初次啟動驗證，請等待完成後再關閉程式，避免留下半套檔案。",
                    ToastSeverity::Warning,
                );
                false
            }
            msm_app::app_shell::CloseRequestDecision::PromptTrialClose => {
                *confirm_slot.borrow_mut() = Some(PendingConfirmAction::CloseTrialMode);
                w.set_confirm_title("結束試用模式".into());
                w.set_confirm_message(
                    "是否清除本次試用資料？\n• 「清除並關閉」：停止執行中伺服器並刪除暫存試用目錄（若正式資料夾為本次建立且無其他資料亦一併清理）。\n• 「保留並關閉」：暫時保留試用資料供下次檢視。\n• 「取消」：返回程式繼續使用。"
                        .into(),
                );
                w.set_confirm_ok_text("清除並關閉".into());
                w.set_confirm_secondary_text("保留並關閉".into());
                w.set_confirm_cancel_text("取消".into());
                w.set_confirm_danger(true);
                w.set_confirm_visible(true);
                false
            }
            msm_app::app_shell::CloseRequestDecision::PromptRunningServers => {
                *confirm_slot.borrow_mut() = Some(PendingConfirmAction::ShutdownWithRunningServers);
                w.set_confirm_title("尚有伺服器執行中".into());
                w.set_confirm_message(
                    "關閉程式前將先送出 stop 安全停服（30 秒後若未退出，將詢問繼續等待或強制結束），確定要關閉嗎？".into(),
                );
                w.set_confirm_ok_text("停服並關閉".into());
                w.set_confirm_secondary_text("".into());
                w.set_confirm_danger(true);
                w.set_confirm_visible(true);
                false
            }
        }
    }

    window.on_dismiss_toast(|| {
        TOAST_TIMER.with(|slot| {
            slot.borrow_mut().take();
        });
    });

    // 先在 show() 前設定明確的實體尺寸與位置，讓 winit 標記 has_explicit_size=true，
    // 避免建窗時先以 preferred-width/height 在預設 (128,128) 顯示後再覆寫還原矩形。
    let saved_mw = state
        .borrow()
        .settings()
        .window_preferences
        .main_window
        .clone();
    let displays = enumerate_displays();
    let primary = primary_display();
    let (initial_bounds, initial_scale, used_saved_bounds) = compute_initial_window_bounds(
        &displays,
        primary,
        saved_mw.x,
        saved_mw.y,
        saved_mw.width,
        saved_mw.height,
    );
    window.window().set_size(slint::PhysicalSize::new(
        initial_bounds.width.max(1) as u32,
        initial_bounds.height.max(1) as u32,
    ));
    window.window().set_position(slint::PhysicalPosition::new(
        initial_bounds.x,
        initial_bounds.y,
    ));

    // 視窗建立完成後僅初始化套用一次圖示、SetWindowPlacement 還原大小位置與最大化狀態，並套用 DWM 樣式
    window.show()?;
    {
        let weak_wake = window.as_weak();
        spawn_wakeup_listener(SINGLE_INSTANCE_WAKEUP_PIPE, move || {
            let weak_inner = weak_wake.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(w) = weak_inner.upgrade()
                    && let Some(hwnd) = window_hwnd(&w)
                {
                    restore_and_focus_window(hwnd);
                }
            });
        });
    }
    let _init_timer = {
        // 在 i-slint-backend-winit 中，window.show() 僅排程建窗，HWND 要等到 run_event_loop() 啟動後才會建立；
        // 因此若當下 window_hwnd() 為 None，則透過 event loop 計時器重試直到取得 HWND 再套用圖示、SetWindowPlacement 與 DWM 樣式。
        let init_done = Rc::new(std::cell::Cell::new(false));
        let init_attempts = Rc::new(std::cell::Cell::new(0u32));
        let weak_init = window.as_weak();
        let state_init = state.clone();
        let bounds_init = restored_bounds.clone();
        let expected_max = saved_mw.maximized;
        let saved_x = saved_mw.x;
        let saved_y = saved_mw.y;
        let saved_w = saved_mw.width;
        let saved_h = saved_mw.height;
        let apply_when_ready = Rc::new(move |w: &MainWindow| -> bool {
            let Some(hwnd) = window_hwnd(w) else {
                return false;
            };
            if init_done.replace(true) {
                return true;
            }
            apply_window_icon_from_resource(hwnd, 1);
            let placement_ok = apply_window_placement(hwnd, initial_bounds, expected_max);
            if !placement_ok {
                msm_win32::apply_window_bounds(hwnd, initial_bounds);
                if expected_max {
                    msm_win32::maximize_window(hwnd);
                }
            }
            *bounds_init.borrow_mut() = Some(initial_bounds);
            let actual_wp = get_window_normal_placement(hwnd);
            let zoomed_now = is_window_maximized(hwnd);
            let dpi_now = get_window_dpi_scale(hwnd).unwrap_or(initial_scale);
            w.set_window_maximized(zoomed_now);
            let resolved = {
                let borrowed = state_init.borrow();
                resolve_current_theme(&borrowed)
            };
            apply_win32_window_style(w, &resolved, &caps);
            AppLogger::info(
                "window",
                format!(
                    "啟動還原主視窗：saved=({saved_x:?}, {saved_y:?}, {saved_w}x{saved_h} DIP, max={expected_max}), target=({}, {}, {}x{} px, used_saved={used_saved_bounds}), placement_ok={placement_ok}, actual_normal={actual_wp:?}, zoomed={zoomed_now}, dpi_scale={dpi_now:.2}",
                    initial_bounds.x, initial_bounds.y, initial_bounds.width, initial_bounds.height,
                ),
            );
            // 首拍事件處理完後再次核對，防止 winit 初始化事件覆寫最大化狀態或還原矩形。
            let weak_verify = w.as_weak();
            Timer::single_shot(Duration::from_millis(60), move || {
                if let Some(wv) = weak_verify.upgrade()
                    && let Some(h) = window_hwnd(&wv)
                {
                    let z = is_window_maximized(h);
                    let cur_wp = get_window_normal_placement(h);
                    let needs_max_fix = expected_max && !z;
                    let needs_rect_fix = !expected_max
                        && cur_wp.is_some_and(|(r, _)| {
                            (r.x - initial_bounds.x).abs() > 24
                                || (r.y - initial_bounds.y).abs() > 24
                                || (r.width - initial_bounds.width).abs() > 24
                                || (r.height - initial_bounds.height).abs() > 24
                        });
                    if needs_max_fix || needs_rect_fix {
                        let reapplied = apply_window_placement(h, initial_bounds, expected_max);
                        let z_after = is_window_maximized(h);
                        wv.set_window_maximized(z_after);
                        AppLogger::info(
                            "window",
                            format!(
                                "首拍校正主視窗：before={cur_wp:?}/zoomed={z}, reapplied={reapplied}, after_zoomed={z_after}"
                            ),
                        );
                    } else {
                        wv.set_window_maximized(z);
                        AppLogger::info(
                            "window",
                            format!("首拍核對主視窗一致：actual={cur_wp:?}, zoomed={z}"),
                        );
                    }
                }
            });
            true
        });

        if !apply_when_ready(&window) {
            let init_timer = Rc::new(Timer::default());
            let timer_ref = init_timer.clone();
            let cb = apply_when_ready.clone();
            init_timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
                let n = init_attempts.get().saturating_add(1);
                init_attempts.set(n);
                let done = weak_init.upgrade().is_none_or(|w| cb(&w));
                if done || n >= 120 {
                    if !done {
                        AppLogger::warn(
                            "window",
                            "啟動後逾時仍未取得 HWND，跳過視窗還原與 DWM 套用",
                        );
                    }
                    timer_ref.stop();
                }
            });
            Some(init_timer)
        } else {
            None
        }
    };

    slint::run_event_loop()?;
    Ok(())
}

fn maybe_apply_default_server_name(window: &MainWindow, loader_idx: i32, mc_version: &str) {
    let current = window.get_create_name();
    let trimmed = current.trim();
    const DEFAULT_NAMES: &[&str] = &["Paper", "Fabric", "Quilt", "Forge", "NeoForge", "Vanilla"];
    let looks_like_default = trimmed.is_empty()
        || DEFAULT_NAMES.iter().any(|name| {
            trimmed.eq_ignore_ascii_case(name)
                || trimmed
                    .strip_prefix(name)
                    .is_some_and(|rest| rest.starts_with('-'))
        });
    if looks_like_default {
        window.set_create_name(default_server_name_for(loader_idx, mc_version).into());
    }
}

fn save_main_window_placement(
    hwnd: isize,
    state: &Rc<RefCell<AppShellState>>,
    restored_bounds: &Rc<RefCell<Option<RectPx>>>,
) {
    if WINDOW_PLACEMENT_SAVED.with(|f| f.replace(true)) {
        return;
    }
    let (bounds, is_max) = match get_window_normal_placement(hwnd) {
        Some((normal_rect, wp_max)) => {
            let max_now = wp_max || is_window_maximized(hwnd);
            let min_now = is_window_minimized(hwnd);
            let rect = if !max_now && !min_now {
                get_window_rect_px(hwnd)
                    .filter(|r| r.width > 0 && r.height > 0)
                    .unwrap_or(normal_rect)
            } else if normal_rect.width > 0 && normal_rect.height > 0 {
                normal_rect
            } else {
                (*restored_bounds.borrow()).unwrap_or(normal_rect)
            };
            (Some(rect), max_now)
        }
        None => {
            let max_now = is_window_maximized(hwnd);
            let min_now = is_window_minimized(hwnd);
            let rect = if max_now || min_now {
                (*restored_bounds.borrow()).or_else(|| get_window_rect_px(hwnd))
            } else {
                get_window_rect_px(hwnd).or_else(|| *restored_bounds.borrow())
            };
            (rect, max_now)
        }
    };
    let Some(rect) = bounds.filter(|r| r.width > 0 && r.height > 0) else {
        return;
    };
    let scale = get_window_dpi_scale(hwnd).unwrap_or_else(|| monitor_scale_for_rect(rect));
    let width_dip = (rect.width as f64 / scale).round() as i32;
    let height_dip = (rect.height as f64 / scale).round() as i32;
    if let Err(err) = state
        .borrow_mut()
        .set_main_window_settings(width_dip, height_dip, rect.x, rect.y, is_max)
    {
        AppLogger::warn("window", format!("儲存主視窗大小與位置失敗：{err}"));
    } else {
        AppLogger::info(
            "window",
            format!(
                "已儲存主視窗狀態：x={}, y={}, {}x{} px ({}x{} DIP @ {:.2}x), maximized={}",
                rect.x, rect.y, rect.width, rect.height, width_dip, height_dip, scale, is_max
            ),
        );
    }
}

fn attach_embedded_app_icon(window: &MainWindow) {
    if let Some((width, height, rgba)) = load_icon_rgba_from_resource(1, 32) {
        let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, width, height);
        window.set_app_icon(Image::from_rgba8(buffer));
    }
}

fn bind_pick_path<R, P, S>(window: &MainWindow, register: R, picker: P, setter: S)
where
    R: FnOnce(&MainWindow, Box<dyn Fn()>),
    P: Fn(isize, &MainWindow) -> Option<PathBuf> + 'static,
    S: Fn(&MainWindow, SharedString) + 'static,
{
    let weak = window.as_weak();
    register(
        window,
        Box::new(move || {
            if let Some(w) = weak.upgrade() {
                let hwnd = window_hwnd(&w).unwrap_or(0);
                if let Some(path) = picker(hwnd, &w) {
                    setter(&w, path.to_string_lossy().into_owned().into());
                }
            }
        }),
    );
}

type UiTaskCallback = Box<dyn FnOnce(MainWindow, Box<dyn std::any::Any>)>;

thread_local! {
    static NEXT_UI_TASK_ID: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
    static ACTIVE_UI_TASKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static PENDING_UI_CALLBACKS: RefCell<std::collections::HashMap<u64, UiTaskCallback>> =
        RefCell::new(std::collections::HashMap::new());
}

struct UiTaskDispatchGuard {
    task_id: u64,
    weak: slint::Weak<MainWindow>,
    dispatched: bool,
}

impl Drop for UiTaskDispatchGuard {
    fn drop(&mut self) {
        if !self.dispatched {
            let task_id = self.task_id;
            let weak = self.weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                PENDING_UI_CALLBACKS.with(|map| {
                    map.borrow_mut().remove(&task_id);
                });
                let remaining = ACTIVE_UI_TASKS.with(|c| {
                    let next = c.get().saturating_sub(1);
                    c.set(next);
                    next
                });
                if remaining == 0
                    && let Some(w) = weak.upgrade()
                {
                    w.set_busy_message("".into());
                    w.set_busy_progress(-1);
                }
            });
        }
    }
}

fn spawn_ui_task<T, W, F>(window: &MainWindow, busy_message: &str, work: W, on_done: F)
where
    T: Send + 'static,
    W: FnOnce() -> T + Send + 'static,
    F: FnOnce(MainWindow, T) + 'static,
{
    window.set_busy_message(busy_message.into());
    ACTIVE_UI_TASKS.with(|c| c.set(c.get().saturating_add(1)));
    let task_id = NEXT_UI_TASK_ID.with(|cell| {
        let id = cell.get();
        cell.set(id.wrapping_add(1).max(1));
        id
    });
    PENDING_UI_CALLBACKS.with(|map| {
        map.borrow_mut().insert(
            task_id,
            Box::new(move |w, boxed| {
                if let Ok(typed) = boxed.downcast::<T>() {
                    on_done(w, *typed);
                }
            }),
        );
    });
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let mut guard = UiTaskDispatchGuard {
            task_id,
            weak: weak.clone(),
            dispatched: false,
        };
        let result = work();
        guard.dispatched = true;
        let _ = slint::invoke_from_event_loop(move || {
            let callback = PENDING_UI_CALLBACKS.with(|map| map.borrow_mut().remove(&task_id));
            let remaining = ACTIVE_UI_TASKS.with(|c| {
                let next = c.get().saturating_sub(1);
                c.set(next);
                next
            });
            let Some(w) = weak.upgrade() else {
                return;
            };
            if remaining == 0 {
                w.set_busy_message("".into());
                w.set_busy_progress(-1);
            }
            if let Some(cb) = callback {
                cb(w, Box::new(result));
            }
        });
    });
}

fn apply_java_rows_to_ui(window: &MainWindow, rows: Vec<JavaCandidateRow>) {
    let count = rows.len();
    let ui_items: Vec<UiJavaItem> = rows
        .into_iter()
        .map(|r| UiJavaItem {
            path: r.path.into(),
            major_label: format!("Java {}", r.major_version).into(),
            arch_label: r.arch_label.into(),
            vendor: r.vendor.into(),
            detailed_version: r.detailed_version.into(),
            upgrade_package_id: r.upgrade_package_id.into(),
            has_update: r.has_available_update,
        })
        .collect();
    window.set_java_items(to_model(ui_items));
    window.set_java_status_text(format!("已完成掃描，共偵測到 {count} 個 Java 環境。").into());
}

fn spawn_java_scan(window: &MainWindow, state: &Rc<RefCell<AppShellState>>, force_rescan: bool) {
    let cache_dir = state
        .borrow()
        .user_data_dir()
        .join("Cache")
        .join("versions");
    window.set_java_status_text("正在掃描系統 Java 環境...".into());
    spawn_ui_task(
        window,
        "正在掃描 Java 環境...",
        move || {
            if force_rescan {
                msm_app::java_and_settings::detect_java_runtimes_fresh(&cache_dir)
            } else {
                detect_java_runtimes(&cache_dir)
            }
        },
        |w, res| match res {
            Ok(rows) => {
                apply_java_rows_to_ui(&w, rows);
            }
            Err(err) => {
                AppLogger::warn("java", format!("掃描 Java 失敗：{err}"));
                w.set_java_status_text(format!("掃描失敗：{err}").into());
            }
        },
    );
}

fn show_confirm(window: &MainWindow, title: &str, message: &str, ok_text: &str, danger: bool) {
    window.set_confirm_title(title.into());
    window.set_confirm_message(message.into());
    window.set_confirm_ok_text(ok_text.into());
    window.set_confirm_secondary_text("".into());
    window.set_confirm_cancel_text("取消".into());
    window.set_confirm_danger(danger);
    window.set_confirm_visible(true);
}

fn show_update_available_dialog(
    window: &MainWindow,
    confirm_slot: &Rc<RefCell<Option<PendingConfirmAction>>>,
    current_ver: &str,
    info: &AvailableUpdateInfo,
) {
    *confirm_slot.borrow_mut() = Some(PendingConfirmAction::PromptAppUpdate {
        release_page_url: info.release_page_url.clone(),
    });
    window.set_confirm_title(format!("發現新版本 {}", info.tag_name).into());
    window.set_confirm_message(
        format!(
            "發現新版本 {}（目前版本：v{current_ver}）！\n\n更新內容：\n{}\n\n是否立即更新主程式？",
            info.tag_name, info.release_notes
        )
        .into(),
    );
    window.set_confirm_ok_text("立即更新".into());
    window.set_confirm_secondary_text("前往 Release 頁面".into());
    window.set_confirm_cancel_text("取消".into());
    window.set_confirm_danger(false);
    window.set_confirm_visible(true);
}

fn resolve_current_theme(shell: &AppShellState) -> ResolvedTheme {
    let prefs = &shell.settings().window_preferences;
    ResolvedTheme::resolve(
        &prefs.theme_mode,
        prefs.custom_accent_color.as_deref(),
        is_system_dark_mode(),
    )
}

fn sync_static_metadata(window: &MainWindow, shell: &AppShellState, backend_name: &str) {
    window.set_app_version(env!("CARGO_PKG_VERSION").into());
    window.set_renderer_label(backend_name.into());
    window.set_data_dir_label(shell.user_data_dir().display().to_string().into());
    spawn_data_dir_sizes_refresh(window, shell.user_data_dir());
    window.set_servers_root_label(shell.servers_root_path().display().to_string().into());
    window.set_server_count(shell.server_count() as i32);
    window.set_running_count(shell.running_count() as i32);
}

fn apply_theme_to_ui(
    window: &MainWindow,
    resolved: &ResolvedTheme,
    caps: &WindowVisualCapabilities,
) {
    let theme = window.global::<AppTheme>();
    theme.set_dark_mode(resolved.dark_mode);
    theme.set_accent(to_slint_color(resolved.accent));
    theme.set_accent_hover(to_slint_color(resolved.accent_hover));

    let hex = resolved.accent.to_hex();
    window.set_theme_mode_index(resolved.mode.as_index());
    window.set_accent_hex(hex.clone().into());
    window.set_accent_input(if hex.is_empty() {
        DEFAULT_ACCENT_HEX.into()
    } else {
        hex.into()
    });
    window.invoke_sync_palette(resolved.dark_mode);

    apply_win32_window_style(window, resolved, caps);
}

fn apply_win32_window_style(
    window: &MainWindow,
    resolved: &ResolvedTheme,
    caps: &WindowVisualCapabilities,
) {
    if let Ok(handle) = window.window().window_handle().window_handle()
        && let RawWindowHandle::Win32(win32) = handle.as_raw()
    {
        let hwnd = win32.hwnd.get();
        apply_window_visual_style(hwnd, resolved.dark_mode, Some(resolved.caption_rgb), caps);
    }
}

thread_local! {
    static TOAST_TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
    static TOAST_SOUND_TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
    static SELECTED_MOD_FILES: RefCell<(String, std::collections::HashSet<String>)> =
        RefCell::new((String::new(), std::collections::HashSet::new()));
    static SERVER_SIZE_CACHE: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    static MONITOR_CONSOLE_MODEL: RefCell<Option<Rc<VecModel<UiConsoleRow>>>> =
        const { RefCell::new(None) };
}

fn set_live_backup_active_logged(user_data_dir: &Path, server_name: &str, active: bool) {
    if let Err(err) = msm_infra::RunningServerRegistry::with_win32(user_data_dir)
        .set_live_backup_active(server_name, active)
    {
        AppLogger::warn_with_detail(
            "backup",
            format!("更新即時備份狀態旗標失敗（server={server_name}, active={active}）"),
            &err,
        );
    }
}

fn is_shutdown_in_flight() -> bool {
    SHUTDOWN_IN_FLIGHT_COUNT.with(std::cell::Cell::get) > 0
}

/// 追蹤停服／試用清理／重啟進行中狀態的 RAII 守衛；綁定於 UI 執行緒（`!Send`），
/// 確保背景任務 panic（unwind）或回呼提早捨棄時仍會正確釋放關窗防護旗標。
struct ShutdownFlightGuard {
    _not_send: std::marker::PhantomData<Rc<()>>,
}

impl ShutdownFlightGuard {
    fn acquire() -> Self {
        SHUTDOWN_IN_FLIGHT_COUNT.with(|c| c.set(c.get().saturating_add(1)));
        Self {
            _not_send: std::marker::PhantomData,
        }
    }
}

impl Drop for ShutdownFlightGuard {
    fn drop(&mut self) {
        SHUTDOWN_IN_FLIGHT_COUNT.with(|c| c.set(c.get().saturating_sub(1)));
    }
}

fn request_confirmed_close(window: &MainWindow, skip_save: bool) {
    if skip_save {
        SKIP_SAVE_ON_CLOSE.with(|f| f.set(true));
    }
    CLOSE_CONFIRMED.with(|f| f.set(true));
    if !window_hwnd(window).is_some_and(close_window) {
        let _ = window.hide();
        let _ = slint::quit_event_loop();
    }
}

fn window_hwnd(window: &MainWindow) -> Option<isize> {
    let win_handle = window.window().window_handle();
    let handle = win_handle.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
        _ => None,
    }
}

fn show_toast(window: &MainWindow, title: &str, message: &str, severity: ToastSeverity) {
    let log_line = format!("{title}：{message}");
    let sound_kind = match severity {
        ToastSeverity::Info => {
            AppLogger::info("notify", &log_line);
            SystemSoundKind::Info
        }
        ToastSeverity::Success => {
            AppLogger::info("notify", &log_line);
            SystemSoundKind::Ok
        }
        ToastSeverity::Warning => {
            AppLogger::warn("notify", &log_line);
            SystemSoundKind::Warning
        }
        ToastSeverity::Error => {
            AppLogger::error("notify", &log_line);
            SystemSoundKind::Error
        }
    };
    let sound_on = window.get_sound_enabled();
    window.set_toast_title(title.into());
    window.set_toast_message(message.into());
    window.set_toast_severity(severity.as_index());
    window.set_toast_visible(true);

    // 延後至下一輪事件迴圈播放系統音效，確保 Toast 橫幅已繪製後才響起，避免同步對話框或重繪造成先響後跳。
    let sound_timer = Timer::default();
    sound_timer.start(TimerMode::SingleShot, Duration::ZERO, move || {
        let _ = play_system_sound(sound_kind, sound_on);
    });
    TOAST_SOUND_TIMER.with(|slot| {
        *slot.borrow_mut() = Some(sound_timer);
    });

    let weak = window.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::SingleShot, Duration::from_secs(4), move || {
        if let Some(w) = weak.upgrade() {
            w.set_toast_visible(false);
        }
    });
    TOAST_TIMER.with(|slot| {
        *slot.borrow_mut() = Some(timer);
    });
}

static DATA_DIR_SIZES_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn spawn_data_dir_sizes_refresh(window: &MainWindow, user_data_dir: &Path) {
    if DATA_DIR_SIZES_IN_FLIGHT.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let weak = window.as_weak();
    let cache_dir = user_data_dir.join("Cache");
    let log_dir = user_data_dir.join("Logs");
    std::thread::spawn(move || {
        struct ResetFlag;
        impl Drop for ResetFlag {
            fn drop(&mut self) {
                DATA_DIR_SIZES_IN_FLIGHT.store(false, std::sync::atomic::Ordering::Release);
            }
        }
        let _reset = ResetFlag;
        let cache_bytes = msm_infra::servers::calculate_directory_size_bytes(&cache_dir);
        let log_bytes = msm_infra::servers::calculate_directory_size_bytes(&log_dir);
        let cache_label = msm_infra::servers::format_size_bytes(cache_bytes);
        let log_label = msm_infra::servers::format_size_bytes(log_bytes);
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(w) = weak.upgrade() {
                w.set_cache_size_label(cache_label.into());
                w.set_log_size_label(log_label.into());
            }
        });
    });
}

fn open_dir_with_toast(window: &MainWindow, path: &Path) {
    if let Err(msg) = open_directory_in_explorer(path) {
        show_toast(window, "開啟資料夾失敗", &msg, ToastSeverity::Error);
    }
}

fn refresh_create_jvm_preview(window: &MainWindow, user_data_dir: &Path) {
    let mc_ver = window.get_create_mc_version().to_string();
    let java_path = window.get_create_java_path().to_string();
    let mem_max = window
        .get_create_memory_max()
        .to_string()
        .trim()
        .parse::<u32>()
        .unwrap_or(4096);
    let loader_idx = window.get_create_loader_index();
    if CREATE_JVM_PREVIEW_IN_FLIGHT.swap(true, std::sync::atomic::Ordering::AcqRel) {
        CREATE_JVM_PREVIEW_PENDING.store(true, std::sync::atomic::Ordering::Release);
        return;
    }
    CREATE_JVM_PREVIEW_PENDING.store(false, std::sync::atomic::Ordering::Release);
    let user_dir_bg = user_data_dir.to_path_buf();
    let weak = window.as_weak();
    let weak_rerun = window.as_weak();
    let user_dir_rerun = user_data_dir.to_path_buf();
    let preview_gen = CREATE_JVM_PREVIEW_GEN.with(|c| {
        let next = c.get().wrapping_add(1);
        c.set(next);
        next
    });
    std::thread::spawn(move || {
        let _reset = AtomicFlagGuard(&CREATE_JVM_PREVIEW_IN_FLIGHT);
        // 1. 先立即以本機快取計算並更新 UI（零網路延遲）
        let (hint, preview) = preview_java_and_recommended_jvm(
            &user_dir_bg,
            &mc_ver,
            &java_path,
            mem_max,
            loader_idx,
        );
        let weak_first = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(w) = weak_first.upgrade()
                && CREATE_JVM_PREVIEW_GEN.with(std::cell::Cell::get) == preview_gen
            {
                w.set_create_java_hint(hint.into());
                w.set_create_recommended_jvm_preview(preview.into());
            }
        });

        // 2. 若選取的 MC 版本尚未命中快取，立即於背景單筆補抓 Mojang 官方 JSON 並寫入快取後再更新 UI
        if !mc_ver.trim().is_empty()
            && msm_app::server_pages::resolve_required_java_major_cached_only(&user_dir_bg, &mc_ver)
                .is_none()
            && msm_app::server_pages::resolve_required_java_major(&user_dir_bg, &mc_ver).is_some()
        {
            let (updated_hint, updated_preview) = preview_java_and_recommended_jvm(
                &user_dir_bg,
                &mc_ver,
                &java_path,
                mem_max,
                loader_idx,
            );
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(w) = weak.upgrade()
                    && CREATE_JVM_PREVIEW_GEN.with(std::cell::Cell::get) == preview_gen
                {
                    w.set_create_java_hint(updated_hint.into());
                    w.set_create_recommended_jvm_preview(updated_preview.into());
                }
            });
        }
        drop(_reset);
        if CREATE_JVM_PREVIEW_PENDING.swap(false, std::sync::atomic::Ordering::AcqRel) {
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(w) = weak_rerun.upgrade() {
                    refresh_create_jvm_preview(&w, &user_dir_rerun);
                }
            });
        }
    });
}
