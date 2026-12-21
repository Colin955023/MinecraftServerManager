//! 確認對話框統一分派回呼。

use crate::*;

pub(crate) fn register(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;
    let monitor = ctx.monitor;
    let background_monitors = ctx.background_monitors;
    let mods_queue = ctx.mods_queue;
    let mods_keyword = ctx.mods_keyword;
    let pending_confirm = ctx.pending_confirm;
    let restored_bounds = ctx.restored_bounds;
    let caps = ctx.caps;
    // 確認對話框回呼
    {
        let state_ok = state.clone();
        let monitor_ok = monitor.clone();
        let bg_mon_ok = background_monitors.clone();
        let bounds_ok = restored_bounds.clone();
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
            let (root, _sound_on) = {
                let borrowed = state_ok.borrow();
                (
                    borrowed.servers_root_path(),
                    borrowed.sound_effects_enabled(),
                )
            };
            match action {
                PendingConfirmAction::DeleteServer { name, delete_files } => {
                    let backup_info = get_server_backup_files_if_any(&root, &name);
                    match delete_server(&root, &name, delete_files) {
                        Ok(()) => {
                            w.set_selected_server_name("".into());
                            refresh_server_list(&w, &state_ok, None);
                            if let Some((backup_dir, count)) = backup_info {
                                *confirm_ok.borrow_mut() =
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
                            }
                        }
                        Err(err) => {
                            show_toast(
                                &w,
                                "刪除伺服器失敗",
                                &err.to_string(),
                                ToastSeverity::Error,
                            );
                        }
                    }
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

                PendingConfirmAction::DeleteMod { dir, file_name } => {
                    match delete_server_mod(&dir, &file_name) {
                        Ok(()) => {
                            refresh_mods_ui(&w, &state_ok, &q_ok, &kw_ok, None);
                        }
                        Err(err) => {
                            show_toast(&w, "刪除模組失敗", &err.to_string(), ToastSeverity::Error);
                        }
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
                    let result = {
                        let mut guard = monitor_ok.borrow_mut();
                        match guard.as_mut() {
                            Some(session) => session.force_kill(&user_dir),
                            None => Err(msm_core::CoreError::validation("尚未選擇監控的伺服器")),
                        }
                    };
                    match result {
                        Ok(()) => {
                            sync_monitor_ui(&w, &monitor_ok, true);
                            refresh_server_list(&w, &state_ok, None);
                            AppLogger::warn("monitor", "使用者已強制終止執行中的伺服器行程");
                            show_toast(
                                &w,
                                "已強制終止",
                                "伺服器行程已結束。",
                                ToastSeverity::Warning,
                            );
                        }
                        Err(err) => {
                            AppLogger::warn("monitor", format!("強制終止失敗：{err}"));
                            show_toast(&w, "強制終止失敗", &err.to_string(), ToastSeverity::Error);
                        }
                    }
                }
                PendingConfirmAction::ResetCreateForm => {
                    let user_dir = state_ok.borrow().user_data_dir().clone();
                    CREATE_FORM_GEN.with(|g| g.set(g.get().wrapping_add(1)));
                    w.set_create_loader_index(0);
                    let cached_mc = try_read_cached_mc_versions(&user_dir, 0).unwrap_or_default();
                    let picked_mc = cached_mc
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "1.21.4".to_owned());
                    if !cached_mc.is_empty() {
                        let mc_model: Vec<SharedString> =
                            cached_mc.iter().map(|v| v.clone().into()).collect();
                        w.set_create_mc_versions(to_model(mc_model));
                    }
                    w.set_create_mc_version(picked_mc.clone().into());
                    w.set_create_name(default_server_name_for(0, &picked_mc).into());
                    if let Some(lv) = try_read_cached_loader_versions(&user_dir, 0, &picked_mc) {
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
                    w.set_create_java_hint("".into());
                    w.set_create_accept_eula(false);
                    refresh_create_jvm_preview(&w, &user_dir);
                    AppLogger::info("create", "已重設建立伺服器表單為預設值");
                }
                PendingConfirmAction::ResetCreateJvm => {
                    let user_dir = state_ok.borrow().user_data_dir().clone();
                    w.set_create_use_recommended_jvm(true);
                    w.set_create_jvm_args("".into());
                    refresh_create_jvm_preview(&w, &user_dir);
                    AppLogger::info("create", "已重設建立伺服器 JVM 參數為推薦預設值");
                }
                PendingConfirmAction::ResetAccentColor => {
                    let (save_res, resolved) = {
                        let mut borrowed = state_ok.borrow_mut();
                        let res = borrowed.set_accent_color(None);
                        let resolved = resolve_current_theme(&borrowed, &caps);
                        (res, resolved)
                    };
                    match save_res {
                        Ok(_) => {
                            w.set_accent_input("#0078D4".into());
                            apply_theme_to_ui(&w, &resolved, &caps);
                            AppLogger::info("theme", "已恢復預設強調色：#0078D4");
                        }
                        Err(err) => {
                            AppLogger::warn("theme", format!("恢復預設強調色失敗：{err}"));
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
                    w.set_active_page(NavPage::Java.as_index());
                    state_ok.borrow_mut().set_active_page(NavPage::Java);
                    w.set_java_status_text(
                        format!("正在掃描本機 Java，請安裝 Java {required_major} 以啟動伺服器。")
                            .into(),
                    );
                    spawn_java_scan(&w, &state_ok);
                }
                PendingConfirmAction::ShutdownWithRunningServers => {
                    let user_dir = state_ok.borrow().user_data_dir().clone();
                    if let Some(hwnd) = window_hwnd(&w) {
                        save_main_window_placement(hwnd, &state_ok, &bounds_ok);
                    }
                    let mut to_stop: Vec<ServerMonitorSession> = Vec::new();
                    if let Some(session) = monitor_ok.borrow_mut().take()
                        && session.is_running()
                    {
                        to_stop.push(session);
                    }
                    for (_, session) in std::mem::take(&mut *bg_mon_ok.borrow_mut()) {
                        if session.is_running() {
                            to_stop.push(session);
                        }
                    }
                    w.set_busy_message("正在安全停止執行中的伺服器...".into());
                    let weak_done = w.as_weak();
                    std::thread::spawn(move || {
                        for s in &mut to_stop {
                            let _ = s.stop_server();
                        }
                        let deadline = std::time::Instant::now() + Duration::from_secs(10);
                        while to_stop.iter().any(ServerMonitorSession::is_running)
                            && std::time::Instant::now() < deadline
                        {
                            for s in &mut to_stop {
                                let _ = s.poll_process(&user_dir);
                            }
                            std::thread::sleep(Duration::from_millis(150));
                        }
                        for s in &mut to_stop {
                            if s.is_running() {
                                let _ = s.force_kill(&user_dir);
                            }
                        }
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = weak_done.upgrade()
                                && let Some(hwnd) = window_hwnd(&win)
                            {
                                close_window(hwnd);
                            }
                        });
                    });
                }
            }
        });
    }
    {
        let confirm_cancel = pending_confirm.clone();
        window.on_confirm_cancelled(move || {
            let _ = confirm_cancel.borrow_mut().take();
        });
    }
}
