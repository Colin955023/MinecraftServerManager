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
use ui_helpers::{
    format_backup_schedule_status, loader_kind_from_index, open_directory_in_explorer,
    to_empty_model, to_model, to_slint_color, to_string_model, to_ui_server_item,
};

use msm_app::app_shell::{AppShellState, NavPage, SINGLE_INSTANCE_MUTEX_NAME, ToastSeverity};
use msm_app::java_and_settings::{
    JavaCandidateRow, UpdateCheckStatus, check_java_updates_winget, detect_java_runtimes,
    download_and_apply_update, fetch_latest_release_status, install_java_major,
    upgrade_java_package,
};
use msm_app::mods_page::{
    ModInstallQueue, apply_modrinth_update, batch_set_mods_enabled,
    check_modrinth_updates_for_selection, delete_server_mod, export_server_mods_to_file,
    format_mod_size, install_modrinth_project, install_modrinth_version,
    list_modrinth_project_versions_with_deps, resolve_mod_target, scan_server_mods,
    search_modrinth_for_server, search_modrinth_paged, toggle_server_mod,
};
use msm_app::monitor_view::{
    MonitorPollDelta, PlayerListKind, ServerMonitorSession, add_player_to_list,
    build_player_roster, delete_crash_report, list_crash_reports, load_player_lists_summary,
    read_crash_report, read_server_bind_endpoint, read_server_port, remove_player_from_list,
};
use msm_app::server_pages::{
    AdvancedPropertyEntry, CreateServerFormInput, ImportServerFormInput, ImportSourceKind,
    ServerPropertiesForm, apply_advanced_property_entries_to_raw, auto_detect_java_for_mc,
    build_advanced_property_entries, combine_recommended_and_custom_jvm_args, create_live_backup,
    create_offline_backup, create_server_online_and_verify, default_server_name_for, delete_server,
    delete_server_backup, delete_server_backups_for, fetch_loader_versions_for_mc_cached,
    fetch_mc_versions_for_loader_cached, get_server_backup_files_if_any, import_server_online,
    list_server_backups, list_servers_with_size_cache, load_properties_text,
    preview_java_and_recommended_jvm, prewarm_version_caches, relocate_servers_root,
    restore_server_backup, save_properties_text, try_read_cached_loader_versions,
    try_read_cached_mc_versions, update_server_settings, upgrade_server_core,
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
    apply_process_mitigations, apply_window_icon_from_resource, apply_window_visual_style,
    begin_window_drag, begin_window_resize, close_window, confirm_yes_no, get_window_rect_px,
    is_system_dark_mode, is_window_maximized, is_window_minimized, load_icon_rgba_from_resource,
    minimize_window, monitor_scale_for_rect, notify_existing_instance, pick_folder, pick_open_file,
    pick_save_file, play_system_sound, restore_and_focus_window, restore_or_center_main_window,
    set_current_process_eco_qos, show_error_message_box, spawn_wakeup_listener,
    toggle_maximize_window,
};

const SINGLE_INSTANCE_WAKEUP_PIPE: &str = r"\\.\pipe\MinecraftServerManager_Wakeup_v3";
static UPDATE_CHECK_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static NETWORK_PROBE_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static SERVER_SIZE_SCAN_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

struct PendingLiveBackup {
    server_name: String,
    root: PathBuf,
    user_dir: PathBuf,
    retention: u32,
    deadline: std::time::Instant,
    fell_back_save_all: bool,
}

type ModsListCacheEntry = (
    String,
    msm_app::mods_page::ModTargetServer,
    Vec<msm_infra::mods::InstalledModInfo>,
);

