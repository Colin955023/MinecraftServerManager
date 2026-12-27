//! 確認對話框統一分派回呼。

use crate::*;

fn collect_running_sessions(
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
    bg: &Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
) -> Vec<ServerMonitorSession> {
    let mut to_stop = Vec::new();
    if let Some(session) = monitor.borrow_mut().take()
        && session.is_running()
    {
        to_stop.push(session);
    }
    for (_, session) in std::mem::take(&mut *bg.borrow_mut()) {
        if session.is_running() {
            to_stop.push(session);
        }
    }
    to_stop
}

fn restore_running_sessions(
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
    bg: &Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
    mut sessions: Vec<ServerMonitorSession>,
) -> Vec<String> {
    sessions.retain(ServerMonitorSession::is_running);
    let names = sessions
        .iter()
        .map(|session| session.server_name().to_owned())
        .collect();
    if monitor.borrow().is_none() && !sessions.is_empty() {
        *monitor.borrow_mut() = Some(sessions.remove(0));
    }
    let mut background = bg.borrow_mut();
    for session in sessions {
        background.insert(session.server_name().to_ascii_lowercase(), session);
    }
    names
}

fn restore_and_toast_stop_failure(
    win: &MainWindow,
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
    bg: &Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
    failed: Vec<ServerMonitorSession>,
    title: &str,
    message_prefix: &str,
) {
    let names = restore_running_sessions(monitor, bg, failed);
    show_toast(
        win,
        title,
        &format!("{message_prefix}{}", names.join(", ")),
        ToastSeverity::Error,
    );
}

fn spawn_graceful_shutdown(
    w: &MainWindow,
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
    bg: &Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
    confirm_slot: &Rc<RefCell<Option<PendingConfirmAction>>>,
    user_dir: PathBuf,
) {
    let mut to_stop = collect_running_sessions(monitor, bg);
    let mon_restore = monitor.clone();
    let bg_restore = bg.clone();
    let confirm_restore = confirm_slot.clone();
    let shutdown_guard = ShutdownFlightGuard::acquire();
    spawn_ui_task(
        w,
        "正在安全停止執行中的伺服器（最多等待 30 秒）...",
        move || {
            msm_app::monitor_view::stop_all_sessions(
                &mut to_stop,
                &user_dir,
                Duration::from_secs(30),
                false,
            )
        },
        move |win, still_running| {
            drop(shutdown_guard);
            if still_running.is_empty() {
                request_confirmed_close(&win, false);
                return;
            }
            let names: Vec<String> = still_running
                .iter()
                .map(|s| s.server_name().to_owned())
                .collect();
            let mut iter = still_running.into_iter();
            if mon_restore.borrow().is_none()
                && let Some(first) = iter.next()
            {
                *mon_restore.borrow_mut() = Some(first);
            }
            let mut bg_map = bg_restore.borrow_mut();
            for s in iter {
                bg_map.insert(s.server_name().to_ascii_lowercase(), s);
            }
            drop(bg_map);
            *confirm_restore.borrow_mut() = Some(PendingConfirmAction::ConfirmForceKillShutdown);
            win.set_confirm_title("伺服器尚未完成停止".into());
            win.set_confirm_message(format!(
                "以下伺服器在 30 秒後仍未完成存檔與退出：\n• {}\n\n是否繼續等待 30 秒，或立即強制結束？",
                names.join("\n• ")
            ).into());
            win.set_confirm_ok_text("強制結束並關閉".into());
            win.set_confirm_secondary_text("繼續等待".into());
            win.set_confirm_cancel_text("取消".into());
            win.set_confirm_danger(true);
            win.set_confirm_visible(true);
        },
    );
}

pub(crate) fn register(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;
    let monitor = ctx.monitor;
    let background_monitors = ctx.background_monitors;
    let mods_queue = ctx.mods_queue;
    let mods_keyword = ctx.mods_keyword;
    let pending_confirm = ctx.pending_confirm;
    let caps = ctx.caps;
    // 確認對話框回呼
    {
        let state_ok = state.clone();
        let monitor_ok = monitor.clone();
        let bg_mon_ok = background_monitors.clone();
        let q_ok = mods_queue.clone();
        let kw_ok = mods_keyword.clone();
        let confirm_ok = pending_confirm.clone();
        let weak_ok = window.as_weak();
        window.on_confirm_accepted(move || {
            let action = confirm_ok.borrow_mut().take();
            let Some(w) = weak_ok.upgrade() else {
                return;
            };
            let Some(action) = action else {
                return;
            };
            let root = state_ok.borrow().servers_root_path();
            match action {
                PendingConfirmAction::DeleteServer { name, delete_files } => {
                    let state_done = state_ok.clone();
                    let confirm_done = confirm_ok.clone();
                    let name_bg = name.clone();
                    let root_bg = root;
                    spawn_ui_task(
                        &w,
                        &format!("正在刪除伺服器「{name}」..."),
                        move || {
                            let backup_info = get_server_backup_files_if_any(&root_bg, &name_bg);
                            let res = delete_server(&root_bg, &name_bg, delete_files);
                            (res, backup_info)
                        },
                        move |w, (res, backup_info)| match res {
                            Ok(()) => {
                                AppLogger::info(
                                    "server",
                                    format!(
                                        "已刪除伺服器：{name}（同時刪除資料夾={delete_files}）"
                                    ),
                                );
                                w.set_selected_server_name("".into());
                                refresh_server_list(&w, &state_done, None);
                                if let Some((backup_dir, count)) = backup_info {
                                    if confirm_done.borrow().is_none() {
                                        *confirm_done.borrow_mut() =
                                            Some(PendingConfirmAction::DeleteServerBackups {
                                                server_name: name.clone(),
                                                backup_dir: backup_dir.clone(),
                                            });
                                        show_confirm(
                                            &w,
                                            "是否一併刪除備份檔案？",
                                            &format!(
                                                "偵測到「{name}」仍有 {count} 個備份檔案位於：
{}

是否要一併刪除這些備份？",
                                                backup_dir.display()
                                            ),
                                            "一併刪除備份",
                                            true,
                                        );
                                    } else {
                                        show_toast(
                                            &w,
                                            "已刪除伺服器",
                                            &format!(
                                                "「{name}」仍有 {count} 個備份檔案保留於：{}",
                                                backup_dir.display()
                                            ),
                                            ToastSeverity::Warning,
                                        );
                                    }
                                }
                            }
                            Err(err) => {
                                AppLogger::warn_with_detail(
                                    "server",
                                    format!("刪除伺服器失敗：{name}"),
                                    &err,
                                );
                                show_toast(
                                    &w,
                                    "刪除伺服器失敗",
                                    &err.to_string(),
                                    ToastSeverity::Error,
                                );
                            }
                        },
                    );
                }
                PendingConfirmAction::DeleteServerBackups {
                    server_name,
                    backup_dir,
                } => match delete_server_backups_for(&root, &server_name, &backup_dir) {
                    Ok(removed) => {
                        show_toast(
                            &w,
                            "已刪除備份檔案",
                            &format!("已清除「{server_name}」的 {removed} 個備份檔案。"),
                            ToastSeverity::Success,
                        );
                    }
                    Err(err) => {
                        show_toast(&w, "刪除備份失敗", &err.to_string(), ToastSeverity::Error);
                    }
                },

                PendingConfirmAction::DeleteMods { dir, file_names } => {
                    let term = dir
                        .file_name()
                        .and_then(|s| s.to_str())
                        .filter(|s| s.eq_ignore_ascii_case("plugins"))
                        .map(|_| "外掛")
                        .unwrap_or("模組");
                    let mut deleted: Vec<String> = Vec::new();
                    let mut failures: Vec<String> = Vec::new();
                    for file_name in &file_names {
                        match delete_server_mod(&dir, file_name) {
                            Ok(()) => deleted.push(file_name.clone()),
                            Err(err) => {
                                AppLogger::warn_with_detail(
                                    "mods",
                                    format!("刪除{term}失敗 ({file_name})"),
                                    &err,
                                );
                                failures.push(format!("{file_name}：{err}"));
                            }
                        }
                    }
                    if !deleted.is_empty() {
                        SELECTED_MOD_FILES.with(|slot| {
                            let mut sel = slot.borrow_mut();
                            for name in &deleted {
                                sel.1.remove(&name.to_ascii_lowercase());
                            }
                        });
                        refresh_mods_ui(&w, &state_ok, &q_ok, &kw_ok, None);
                    }
                    if failures.is_empty() {
                        let msg = if deleted.len() == 1 {
                            format!("已刪除{term}「{}」", deleted[0])
                        } else {
                            format!("已刪除 {} 個{term}", deleted.len())
                        };
                        show_toast(&w, &format!("刪除{term}完成"), &msg, ToastSeverity::Success);
                    } else if deleted.is_empty() {
                        show_toast(
                            &w,
                            &format!("刪除{term}失敗"),
                            &failures.join("；"),
                            ToastSeverity::Error,
                        );
                    } else {
                        show_toast(
                            &w,
                            &format!("部分{term}刪除失敗"),
                            &format!(
                                "已刪除 {} 個{term}，{} 個失敗：{}",
                                deleted.len(),
                                failures.len(),
                                failures.join("；")
                            ),
                            ToastSeverity::Warning,
                        );
                    }
                }
                PendingConfirmAction::RestoreBackup {
                    server_name,
                    file_name,
                } => {
                    let user_dir = state_ok.borrow().user_data_dir().clone();
                    let state_done = state_ok.clone();
                    let busy = format!("正在還原 {server_name} 備份...");
                    spawn_ui_task(
                        &w,
                        &busy,
                        move || {
                            restore_server_backup(&root, &user_dir, &server_name, &file_name)
                                .map(|()| (server_name, file_name))
                        },
                        move |w, res| match res {
                            Ok((srv, restored)) => {
                                refresh_server_list(&w, &state_done, Some(&srv));
                                AppLogger::info("backup", format!("已還原 {srv}：{restored}"));
                                show_toast(
                                    &w,
                                    "還原完成",
                                    &format!("已還原 {restored}（並保留現場診斷日誌）"),
                                    ToastSeverity::Success,
                                );
                            }
                            Err(err) => {
                                AppLogger::warn("backup", format!("還原備份失敗：{err}"));
                                show_toast(
                                    &w,
                                    "還原備份失敗",
                                    &err.to_string(),
                                    ToastSeverity::Error,
                                );
                            }
                        },
                    );
                }
                PendingConfirmAction::DeleteBackup {
                    server_name,
                    file_name,
                } => {
                    let Some(backup_dir) = ServerRegistryStore::new(&root)
                        .find_by_str(&server_name)
                        .ok()
                        .flatten()
                        .and_then(|c| {
                            let bp = c.backup_path().trim();
                            (!bp.is_empty()).then(|| PathBuf::from(bp))
                        })
                    else {
                        show_toast(
                            &w,
                            "刪除備份失敗",
                            "尚未設定外部備份目錄。",
                            ToastSeverity::Warning,
                        );
                        return;
                    };
                    match delete_server_backup(&root, &backup_dir, &server_name, &file_name) {
                        Ok(()) => {
                            refresh_server_list(&w, &state_ok, Some(&server_name));
                        }
                        Err(err) => {
                            show_toast(&w, "刪除備份失敗", &err.to_string(), ToastSeverity::Error);
                        }
                    }
                }
                PendingConfirmAction::DeleteCrashReport { dir, file_name } => {
                    match delete_crash_report(&dir, &file_name) {
                        Ok(()) => {
                            w.set_monitor_selected_crash_file("".into());
                            w.set_monitor_crash_report_content("".into());
                            sync_monitor_ui(&w, &monitor_ok, true);
                        }
                        Err(err) => {
                            show_toast(
                                &w,
                                "刪除崩潰報告失敗",
                                &err.to_string(),
                                ToastSeverity::Error,
                            );
                        }
                    }
                }
                PendingConfirmAction::ForceKillMonitorServer => {
                    let user_dir = state_ok.borrow().user_data_dir().clone();
                    let session_opt = monitor_ok.borrow_mut().take();
                    let Some(mut session) = session_opt else {
                        show_toast(
                            &w,
                            "強制終止失敗",
                            "尚未選擇監控的伺服器",
                            ToastSeverity::Error,
                        );
                        return;
                    };
                    let monitor_done = monitor_ok.clone();
                    let state_done = state_ok.clone();
                    spawn_ui_task(
                        &w,
                        "正在強制終止伺服器行程...",
                        move || {
                            let res = session.force_kill(&user_dir);
                            let warnings = session.take_warnings();
                            (session, res, warnings)
                        },
                        move |w, (session, res, warnings)| {
                            if monitor_done.borrow().is_none() {
                                *monitor_done.borrow_mut() = Some(session);
                            }
                            sync_monitor_ui(&w, &monitor_done, true);
                            refresh_server_list(&w, &state_done, None);
                            match res {
                                Ok(()) => {
                                    AppLogger::warn(
                                        "monitor",
                                        "使用者已強制終止執行中的伺服器行程",
                                    );
                                    show_toast(
                                        &w,
                                        "已強制終止",
                                        "伺服器行程已結束。",
                                        ToastSeverity::Warning,
                                    );
                                    for warn_msg in warnings {
                                        show_toast(
                                            &w,
                                            "登記表警告",
                                            &warn_msg,
                                            ToastSeverity::Warning,
                                        );
                                    }
                                }
                                Err(err) => {
                                    AppLogger::warn("monitor", format!("強制終止失敗：{err}"));
                                    show_toast(
                                        &w,
                                        "強制終止失敗",
                                        &err.to_string(),
                                        ToastSeverity::Error,
                                    );
                                }
                            }
                        },
                    );
                }
                PendingConfirmAction::ResetCreateForm => {
                    let user_dir = state_ok.borrow().user_data_dir().clone();
                    CREATE_CATALOG_GEN.with(|g| g.set(g.get().wrapping_add(1)));
                    w.set_create_loader_index(0);
                    let cached_mc = try_read_cached_mc_versions(&user_dir, 0).unwrap_or_default();
                    let picked_mc = cached_mc.first().cloned().unwrap_or_default();
                    if !cached_mc.is_empty() {
                        let mc_model: Vec<SharedString> =
                            cached_mc.iter().map(|v| v.clone().into()).collect();
                        w.set_create_mc_versions(to_model(mc_model));
                    }
                    // 同時重設 current-index 與 value，強制 Slint ComboBox 切回最新預設版本
                    w.set_create_mc_version_index(0);
                    w.set_create_mc_version(picked_mc.clone().into());
                    w.set_create_name(default_server_name_for(0, &picked_mc).into());
                    if !picked_mc.is_empty()
                        && let Some(lv) = try_read_cached_loader_versions(&user_dir, 0, &picked_mc)
                    {
                        let lv_model: Vec<SharedString> =
                            lv.iter().map(|v| v.clone().into()).collect();
                        w.set_create_loader_versions(to_model(lv_model));
                        w.set_create_loader_version(lv.first().cloned().unwrap_or_default().into());
                    } else {
                        w.set_create_loader_versions(to_empty_model::<SharedString>());
                        w.set_create_loader_version("".into());
                    }
                    w.set_create_memory_max("4096".into());
                    w.set_create_memory_min("1024".into());
                    w.set_create_use_recommended_jvm(true);
                    w.set_create_jvm_args("".into());
                    w.set_create_java_path("".into());
                    w.set_create_java_hint("留空將自動偵測並使用本機相容 Java".into());
                    w.set_create_accept_eula(false);
                    refresh_create_jvm_preview(&w, &user_dir);
                    AppLogger::info("create", "已重設建立伺服器表單為預設值");
                }
                PendingConfirmAction::ApplyUiScaleAndRestart {
                    percent,
                    previous_index,
                } => {
                    let any_running = monitor_ok
                        .borrow()
                        .as_ref()
                        .is_some_and(ServerMonitorSession::is_running)
                        || bg_mon_ok
                            .borrow()
                            .values()
                            .any(ServerMonitorSession::is_running);
                    if any_running {
                        w.set_ui_scale_index(previous_index);
                        show_toast(
                            &w,
                            "無法立即重新啟動",
                            "尚有伺服器正在執行中，請先安全停服後再調整介面縮放倍率。",
                            ToastSeverity::Warning,
                        );
                        return;
                    }
                    if msm_app::server_pages::has_active_init_verification() {
                        w.set_ui_scale_index(previous_index);
                        show_toast(
                            &w,
                            "無法立即重新啟動",
                            "伺服器正在進行初次啟動驗證，請等待完成後再調整介面縮放倍率。",
                            ToastSeverity::Warning,
                        );
                        return;
                    }
                    if let Err(err) = state_ok.borrow_mut().set_ui_scale(percent) {
                        w.set_ui_scale_index(previous_index);
                        show_toast(
                            &w,
                            "儲存縮放倍率失敗",
                            &err.to_string(),
                            ToastSeverity::Error,
                        );
                        return;
                    }
                    let Ok(exe) = std::env::current_exe() else {
                        show_toast(
                            &w,
                            "無法自動重新啟動",
                            "設定已儲存，但無法取得目前執行檔路徑，請手動重新開啟程式。",
                            ToastSeverity::Warning,
                        );
                        return;
                    };
                    // 關閉日誌檔控制代碼、釋放單一執行個體鎖並移除繼承之舊 SLINT_SCALE_FACTOR，避免新行程遭遇 os error 32
                    AppLogger::close_global_for_cleanup();
                    INSTANCE_GUARD.with(|cell| {
                        let _ = cell.borrow_mut().take();
                    });
                    let weak_restart = w.as_weak();
                    let state_restart = state_ok.clone();
                    let shutdown_guard = ShutdownFlightGuard::acquire();
                    Timer::single_shot(Duration::from_millis(120), move || {
                        let _shutdown_guard = shutdown_guard;
                        let Some(win) = weak_restart.upgrade() else {
                            return;
                        };
                        match Command::new(exe).env_remove("SLINT_SCALE_FACTOR").spawn() {
                            Ok(_) => {
                                request_confirmed_close(&win, false);
                            }
                            Err(err) => {
                                let user_dir = state_restart.borrow().user_data_dir().clone();
                                let log_reopen_err = AppLogger::init_global(&user_dir.join("Logs"))
                                    .err()
                                    .map(|e| format!("（日誌重開失敗：{e}）"))
                                    .unwrap_or_default();
                                if let Ok(Some(guard)) =
                                    SingleInstanceGuard::try_acquire(SINGLE_INSTANCE_MUTEX_NAME)
                                {
                                    INSTANCE_GUARD.with(|cell| {
                                        *cell.borrow_mut() = Some(guard);
                                    });
                                }
                                AppLogger::warn("ui", format!("自動重新啟動失敗：{err}"));
                                show_toast(
                                    &win,
                                    "無法自動重新啟動",
                                    &format!("設定已儲存，請手動重新啟動程式：{err}{log_reopen_err}"),
                                    ToastSeverity::Warning,
                                );
                            }
                        }
                    });
                }
                PendingConfirmAction::ResetAccentColor => {
                    let (save_res, resolved) = {
                        let mut borrowed = state_ok.borrow_mut();
                        let res = borrowed.set_accent_color(None);
                        let resolved = resolve_current_theme(&borrowed);
                        (res, resolved)
                    };
                    match save_res {
                        Ok(_) => {
                            w.set_accent_input("#0078D4".into());
                            apply_theme_to_ui(&w, &resolved, &caps);
                            AppLogger::info("theme", "已還原預設強調色：#0078D4");
                        }
                        Err(err) => {
                            AppLogger::warn("theme", format!("還原預設強調色失敗：{err}"));
                            show_toast(
                                &w,
                                "套用強調色失敗",
                                &err.to_string(),
                                ToastSeverity::Error,
                            );
                        }
                    }
                }
                PendingConfirmAction::OpenJavaPageForInstall { required_major } => {
                    let u_dir = state_ok.borrow().user_data_dir().clone();
                    w.invoke_navigate_requested(NavPage::Java.as_index());
                    if let Some(install_idx) = super::java_settings::refresh_java_install_versions(
                        &w,
                        &u_dir,
                        Some(required_major),
                    ) {
                        w.set_java_selected_install_index(install_idx);
                    }
                    w.set_java_status_text(
                        format!("正在掃描本機 Java，已自動為您選取 Java {required_major}，請點選「安裝選定版本」。")
                            .into(),
                    );
                }
                PendingConfirmAction::UninstallJavaPackage { package_id } => {
                    let busy = format!("正在透過 winget 解除安裝 {package_id}...");
                    let state_done = state_ok.clone();
                    spawn_ui_task(
                        &w,
                        &busy,
                        move || uninstall_java_package(&package_id).map(|()| package_id),
                        move |w, res| match res {
                            Ok(pkg) => {
                                spawn_java_scan(&w, &state_done, true);
                                refresh_server_list(&w, &state_done, None);
                                AppLogger::info("java", format!("已解除安裝 {pkg}"));
                                show_toast(
                                    &w,
                                    "Java 已解除安裝",
                                    &format!("已解除安裝 {pkg}"),
                                    ToastSeverity::Success,
                                );
                            }
                            Err(err) => {
                                AppLogger::warn_with_detail("java", "Java 解除安裝失敗", &err);
                                show_toast(
                                    &w,
                                    "Java 解除安裝失敗",
                                    &err.to_string(),
                                    ToastSeverity::Error,
                                );
                            }
                        },
                    );
                }
                PendingConfirmAction::OpenExportedFile { path } => {
                    if let Err(err) = Command::new("explorer.exe").arg(&path).spawn() {
                        show_toast(
                            &w,
                            "開啟檔案總管失敗",
                            &format!("無法自動開啟匯出檔案（{}）：{err}", path.display()),
                            ToastSeverity::Warning,
                        );
                    }
                }
                PendingConfirmAction::OpenModsCheckUpdatesAfterUpgrade { server_name } => {
                    w.invoke_navigate_requested(NavPage::Mods.as_index());
                    w.invoke_mods_select_server_requested(server_name.into());
                    w.invoke_mods_select_all_requested(true);
                    w.invoke_mods_check_updates_requested();
                }
                PendingConfirmAction::EnterTrialMode => {
                    let res = state_ok.borrow_mut().enter_trial_mode();
                    match res {
                        Ok(trial_servers_root) => {
                            let root_str = trial_servers_root.display().to_string();
                            w.set_is_trial_mode(true);
                            w.set_servers_root_label(root_str.clone().into());
                            w.set_data_dir_label(
                                state_ok
                                    .borrow()
                                    .user_data_dir()
                                    .display()
                                    .to_string()
                                    .into(),
                            );
                            w.set_needs_initial_setup(false);
                            refresh_server_list(&w, &state_ok, None);
                            show_toast(
                                &w,
                                "已進入試用模式",
                                "關閉後可選擇清除或保留；欲轉正式使用請重新啟動並選擇正式伺服器存放目錄。",
                                ToastSeverity::Info,
                            );
                            AppLogger::info("trial", format!("已進入試用模式：{root_str}"));
                        }
                        Err(err) => {
                            AppLogger::warn("trial", format!("進入試用模式失敗：{err}"));
                            show_toast(
                                &w,
                                "無法進入試用模式",
                                &err.to_string(),
                                ToastSeverity::Error,
                            );
                        }
                    }
                }
                PendingConfirmAction::CloseTrialMode => {
                    let mut to_stop = collect_running_sessions(&monitor_ok, &bg_mon_ok);
                    let (user_dir, (trial_dir, official_dir)) = {
                        let borrowed = state_ok.borrow();
                        (
                            borrowed.user_data_dir().clone(),
                            borrowed.trial_cleanup_targets(),
                        )
                    };
                    let mon_restore = monitor_ok.clone();
                    let bg_restore = bg_mon_ok.clone();
                    let shutdown_guard = ShutdownFlightGuard::acquire();
                    spawn_ui_task(
                        &w,
                        "正在停止試用伺服器並清除資料...",
                        move || {
                            let still_running = msm_app::monitor_view::stop_all_sessions(
                                &mut to_stop,
                                &user_dir,
                                Duration::from_secs(30),
                                true,
                            );
                            if still_running.is_empty() {
                                msm_app::app_shell::cleanup_trial_dirs(
                                    trial_dir.as_deref(),
                                    official_dir.as_deref(),
                                );
                            }
                            still_running
                        },
                        move |win, still_running| {
                            drop(shutdown_guard);
                            if !still_running.is_empty() {
                                restore_and_toast_stop_failure(
                                    &win,
                                    &mon_restore,
                                    &bg_restore,
                                    still_running,
                                    "無法清除試用資料",
                                    "以下伺服器無法停止，為保護資料已取消刪除：",
                                );
                                return;
                            }
                            request_confirmed_close(&win, true);
                        },
                    );
                }
                PendingConfirmAction::ShutdownWithRunningServers => {
                    let user_dir = state_ok.borrow().user_data_dir().clone();
                    spawn_graceful_shutdown(&w, &monitor_ok, &bg_mon_ok, &confirm_ok, user_dir);
                }
                PendingConfirmAction::ConfirmForceKillShutdown => {
                    let user_dir = state_ok.borrow().user_data_dir().clone();
                    let mut to_stop = collect_running_sessions(&monitor_ok, &bg_mon_ok);
                    let monitor_restore = monitor_ok.clone();
                    let bg_restore = bg_mon_ok.clone();
                    let shutdown_guard = ShutdownFlightGuard::acquire();
                    spawn_ui_task(
                        &w,
                        "正在強制結束尚未退出的伺服器...",
                        move || {
                        let mut failed = Vec::new();
                        for mut session in to_stop.drain(..) {
                            if session.is_running()
                                && let Err(err) = session.force_kill(&user_dir)
                            {
                                AppLogger::error(
                                    "monitor",
                                    format!(
                                        "關閉程式前強制終止伺服器失敗 ({}): {err}",
                                        session.server_name()
                                    ),
                                );
                                failed.push(session);
                            }
                        }
                        failed
                        },
                        move |win, failed| {
                            drop(shutdown_guard);
                            if !failed.is_empty() {
                                restore_and_toast_stop_failure(
                                    &win,
                                    &monitor_restore,
                                    &bg_restore,
                                    failed,
                                    "無法安全關閉程式",
                                    "以下伺服器仍無法停止，程式保持開啟以保留行程追蹤：",
                                );
                                return;
                            }
                            request_confirmed_close(&win, false);
                        },
                    );
                }
                PendingConfirmAction::PromptAppUpdate { .. } => {
                    w.invoke_apply_update_requested();
                }
                PendingConfirmAction::TerminateOrphanServers { orphans } => {
                    let user_dir = state_ok.borrow().user_data_dir().clone();
                    let state_done = state_ok.clone();
                    spawn_ui_task(
                        &w,
                        "正在強制終止遺留的伺服器行程...",
                        move || {
                            let registry = msm_infra::RunningServerRegistry::with_win32(&user_dir);
                            let mut failed = Vec::new();
                            for orphan in orphans {
                                match registry.terminate(&orphan) {
                                    Ok(true) => {}
                                    Ok(false) => failed.push(format!(
                                        "• {}（PID {}）",
                                        orphan.server_name, orphan.pid
                                    )),
                                    Err(err) => {
                                        AppLogger::warn_with_detail(
                                            "startup",
                                            format!(
                                                "終止遺留伺服器行程失敗：{} (PID {})",
                                                orphan.server_name, orphan.pid
                                            ),
                                            &err,
                                        );
                                        failed.push(format!(
                                            "• {}（PID {}）：{err}",
                                            orphan.server_name, orphan.pid
                                        ));
                                    }
                                }
                            }
                            failed
                        },
                        move |win, failed| {
                            refresh_server_list(&win, &state_done, None);
                            if failed.is_empty() {
                                show_toast(
                                    &win,
                                    "已終止遺留的伺服器行程",
                                    "所有偵測到的殘留行程皆已結束。",
                                    ToastSeverity::Success,
                                );
                            } else {
                                show_toast(
                                    &win,
                                    "終止遺留行程失敗",
                                    &format!(
                                        "下列伺服器行程無法終止，請至工作管理員手動結束：\n{}",
                                        failed.join("\n")
                                    ),
                                    ToastSeverity::Error,
                                );
                            }
                        },
                    );
                }
            }
        });
    }
    {
        let confirm_sec = pending_confirm.clone();
        let weak_sec = window.as_weak();
        let monitor_sec = monitor.clone();
        let bg_sec = background_monitors.clone();
        let state_sec = state.clone();
        window.on_confirm_secondary_clicked(move || {
            let action = confirm_sec.borrow_mut().take();
            let Some(w) = weak_sec.upgrade() else {
                return;
            };
            match action {
                Some(PendingConfirmAction::CloseTrialMode) => {
                    let mut to_stop = collect_running_sessions(&monitor_sec, &bg_sec);
                    let user_dir = state_sec.borrow().user_data_dir().clone();
                    let monitor_restore = monitor_sec.clone();
                    let bg_restore = bg_sec.clone();
                    let shutdown_guard = ShutdownFlightGuard::acquire();
                    spawn_ui_task(
                        &w,
                        "正在安全停止試用伺服器並保留資料...",
                        move || {
                            msm_app::monitor_view::stop_all_sessions(
                                &mut to_stop,
                                &user_dir,
                                Duration::from_secs(30),
                                true,
                            )
                        },
                        move |win, still_running| {
                            drop(shutdown_guard);
                            if !still_running.is_empty() {
                                restore_and_toast_stop_failure(
                                    &win,
                                    &monitor_restore,
                                    &bg_restore,
                                    still_running,
                                    "無法安全關閉程式",
                                    "以下伺服器仍無法停止，程式保持開啟以保留行程追蹤：",
                                );
                                return;
                            }
                            request_confirmed_close(&win, false);
                        },
                    );
                }
                Some(PendingConfirmAction::ConfirmForceKillShutdown) => {
                    let user_dir = state_sec.borrow().user_data_dir().clone();
                    spawn_graceful_shutdown(&w, &monitor_sec, &bg_sec, &confirm_sec, user_dir);
                }
                Some(PendingConfirmAction::PromptAppUpdate { release_page_url }) => {
                    let safe_url = if msm_infra::updater::GitHubReleaseTrustPolicy::is_trusted_release_page_url(
                        &release_page_url,
                    ) {
                        release_page_url
                    } else {
                        msm_infra::updater::DEFAULT_RELEASE_PAGE_URL.to_owned()
                    };
                    w.invoke_open_url_requested(safe_url.into());
                }
                _ => {}
            }
        });
    }
    {
        let confirm_cancel = pending_confirm.clone();
        let weak_cancel = window.as_weak();
        window.on_confirm_cancelled(move || {
            if let Some(PendingConfirmAction::ApplyUiScaleAndRestart { previous_index, .. }) =
                confirm_cancel.borrow_mut().take()
                && let Some(w) = weak_cancel.upgrade()
            {
                w.set_ui_scale_index(previous_index);
            }
        });
    }
}