thread_local! {
    static MODS_ITEMS_MODEL: RefCell<Option<Rc<VecModel<UiModItem>>>> = const { RefCell::new(None) };
    static MODS_LIST_CACHE: RefCell<Option<ModsListCacheEntry>> = const { RefCell::new(None) };
    static CREATE_FORM_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static MODS_UPDATE_CANDIDATES_CACHE: RefCell<(String, Vec<msm_app::mods_page::ModUpdateCandidate>)> =
        const { RefCell::new((String::new(), Vec::new())) };
    static MODS_FILTER_DEBOUNCE_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static PENDING_LIVE_BACKUPS: RefCell<Vec<PendingLiveBackup>> = const { RefCell::new(Vec::new()) };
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
    DeleteMod {
        dir: PathBuf,
        file_name: String,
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
    ResetCreateJvm,
    ResetAccentColor,
    ShutdownWithRunningServers,
    OpenJavaPageForInstall {
        required_major: u32,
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

    let _ = apply_process_mitigations();
    if let Ok(current_exe) = std::env::current_exe() {
        AppUpdateService::cleanup_stale_backup(&current_exe);
    }

    let _instance_guard = if !smoke_test {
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
        let _ = AppLogger::init_global(&log_dir);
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
        std::thread::spawn(move || {
            let svc = msm_infra::loaders::MinecraftJavaRequirementService::new(&versions_cache_dir);
            if let Ok(added) = svc.preload_all_stable_requirements()
                && added > 0
            {
                AppLogger::info(
                    "java_req",
                    format!("背景預載完成，新增 {added} 筆官方 Java 版本需求快取"),
                );
            }
        });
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

    let shell = match AppShellState::bootstrap(user_data_dir) {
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
        if let Err(err) = run_smoke_test(shell, caps, backend_name) {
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
    shell: AppShellState,
    caps: WindowVisualCapabilities,
    backend_name: &str,
) -> Result<(), slint::PlatformError> {
    let resolved = resolve_current_theme(&shell, &caps);
    let window = MainWindow::new()?;
    attach_embedded_app_icon(&window);
    sync_static_metadata(&window, &shell, &caps, backend_name);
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
        let resolved = resolve_current_theme(&borrowed, &caps);
        sync_static_metadata(&window, &borrowed, &caps, backend_name);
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
        window.set_needs_initial_setup(borrowed.needs_initial_setup());
        window.set_initial_setup_path(
            borrowed
                .default_servers_root()
                .to_string_lossy()
                .into_owned()
                .into(),
        );
        let initial_sound = borrowed.sound_effects_enabled();
        set_global_sound_enabled(initial_sound);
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

    // 啟動時偵測殘留的孤兒伺服器行程並警示使用者
    {
        let user_dir_orphan = state.borrow().user_data_dir().clone();
        if let Ok(orphans) =
            msm_infra::RunningServerRegistry::with_win32(&user_dir_orphan).find_orphans()
            && !orphans.is_empty()
        {
            let names: Vec<String> = orphans
                .iter()
                .map(|o| format!("{} (PID {})", o.server_name, o.pid))
                .collect();
            let summary = names.join("、");
            AppLogger::warn(
                "startup",
                format!("偵測到先前未關閉的伺服器行程：{summary}"),
            );
            show_toast(
                &window,
                "偵測到執行中殘留伺服器",
                &summary,
                ToastSeverity::Warning,
            );
        }
    }

    // 啟動時依設定背景自動檢查更新（開啟自動更新時自動觸發，關閉時不主動檢查）
    if state.borrow().settings().auto_update_enabled {
        window.set_update_check_status("正在檢查更新...".into());
        window.set_update_status_kind(0);
        let weak_upd = window.as_weak();
        let pending_upd = pending_update.clone();
        std::thread::spawn(move || {
            let current_ver = env!("CARGO_PKG_VERSION");
            let res = fetch_latest_release_status(current_ver);
            let _ = slint::invoke_from_event_loop(move || {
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
                        if let Ok(mut slot) = pending_upd.lock() {
                            *slot = Some(info);
                        }
                        w.set_update_available(true);
                        w.set_update_check_status(
                            format!("發現新版本 {tag}（不可變正式版）").into(),
                        );
                        w.set_update_status_kind(2);
                        AppLogger::info("updater", format!("發現新版本 {tag}"));
                        show_toast(
                            &w,
                            "發現新版本",
                            &format!("{tag} 已發布，請至「關於與設定」檢視或套用更新。"),
                            ToastSeverity::Info,
                        );
                    }
                    Err(err) => {
                        let msg = format!("自動檢查更新失敗：{err}");
                        w.set_update_check_status(msg.clone().into());
                        w.set_update_status_kind(0);
                        AppLogger::warn("updater", &msg);
                    }
                }
            });
        });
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
            let res = state_init
                .borrow_mut()
                .complete_initial_setup(PathBuf::from(raw_path.trim()));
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
        let state_nav = state.clone();
        let mods_q_nav = mods_queue.clone();
        let mods_kw_nav = mods_keyword.clone();
        let weak_nav = window.as_weak();
        window.on_navigate_requested(move |index| {
            let page = NavPage::from_index(index);
            state_nav.borrow_mut().set_active_page(page);
            if let Some(w) = weak_nav.upgrade() {
                refresh_server_list(&w, &state_nav, None);
                if page == NavPage::Mods {
                    refresh_mods_ui(&w, &state_nav, &mods_q_nav, &mods_kw_nav, None);
                } else if page == NavPage::Java {
                    spawn_java_scan(&w, &state_nav);
                } else if page == NavPage::AboutPreferences {
                    let user_dir = state_nav.borrow().user_data_dir().clone();
                    spawn_data_dir_sizes_refresh(&w, &user_dir);
                }
            }
        });
    }

    // 快捷動作：開啟伺服器根目錄
    {
        let state_folder = state.clone();
        let weak_folder = window.as_weak();
        window.on_open_folder_requested(move || {
            let (root_path, sound_on) = {
                let borrowed = state_folder.borrow();
                (
                    borrowed.servers_root_path(),
                    borrowed.sound_effects_enabled(),
                )
            };
            if let Some(w) = weak_folder.upgrade() {
                open_dir_with_toast(&w, &root_path, sound_on);
            }
        });
    }

    // 設定頁：點擊主程式資料路徑開啟檔案總管
    {
        let state_data_dir = state.clone();
        let weak_data_dir = window.as_weak();
        window.on_open_data_dir_requested(move || {
            let (data_dir, sound_on) = {
                let borrowed = state_data_dir.borrow();
                (
                    borrowed.user_data_dir().clone(),
                    borrowed.sound_effects_enabled(),
                )
            };
            if let Some(w) = weak_data_dir.upgrade() {
                open_dir_with_toast(&w, &data_dir, sound_on);
            }
        });
    }

    // 主題模式切換
    {
        let state_theme = state.clone();
        let weak_theme = window.as_weak();
        window.on_theme_mode_selected(move |index| {
            let mode = ThemeMode::from_index(index);
            let (save_res, resolved, _sound_on) = {
                let mut borrowed = state_theme.borrow_mut();
                let res = borrowed.set_theme_mode(mode);
                let resolved = resolve_current_theme(&borrowed, &caps);
                (res, resolved, borrowed.sound_effects_enabled())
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

    // 介面縮放倍率切換（透過 SLINT_SCALE_FACTOR，需重啟生效）
    {
        let state_scale = state.clone();
        let weak_scale = window.as_weak();
        window.on_ui_scale_selected(move |index| {
            let percent = match index {
                1 => Some(90),
                2 => Some(100),
                3 => Some(110),
                4 => Some(125),
                5 => Some(150),
                _ => None,
            };
            let save_res = state_scale.borrow_mut().set_ui_scale(percent);
            if let Some(w) = weak_scale.upgrade() {
                match save_res {
                    Ok(()) => {
                        let label = percent
                            .map(|p| format!("{p}%"))
                            .unwrap_or_else(|| "跟隨系統".to_owned());
                        show_toast(
                            &w,
                            "已儲存縮放倍率",
                            &format!("已設為「{label}」，請重新啟動程式以套用新縮放比例。"),
                            ToastSeverity::Info,
                        );
                    }
                    Err(err) => {
                        show_toast(
                            &w,
                            "儲存縮放倍率失敗",
                            &err.to_string(),
                            ToastSeverity::Error,
                        );
                    }
                }
            }
        });
    }

    // 強調色切換
    {
        let state_accent = state.clone();
        let weak_accent = window.as_weak();
        window.on_accent_color_selected(move |raw_hex| {
            let input = raw_hex.trim().to_owned();
            let opt = (!input.is_empty()).then_some(input);
            let (save_res, resolved, _sound_on) = {
                let mut borrowed = state_accent.borrow_mut();
                let res = borrowed.set_accent_color(opt);
                let resolved = resolve_current_theme(&borrowed, &caps);
                (res, resolved, borrowed.sound_effects_enabled())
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
                        set_global_sound_enabled(enabled);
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
                                w.set_create_mc_version(picked.clone().into());
                                maybe_apply_default_server_name(&w, initial_loader_idx, &picked);
                            }
                            w.set_create_loader_versions(to_model(lv_model));
                            w.set_create_loader_version(
                                lv.first().cloned().unwrap_or_default().into(),
                            );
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
    handlers::register_all(&ctx);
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
                let is_running = monitor_close
                    .borrow()
                    .as_ref()
                    .is_some_and(ServerMonitorSession::is_running)
                    || bg_mon_close
                        .borrow()
                        .values()
                        .any(ServerMonitorSession::is_running);
                if is_running {
                    *confirm_close.borrow_mut() =
                        Some(PendingConfirmAction::ShutdownWithRunningServers);
                    w.set_confirm_title("尚有伺服器執行中".into());
                    w.set_confirm_message(
                        "關閉程式前將先送出 stop 安全停服（逾時將強制終止），確定要關閉嗎？".into(),
                    );
                    w.set_confirm_ok_text("停服並關閉".into());
                    w.set_confirm_danger(true);
                    w.set_confirm_visible(true);
                    return;
                }
                if let Some(hwnd) = window_hwnd(&w) {
                    save_main_window_placement(hwnd, &state_close, &bounds_close);
                    close_window(hwnd);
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
                let is_running = monitor_sys_close
                    .borrow()
                    .as_ref()
                    .is_some_and(ServerMonitorSession::is_running)
                    || bg_mon_sys_close
                        .borrow()
                        .values()
                        .any(ServerMonitorSession::is_running);
                if is_running {
                    *confirm_sys_close.borrow_mut() =
                        Some(PendingConfirmAction::ShutdownWithRunningServers);
                    w.set_confirm_title("尚有伺服器執行中".into());
                    w.set_confirm_message(
                        "關閉程式前將先送出 stop 安全停服（逾時將強制終止），確定要關閉嗎？".into(),
                    );
                    w.set_confirm_ok_text("停服並關閉".into());
                    w.set_confirm_danger(true);
                    w.set_confirm_visible(true);
                    return slint::CloseRequestResponse::KeepWindowShown;
                }
                if let Some(hwnd) = window_hwnd(&w) {
                    save_main_window_placement(hwnd, &state_sys_close, &bounds_sys_close);
                }
            }
            slint::CloseRequestResponse::HideWindow
        });
    }

    window.on_dismiss_toast(|| {
        TOAST_TIMER.with(|slot| {
            slot.borrow_mut().take();
        });
    });

    // 視窗建立完成後僅初始化套用一次圖示、還原大小與位置（初次啟動置中），並套用 DWM 樣式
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
    {
        if let Some(hwnd) = window_hwnd(&window) {
            apply_window_icon_from_resource(hwnd, 1);
            let saved_mw = state
                .borrow()
                .settings()
                .window_preferences
                .main_window
                .clone();
            let restored = restore_or_center_main_window(
                hwnd,
                saved_mw.x,
                saved_mw.y,
                saved_mw.width,
                saved_mw.height,
                saved_mw.maximized,
            );
            *restored_bounds.borrow_mut() = Some(restored);
            window.set_window_maximized(is_window_maximized(hwnd));
        }
        let borrowed = state.borrow();
        let resolved = resolve_current_theme(&borrowed, &caps);
        apply_win32_window_style(&window, &resolved, &caps);
    }

    slint::run_event_loop()?;
    Ok(())
}

fn maybe_apply_default_server_name(window: &MainWindow, loader_idx: i32, mc_version: &str) {
    let current = window.get_create_name();
    let trimmed = current.trim();
    let looks_like_default = trimmed.is_empty()
        || [
            "Paper-",
            "Fabric-",
            "Quilt-",
            "Forge-",
            "NeoForge-",
            "Vanilla-",
        ]
        .iter()
        .any(|prefix| trimmed.starts_with(prefix));
    if looks_like_default {
        window.set_create_name(default_server_name_for(loader_idx, mc_version).into());
    }
}

fn save_main_window_placement(
    hwnd: isize,
    state: &Rc<RefCell<AppShellState>>,
    restored_bounds: &Rc<RefCell<Option<RectPx>>>,
) {
    let is_max = is_window_maximized(hwnd);
    let is_min = is_window_minimized(hwnd);
    let bounds = if is_max || is_min {
        (*restored_bounds.borrow()).or_else(|| get_window_rect_px(hwnd))
    } else {
        get_window_rect_px(hwnd).or_else(|| *restored_bounds.borrow())
    };
    let Some(rect) = bounds else {
        return;
    };
    let scale = monitor_scale_for_rect(rect);
    let width_dip = (rect.width as f64 / scale).round() as i32;
    let height_dip = (rect.height as f64 / scale).round() as i32;
    if let Err(err) = state
        .borrow_mut()
        .set_main_window_settings(width_dip, height_dip, rect.x, rect.y, is_max)
    {
        AppLogger::warn("window", format!("儲存主視窗大小與位置失敗：{err}"));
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
    static PENDING_UI_CALLBACKS: RefCell<std::collections::HashMap<u64, UiTaskCallback>> =
        RefCell::new(std::collections::HashMap::new());
}

fn spawn_ui_task<T, W, F>(window: &MainWindow, busy_message: &str, work: W, on_done: F)
where
    T: Send + 'static,
    W: FnOnce() -> T + Send + 'static,
    F: FnOnce(MainWindow, T) + 'static,
{
    window.set_busy_message(busy_message.into());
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
        let result = work();
        let _ = slint::invoke_from_event_loop(move || {
            let callback = PENDING_UI_CALLBACKS.with(|map| map.borrow_mut().remove(&task_id));
            let Some(w) = weak.upgrade() else {
                return;
            };
            w.set_busy_message("".into());
            w.set_busy_progress(-1);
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

fn spawn_java_scan(window: &MainWindow, state: &Rc<RefCell<AppShellState>>) {
    let cache_dir = state
        .borrow()
        .user_data_dir()
        .join("Cache")
        .join("versions");
    window.set_java_status_text("正在掃描系統 Java 環境...".into());
    spawn_ui_task(
        window,
        "正在掃描 Java 環境...",
        move || detect_java_runtimes(&cache_dir),
        |w, res| match res {
            Ok(rows) => {
                let count = rows.len();
                apply_java_rows_to_ui(&w, rows);
                show_toast(
                    &w,
                    "Java 掃描完成",
                    &format!("已更新快取與畫面，共偵測到 {count} 個 Java 環境。"),
                    ToastSeverity::Success,
                );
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
    window.set_confirm_danger(danger);
    window.set_confirm_visible(true);
}

fn refresh_mods_ui(
    window: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    queue: &Rc<RefCell<ModInstallQueue>>,
    keyword: &Rc<RefCell<String>>,
    preferred_server: Option<&str>,
) {
    let status_idx = window.get_mods_status_filter_index();
    refresh_mods_ui_filtered(window, state, queue, keyword, status_idx, preferred_server);
}

fn refresh_mods_ui_filtered(
    window: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    queue: &Rc<RefCell<ModInstallQueue>>,
    keyword: &Rc<RefCell<String>>,
    status_filter: i32,
    preferred_server: Option<&str>,
) {
    refresh_mods_ui_filtered_inner(
        window,
        state,
        queue,
        keyword,
        status_filter,
        preferred_server,
        false,
    );
}

fn refresh_mods_ui_filtered_cached(
    window: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    queue: &Rc<RefCell<ModInstallQueue>>,
    keyword: &Rc<RefCell<String>>,
    status_filter: i32,
    preferred_server: Option<&str>,
) {
    refresh_mods_ui_filtered_inner(
        window,
        state,
        queue,
        keyword,
        status_filter,
        preferred_server,
        true,
    );
}

fn refresh_mods_ui_filtered_inner(
    window: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    queue: &Rc<RefCell<ModInstallQueue>>,
    keyword: &Rc<RefCell<String>>,
    status_filter: i32,
    preferred_server: Option<&str>,
    use_cache: bool,
) {
    let (user_dir, root) = {
        let borrowed = state.borrow();
        (
            borrowed.user_data_dir().clone(),
            borrowed.servers_root_path(),
        )
    };
    let servers = SERVER_SIZE_CACHE
        .with(|c| list_servers_with_size_cache(&user_dir, &root, &c.borrow()))
        .unwrap_or_default();
    let names: Vec<SharedString> = servers.iter().map(|s| s.name.clone().into()).collect();
    window.set_mods_available_servers(to_model(names));

    let target_name = preferred_server
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            let cur = window.get_mods_target_server().to_string();
            (!cur.is_empty()).then_some(cur)
        })
        .filter(|n| servers.iter().any(|s| s.name.eq_ignore_ascii_case(n)))
        .or_else(|| servers.first().map(|s| s.name.clone()));

    if let Some(name) = target_name {
        let kw = keyword.borrow().clone();
        let kw_lower = kw.trim().to_ascii_lowercase();
        let server_key_lookup = name.to_ascii_lowercase();
        let loaded = if use_cache {
            MODS_LIST_CACHE.with(|slot| {
                slot.borrow().as_ref().and_then(|(k, tgt, items)| {
                    if k == &server_key_lookup {
                        Some((tgt.clone(), items.clone()))
                    } else {
                        None
                    }
                })
            })
        } else {
            None
        }
        .or_else(|| {
            let res = scan_server_mods(&root, &name, "").ok()?;
            MODS_LIST_CACHE.with(|slot| {
                *slot.borrow_mut() = Some((
                    res.0.name.to_ascii_lowercase(),
                    res.0.clone(),
                    res.1.clone(),
                ));
            });
            Some(res)
        });
        if let Some((target, all_mods)) = loaded {
            let mods: Vec<_> = if kw_lower.is_empty() {
                all_mods
            } else {
                all_mods
                    .into_iter()
                    .filter(|m| {
                        m.name.to_ascii_lowercase().contains(&kw_lower)
                            || m.id.to_ascii_lowercase().contains(&kw_lower)
                            || m.file_name.to_ascii_lowercase().contains(&kw_lower)
                    })
                    .collect()
            };
            window.set_mods_target_server(target.name.clone().into());
            window.set_mods_content_dir(target.content_dir.display().to_string().into());
            let server_key = target.name.to_ascii_lowercase();
            let all_file_keys: std::collections::HashSet<String> = mods
                .iter()
                .map(|m| m.file_name.to_ascii_lowercase())
                .collect();
            let selected_snapshot: std::collections::HashSet<String> =
                SELECTED_MOD_FILES.with(|slot| {
                    let mut guard = slot.borrow_mut();
                    if guard.0 != server_key {
                        guard.0 = server_key.clone();
                        guard.1.clear();
                    } else if kw.trim().is_empty() {
                        guard.1.retain(|k| all_file_keys.contains(k));
                    }
                    guard.1.clone()
                });
            let ui_mods: Vec<UiModItem> = mods
                .into_iter()
                .filter(|m| match status_filter {
                    1 => m.enabled,
                    2 => !m.enabled,
                    _ => true,
                })
                .map(|m| {
                    let is_sel = selected_snapshot.contains(&m.file_name.to_ascii_lowercase());
                    UiModItem {
                        file_name: m.file_name.into(),
                        name: m.name.into(),
                        mod_id: m.id.into(),
                        version: m.version.into(),
                        loader_hint: m.loader_hint.into(),
                        size_label: format_mod_size(m.file_size).into(),
                        authors: m.authors.into(),
                        description: m.description.into(),
                        enabled: m.enabled,
                        selected: is_sel,
                    }
                })
                .collect();
            let selected_count = ui_mods.iter().filter(|m| m.selected).count() as i32;
            window.set_mods_selected_count(selected_count);
            let model = Rc::new(VecModel::from(ui_mods));
            MODS_ITEMS_MODEL.with(|slot| *slot.borrow_mut() = Some(model.clone()));
            window.set_mods_items(ModelRc::from(model));
        }
    } else {
        window.set_mods_target_server("".into());
        window.set_mods_content_dir("".into());
        window.set_mods_selected_count(0);
        let empty_model = Rc::new(VecModel::from(Vec::<UiModItem>::new()));
        MODS_ITEMS_MODEL.with(|slot| *slot.borrow_mut() = Some(empty_model.clone()));
        window.set_mods_items(ModelRc::from(empty_model));
    }

    let ui_queue: Vec<UiModQueueItem> = queue
        .borrow()
        .items()
        .iter()
        .map(|item| UiModQueueItem {
            id: item.id as i32,
            display_name: item.display_name.clone().into(),
            source: item.source_path.clone().into(),
            status_label: item.status.status_label().into(),
            status_code: item.status.status_code(),
            detail: item.detail.clone().into(),
        })
        .collect();
    window.set_mods_queue_items(to_model(ui_queue));
}

fn sync_monitor_ui(
    window: &MainWindow,
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
    reload_disk_metadata: bool,
) {
    sync_monitor_ui_delta(window, monitor, reload_disk_metadata, None);
}

fn sync_monitor_ui_delta(
    window: &MainWindow,
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
    reload_disk_metadata: bool,
    delta: Option<&MonitorPollDelta>,
) {
    let borrowed = monitor.borrow();
    let Some(session) = borrowed.as_ref() else {
        window.set_monitor_server_name("".into());
        window.set_monitor_is_running(false);
        window.set_monitor_is_ready(false);
        window.set_monitor_memory_label("0 MB".into());
        window.set_monitor_cpu_label("0.0%".into());
        window.set_monitor_uptime_label("00:00:00".into());
        window.set_monitor_online_count(0);
        let empty_model = Rc::new(VecModel::<UiConsoleRow>::default());
        MONITOR_CONSOLE_MODEL.with(|slot| *slot.borrow_mut() = Some(empty_model.clone()));
        window.set_monitor_console_rows(ModelRc::from(empty_model));
        return;
    };

    let full_sync = delta.is_none();
    let state_changed = full_sync || delta.is_some_and(|d| d.state_changed);
    let stats_changed = full_sync || state_changed || delta.is_some_and(|d| d.stats_changed);
    let players_changed = full_sync
        || reload_disk_metadata
        || state_changed
        || delta.is_some_and(|d| d.players_changed);
    let console_changed = full_sync || state_changed || delta.is_some_and(|d| d.console_changed);

    if full_sync || state_changed {
        window.set_monitor_server_name(session.server_name().into());
        window.set_monitor_is_running(session.is_running());
        window.set_monitor_is_ready(session.is_ready());
    }
    if stats_changed {
        window.set_monitor_memory_label(format!("{} MB", session.memory_mb()).into());
        window.set_monitor_cpu_label(session.cpu_percent_label().into());
        window.set_monitor_uptime_label(session.uptime_label().into());
    }

    if players_changed {
        let players = session.online_players();
        window.set_monitor_online_count(players.len() as i32);
        let roster = build_player_roster(session.server_dir(), &players);
        let roster_models: Vec<UiMonitorPlayerRow> = roster
            .into_iter()
            .map(|p| UiMonitorPlayerRow {
                name: p.name.into(),
                is_online: p.is_online,
                is_op: p.is_op,
                is_whitelisted: p.is_whitelisted,
                is_banned: p.is_banned,
            })
            .collect();
        window.set_monitor_player_roster(to_model(roster_models));
    }

    if console_changed {
        let bumped;
        let can_incremental =
            delta.is_some_and(|d| !d.full_console_rebuild && !d.appended_rows.is_empty());
        if can_incremental
            && let Some(d) = delta
            && let Some(existing) = MONITOR_CONSOLE_MODEL.with(|slot| slot.borrow().clone())
        {
            for (tag, text, severity) in &d.appended_rows {
                existing.push(UiConsoleRow {
                    tag: tag.clone().into(),
                    text: text.clone().into(),
                    severity: *severity,
                });
            }
            while existing.row_count() > msm_app::console_log::DEFAULT_HIGH_WATERMARK {
                existing.remove(0);
            }
            bumped = true;
        } else {
            let rows: Vec<UiConsoleRow> = session
                .displayed_rows()
                .into_iter()
                .map(|(tag, text, severity)| UiConsoleRow {
                    tag: tag.into(),
                    text: text.into(),
                    severity,
                })
                .collect();
            let row_count = rows.len();
            let model = MONITOR_CONSOLE_MODEL.with(|slot| {
                if let Some(existing) = slot.borrow().clone() {
                    existing.set_vec(rows);
                    existing
                } else {
                    let created = Rc::new(VecModel::from(rows));
                    *slot.borrow_mut() = Some(created.clone());
                    window.set_monitor_console_rows(ModelRc::from(created.clone()));
                    created
                }
            });
            let _ = model;
            bumped = row_count > 0;
        }
        if bumped {
            let next_tick = window.get_monitor_console_scroll_tick().wrapping_add(1);
            window.set_monitor_console_scroll_tick(next_tick);
        }
    }

    if reload_disk_metadata {
        let dir = session.server_dir();
        let summary = load_player_lists_summary(dir);
        window.set_monitor_op_names(to_string_model(&summary.op_names));
        window.set_monitor_whitelist_names(to_string_model(&summary.whitelist_names));
        window.set_monitor_banned_names(to_string_model(&summary.banned_names));
        window.set_monitor_banned_ips(to_string_model(&summary.banned_ips));

        let reports = list_crash_reports(dir);
        let ui_reports: Vec<UiCrashReportRow> = reports
            .iter()
            .map(|r| UiCrashReportRow {
                file_name: r.file_name.clone().into(),
                size_label: r.size_label.clone().into(),
            })
            .collect();
        window.set_monitor_crash_reports(to_model(ui_reports));
        if let Some(first) = reports.first() {
            let current = window.get_monitor_selected_crash_file().to_string();
            if current.is_empty() || !reports.iter().any(|r| r.file_name == current) {
                let text = read_crash_report(dir, &first.file_name).unwrap_or_default();
                window.set_monitor_selected_crash_file(first.file_name.clone().into());
                window.set_monitor_crash_report_content(text.into());
            }
        } else {
            window.set_monitor_selected_crash_file("".into());
            window.set_monitor_crash_report_content("".into());
        }
    }
}

fn refresh_server_list(
    window: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    preferred_selection: Option<&str>,
) {
    let (user_dir, root) = {
        let borrowed = state.borrow();
        (
            borrowed.user_data_dir().clone(),
            borrowed.servers_root_path(),
        )
    };
    window.set_servers_root_label(root.display().to_string().into());

    let rows = if root.as_os_str().is_empty() {
        Vec::new()
    } else {
        SERVER_SIZE_CACHE.with(|cache| {
            match list_servers_with_size_cache(&user_dir, &root, &cache.borrow()) {
                Ok(list) => list,
                Err(err) => {
                    AppLogger::warn("servers", format!("讀取伺服器清單失敗：{err}"));
                    Vec::new()
                }
            }
        })
    };
    let running_count = rows.iter().filter(|r| r.is_running).count();
    state
        .borrow_mut()
        .set_cached_counts(rows.len(), running_count);
    window.set_server_count(rows.len() as i32);
    window.set_running_count(running_count as i32);

    let ui_items: Vec<UiServerItem> = rows.iter().map(to_ui_server_item).collect();
    window.set_server_items(to_model(ui_items));

    if !rows.is_empty()
        && SERVER_SIZE_SCAN_IN_FLIGHT
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Relaxed,
            )
            .is_ok()
    {
        let paths_to_measure: Vec<(String, PathBuf)> = rows
            .iter()
            .map(|r| (r.path.to_ascii_lowercase(), PathBuf::from(&r.path)))
            .collect();
        let weak_sz = window.as_weak();
        std::thread::spawn(move || {
            let computed: Vec<(String, String)> = paths_to_measure
                .into_iter()
                .map(|(key, dir)| {
                    let label = msm_infra::servers::format_size_bytes(
                        msm_infra::servers::calculate_directory_size_bytes(&dir),
                    );
                    (key, label)
                })
                .collect();
            SERVER_SIZE_SCAN_IN_FLIGHT.store(false, std::sync::atomic::Ordering::Release);
            let _ = slint::invoke_from_event_loop(move || {
                SERVER_SIZE_CACHE.with(|cache| {
                    let mut map = cache.borrow_mut();
                    for (k, v) in &computed {
                        map.insert(k.clone(), v.clone());
                    }
                });
                if let Some(w) = weak_sz.upgrade() {
                    let lookup: HashMap<String, String> = computed.into_iter().collect();
                    let current = w.get_server_items();
                    for i in 0..current.row_count() {
                        if let Some(mut item) = current.row_data(i) {
                            let key = item.path.as_str().to_ascii_lowercase();
                            if let Some(label) = lookup.get(&key)
                                && item.size_label.as_str() != label.as_str()
                            {
                                item.size_label = label.clone().into();
                                current.set_row_data(i, item);
                            }
                        }
                    }
                }
            });
        });
    }

    let target_name = preferred_selection
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            let current = window.get_selected_server_name().to_string();
            (!current.is_empty()).then_some(current)
        });

    let selected_row = target_name
        .as_deref()
        .and_then(|name| rows.iter().find(|r| r.name.eq_ignore_ascii_case(name)))
        .or_else(|| rows.first());

    if let Some(row) = selected_row {
        window.set_selected_server_name(row.name.clone().into());
        window.set_selected_server_path(row.path.clone().into());
        let status = if row.is_running {
            format!("執行中  ｜  {}", row.integrity_summary)
        } else {
            format!("已停止  ｜  {}", row.integrity_summary)
        };
        window.set_selected_server_status(status.into());
        window.set_edit_memory_max(row.memory_max_mb.to_string().into());
        window.set_edit_memory_min(
            row.memory_min_mb
                .map(|m| m.to_string())
                .unwrap_or_default()
                .into(),
        );
        window.set_edit_java_path(row.java_path.clone().into());
        window.set_edit_backup_path(row.backup_path.clone().into());
        window.set_edit_jvm_args(row.jvm_args_joined.clone().into());

        let props = load_properties_text(Path::new(&row.path)).unwrap_or_default();
        apply_visual_properties_to_ui(window, &props);
        window.set_properties_text(props.into());
        sync_manage_players_ui(window, Path::new(&row.path));
        let (_, edit_preview) = preview_java_and_recommended_jvm(
            &user_dir,
            &row.minecraft_version,
            &row.java_path,
            row.memory_max_mb,
            0,
        );
        window.set_edit_recommended_jvm_preview(edit_preview.into());
        let interval_hours = ServerRegistryStore::new(&root)
            .find_by_str(&row.name)
            .ok()
            .flatten()
            .map(|c| c.backup_interval_hours())
            .unwrap_or(0);
        let interval_idx = match interval_hours {
            1 => 1,
            3 => 2,
            6 => 3,
            12 => 4,
            24 => 5,
            _ => 0,
        };
        window.set_manage_backup_interval_index(interval_idx);
        window.set_manage_backup_schedule_status(
            format_backup_schedule_status(interval_hours).into(),
        );
        refresh_backups_for(window, &root, &user_dir, &row.name);
    } else {
        window.set_selected_server_name("".into());
        window.set_selected_server_path("".into());
        window.set_selected_server_status("".into());
        window.set_properties_text("".into());
        window.set_backup_files(to_empty_model::<SharedString>());
        window.set_selected_backup_file("".into());
    }
}

fn refresh_backups_for(window: &MainWindow, root: &Path, user_dir: &Path, server_name: &str) {
    let files = list_server_backups(root, user_dir, server_name).unwrap_or_default();
    let current = window.get_selected_backup_file().to_string();
    if current.is_empty() || !files.iter().any(|f| f == &current) {
        window.set_selected_backup_file(files.first().cloned().unwrap_or_default().into());
    }
    window.set_backup_files(to_string_model(&files));
}

fn resolve_current_theme(shell: &AppShellState, caps: &WindowVisualCapabilities) -> ResolvedTheme {
    let prefs = &shell.settings().window_preferences;
    ResolvedTheme::resolve(
        &prefs.theme_mode,
        prefs.custom_accent_color.as_deref(),
        is_system_dark_mode(),
        caps,
    )
}

fn sync_static_metadata(
    window: &MainWindow,
    shell: &AppShellState,
    caps: &WindowVisualCapabilities,
    backend_name: &str,
) {
    window.set_app_version(env!("CARGO_PKG_VERSION").into());
    window.set_os_label(format!("Build {} — {}", caps.build_number, caps.mode_label()).into());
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
    static SOUND_ENABLED_FLAG: Cell<bool> = const { Cell::new(true) };
    static SELECTED_MOD_FILES: RefCell<(String, std::collections::HashSet<String>)> =
        RefCell::new((String::new(), std::collections::HashSet::new()));
    static SERVER_SIZE_CACHE: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    static MONITOR_CONSOLE_MODEL: RefCell<Option<Rc<VecModel<UiConsoleRow>>>> =
        const { RefCell::new(None) };
}

fn set_global_sound_enabled(enabled: bool) {
    SOUND_ENABLED_FLAG.with(|flag| flag.set(enabled));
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
    let _ = play_system_sound(sound_kind, sound_on);

    window.set_toast_title(title.into());
    window.set_toast_message(message.into());
    window.set_toast_severity(severity.as_index());
    window.set_toast_visible(true);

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

fn spawn_data_dir_sizes_refresh(window: &MainWindow, user_data_dir: &Path) {
    let weak = window.as_weak();
    let cache_dir = user_data_dir.join("Cache");
    let log_dir = user_data_dir.join("Logs");
    std::thread::spawn(move || {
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

fn open_dir_with_toast(window: &MainWindow, path: &Path, _sound_on: bool) {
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
    let (hint, preview) =
        preview_java_and_recommended_jvm(user_data_dir, &mc_ver, &java_path, mem_max, loader_idx);
    window.set_create_java_hint(hint.into());
    window.set_create_recommended_jvm_preview(preview.into());
}

fn apply_visual_properties_to_ui(window: &MainWindow, raw_text: &str) {
    let form = ServerPropertiesForm::from_raw(raw_text);
    window.set_prop_port(form.server_port.into());
    window.set_prop_max_players(form.max_players.into());
    window.set_prop_motd(form.motd.into());
    window.set_prop_gamemode_index(form.gamemode_index);
    window.set_prop_difficulty_index(form.difficulty_index);
    window.set_prop_online_mode(form.online_mode);
    window.set_prop_white_list(form.white_list);
    window.set_prop_pvp(form.pvp);
    window.set_prop_allow_flight(form.allow_flight);
    window.set_prop_enable_command_block(form.enable_command_block);
    window.set_prop_hardcore(form.hardcore);
    window.set_prop_view_distance(form.view_distance.into());
    window.set_prop_simulation_distance(form.simulation_distance.into());
    window.set_prop_level_name(form.level_name.into());
    window.set_prop_level_seed(form.level_seed.into());
    let adv = build_advanced_property_entries(raw_text);
    sync_advanced_properties_model(
        window,
        &adv,
        window.get_manage_advanced_prop_category_index(),
        window.get_manage_advanced_prop_search().as_str(),
    );
    ADVANCED_PROPS_CACHE.with(|cell| {
        *cell.borrow_mut() = adv;
    });
}

fn sync_manage_players_ui(window: &MainWindow, server_dir: &Path) {
    let summary = load_player_lists_summary(server_dir);
    window.set_manage_op_names(to_string_model(&summary.op_names));
    window.set_manage_whitelist_names(to_string_model(&summary.whitelist_names));
    window.set_manage_banned_names(to_string_model(&summary.banned_names));
}

thread_local! {
    static ADVANCED_PROPS_CACHE: RefCell<Vec<AdvancedPropertyEntry>> = const { RefCell::new(Vec::new()) };
}

fn sync_advanced_properties_model(
    window: &MainWindow,
    entries: &[AdvancedPropertyEntry],
    category_index: i32,
    keyword: &str,
) {
    let target_cat = match category_index {
        1 => Some("基本設定"),
        2 => Some("遊戲設定"),
        3 => Some("世界設定"),
        4 => Some("網路與安全"),
        5 => Some("遠端與進階"),
        6 => Some("自訂屬性"),
        _ => None,
    };
    let kw_lower = keyword.trim().to_ascii_lowercase();
    let rows: Vec<UiAdvancedPropertyItem> = entries
        .iter()
        .filter(|e| target_cat.is_none_or(|c| e.category == c))
        .filter(|e| {
            kw_lower.is_empty()
                || e.key.to_ascii_lowercase().contains(&kw_lower)
                || e.description.to_ascii_lowercase().contains(&kw_lower)
        })
        .map(|e| UiAdvancedPropertyItem {
            key: e.key.clone().into(),
            category: e.category.clone().into(),
            description: e.description.clone().into(),
            value: e.value.clone().into(),
            control_kind: e.control_kind,
            bool_value: e.bool_value,
            options: to_string_model(&e.options),
            option_index: e.option_index,
        })
        .collect();
    window.set_manage_advanced_properties(to_model(rows));
}

fn trigger_monitor_network_probe(window: &MainWindow, server_dir: &Path) {
    if NETWORK_PROBE_IN_FLIGHT.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let (configured_ip, port) = read_server_bind_endpoint(server_dir);
    let filter = NetworkFilterMode::from_index(window.get_monitor_network_filter_index());
    window.set_monitor_network_source_label(if configured_ip.is_some() {
        "指定 server-ip".into()
    } else {
        "探測中...".into()
    });
    window.set_monitor_network_is_bound_ip(configured_ip.is_some());
    window.set_monitor_network_port(i32::from(port));
    window.set_monitor_network_port_status("正在檢查通訊埠與連線位址...".into());
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let status = NetworkProbeService::probe_with_options_blocking(
            configured_ip.as_deref(),
            port,
            filter,
        );
        NETWORK_PROBE_IN_FLIGHT.store(false, std::sync::atomic::Ordering::Release);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            w.set_monitor_network_source_label(status.source_label.into());
            w.set_monitor_network_ip_raw(status.ip_address.into());
            w.set_monitor_network_ip_masked(status.masked_ip.into());
            w.set_monitor_network_port(i32::from(status.port));
            w.set_monitor_network_is_vpn(status.is_vpn);
            w.set_monitor_network_is_bound_ip(status.is_bound_ip);
            w.set_monitor_network_port_open(status.external_port_open);
            w.set_monitor_network_local_open(status.local_port_open);
            w.set_monitor_network_port_status(status.port_status_label.into());
        });
    });
}
