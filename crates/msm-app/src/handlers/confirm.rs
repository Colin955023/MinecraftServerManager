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
    let lang = msm_app::i18n::active_language();
    let mut to_stop = collect_running_sessions(monitor, bg);
    let mon_restore = monitor.clone();
    let bg_restore = bg.clone();
    let confirm_restore = confirm_slot.clone();
    let shutdown_guard = ShutdownFlightGuard::acquire();
    spawn_ui_task(
        w,
        lang.tr(
            "正在安全停止執行中的伺服器（最多等待 30 秒）...",
            "Stopping running servers gracefully (up to 30 seconds)...",
        ),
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
            let lang = msm_app::i18n::active_language();
            let names = restore_running_sessions(&mon_restore, &bg_restore, still_running);
            *confirm_restore.borrow_mut() = Some(PendingConfirmAction::ConfirmForceKillShutdown);
            win.set_confirm_title(
                lang.tr("伺服器尚未完成停止", "Servers Still Stopping")
                    .into(),
            );
            win.set_confirm_message(
                if lang.is_english() {
                    format!(
                        "The following servers have not finished saving and exiting after 30 seconds:\n• {}\n\nWait another 30 seconds, or force stop now?",
                        names.join("\n• ")
                    )
                } else {
                    format!(
                        "以下伺服器在 30 秒後仍未完成存檔與退出：\n• {}\n\n是否繼續等待 30 秒，或立即強制結束？",
                        names.join("\n• ")
                    )
                }
                .into(),
            );
            win.set_confirm_ok_text(lang.tr("強制結束並關閉", "Force Stop & Close").into());
            win.set_confirm_secondary_text(lang.tr("繼續等待", "Keep Waiting").into());
            win.set_confirm_cancel_text(lang.tr("取消", "Cancel").into());
            win.set_confirm_danger(true);
            win.set_confirm_visible(true);
        },
    );
}

pub(crate) fn register(ctx: &super::AppContext<'_>) {
    register_confirm_accepted(ctx);
    register_confirm_secondary(ctx);
    register_confirm_cancelled(ctx);
}

#[derive(Clone)]
struct ConfirmAcceptCtx {
    state: Rc<RefCell<AppShellState>>,
    monitor: Rc<RefCell<Option<ServerMonitorSession>>>,
    bg_monitors: Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
    mods_queue: Rc<RefCell<ModInstallQueue>>,
    mods_keyword: Rc<RefCell<String>>,
    pending_confirm: Rc<RefCell<Option<PendingConfirmAction>>>,
    caps: msm_win32::WindowVisualCapabilities,
}

fn register_confirm_accepted(ctx: &super::AppContext<'_>) {
    let accept_ctx = ConfirmAcceptCtx {
        state: ctx.state.clone(),
        monitor: ctx.monitor.clone(),
        bg_monitors: ctx.background_monitors.clone(),
        mods_queue: ctx.mods_queue.clone(),
        mods_keyword: ctx.mods_keyword.clone(),
        pending_confirm: ctx.pending_confirm.clone(),
        caps: ctx.caps,
    };
    let confirm_ok = ctx.pending_confirm.clone();
    let weak_ok = ctx.window.as_weak();
    ctx.window.on_confirm_accepted(move || {
        let action = confirm_ok.borrow_mut().take();
        let Some(w) = weak_ok.upgrade() else {
            return;
        };
        let Some(action) = action else {
            return;
        };
        dispatch_confirm_accepted(&w, &accept_ctx, action);
    });
}

fn dispatch_confirm_accepted(w: &MainWindow, ctx: &ConfirmAcceptCtx, action: PendingConfirmAction) {
    let lang = msm_app::i18n::active_language();
    let root = ctx.state.borrow().servers_root_path();
    match action {
        PendingConfirmAction::DeleteServer { name, delete_files } => {
            handle_confirm_delete_server(w, ctx, root, name, delete_files);
        }
        PendingConfirmAction::DeleteServerBackups {
            server_name,
            backup_dir,
        } => match delete_server_backups_for(&root, &server_name, &backup_dir) {
            Ok(removed) => {
                show_toast(
                    w,
                    lang.tr("已刪除備份檔案", "Backups Deleted"),
                    &if lang.is_english() {
                        format!(
                            "Removed {} for \"{server_name}\".",
                            lang.plural(removed, "個備份檔案", "backup file", "backup files")
                        )
                    } else {
                        format!("已清除「{server_name}」的 {removed} 個備份檔案。")
                    },
                    ToastSeverity::Success,
                );
            }
            Err(err) => {
                show_toast(
                    w,
                    lang.tr("刪除備份失敗", "Failed to Delete Backups"),
                    &msm_app::i18n::format_core_error(&err, lang),
                    ToastSeverity::Error,
                );
            }
        },
        PendingConfirmAction::DeleteMods { dir, file_names } => {
            handle_confirm_delete_mods(w, ctx, &dir, &file_names);
        }
        PendingConfirmAction::RestoreBackup {
            server_name,
            file_name,
        } => {
            handle_confirm_restore_backup(w, &ctx.state, root, server_name, file_name);
        }
        PendingConfirmAction::DeleteBackup {
            server_name,
            file_name,
        } => {
            handle_confirm_delete_backup(w, &ctx.state, &root, &server_name, &file_name);
        }
        PendingConfirmAction::DeleteCrashReport { dir, file_name } => {
            match delete_crash_report(&dir, &file_name) {
                Ok(()) => {
                    w.set_monitor_selected_crash_file("".into());
                    w.set_monitor_crash_report_content("".into());
                    sync_monitor_ui(w, &ctx.monitor, true);
                }
                Err(err) => {
                    show_toast(
                        w,
                        lang.tr("刪除崩潰報告失敗", "Failed to Delete Crash Report"),
                        &msm_app::i18n::format_core_error(&err, lang),
                        ToastSeverity::Error,
                    );
                }
            }
        }
        PendingConfirmAction::ForceKillMonitorServer => {
            handle_confirm_force_kill_monitor(w, &ctx.state, &ctx.monitor);
        }
        PendingConfirmAction::ResetCreateForm => {
            let user_dir = ctx.state.borrow().user_data_dir().clone();
            handle_confirm_reset_create_form(w, &user_dir);
        }
        PendingConfirmAction::ApplyUiScaleAndRestart {
            percent,
            previous_index,
        } => {
            handle_confirm_apply_ui_scale(w, ctx, percent, previous_index);
        }
        PendingConfirmAction::ResetAccentColor => {
            handle_confirm_reset_accent_color(w, &ctx.state, &ctx.caps);
        }
        PendingConfirmAction::OpenJavaPageForInstall { required_major } => {
            let u_dir = ctx.state.borrow().user_data_dir().clone();
            w.invoke_navigate_requested(NavPage::Java.as_index());
            if let Some(install_idx) =
                super::java_settings::refresh_java_install_versions(w, &u_dir, Some(required_major))
            {
                w.set_java_selected_install_index(install_idx);
            }
            w.set_java_status_text(
                if lang.is_english() {
                    format!(
                        "Scanning local Java runtimes. Java {required_major} has been pre-selected—click \"Install Selected\" to install it."
                    )
                } else {
                    format!(
                        "正在掃描本機 Java，已自動為您選取 Java {required_major}，請點選「安裝選定版本」。"
                    )
                }
                .into(),
            );
        }
        PendingConfirmAction::UninstallJavaPackage { package_id } => {
            handle_confirm_uninstall_java(w, &ctx.state, package_id);
        }
        PendingConfirmAction::OpenExportedFile { path } => {
            if let Err(err) = crate::ui_helpers::open_file_in_explorer(&path) {
                show_toast(
                    w,
                    lang.tr("開啟檔案總管失敗", "Failed to Open File Explorer"),
                    &err,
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
            handle_confirm_enter_trial_mode(w, &ctx.state);
        }
        PendingConfirmAction::CloseTrialMode => {
            handle_confirm_close_trial_mode(w, ctx);
        }
        PendingConfirmAction::ShutdownWithRunningServers => {
            let user_dir = ctx.state.borrow().user_data_dir().clone();
            spawn_graceful_shutdown(
                w,
                &ctx.monitor,
                &ctx.bg_monitors,
                &ctx.pending_confirm,
                user_dir,
            );
        }
        PendingConfirmAction::ConfirmForceKillShutdown => {
            handle_confirm_force_kill_shutdown(w, ctx);
        }
        PendingConfirmAction::PromptAppUpdate { .. } => {
            w.invoke_apply_update_requested();
        }
        PendingConfirmAction::TerminateOrphanServers { orphans } => {
            let user_dir = ctx.state.borrow().user_data_dir().clone();
            let state_done = ctx.state.clone();
            let is_english = lang.is_english();
            spawn_ui_task(
                w,
                lang.tr(
                    "正在強制終止遺留的伺服器行程...",
                    "Force stopping detached server processes...",
                ),
                move || {
                    let registry = msm_infra::RunningServerRegistry::with_win32(&user_dir);
                    let mut failed = Vec::new();
                    for orphan in orphans {
                        match registry.terminate(&orphan) {
                            Ok(true) => {}
                            Ok(false) => {
                                if is_english {
                                    failed.push(format!(
                                        "• {} (PID {})",
                                        orphan.server_name, orphan.pid
                                    ));
                                } else {
                                    failed.push(format!(
                                        "• {}（PID {}）",
                                        orphan.server_name, orphan.pid
                                    ));
                                }
                            }
                            Err(err) => {
                                AppLogger::warn_with_detail(
                                    "startup",
                                    format!(
                                        "Failed to terminate detached server process: {} (PID {})",
                                        orphan.server_name, orphan.pid
                                    ),
                                    &err,
                                );
                                if is_english {
                                    failed.push(format!(
                                        "• {} (PID {}): {err}",
                                        orphan.server_name, orphan.pid
                                    ));
                                } else {
                                    failed.push(format!(
                                        "• {}（PID {}）：{err}",
                                        orphan.server_name, orphan.pid
                                    ));
                                }
                            }
                        }
                    }
                    failed
                },
                move |win, failed| {
                    let lang = msm_app::i18n::active_language();
                    refresh_server_list(&win, &state_done, None);
                    if failed.is_empty() {
                        show_toast(
                            &win,
                            lang.tr("已終止遺留的伺服器行程", "Detached Processes Stopped"),
                            lang.tr(
                                "所有偵測到的殘留行程皆已結束。",
                                "All detected detached server processes have been stopped.",
                            ),
                            ToastSeverity::Success,
                        );
                    } else {
                        show_toast(
                            &win,
                            lang.tr("終止遺留行程失敗", "Failed to Stop Detached Processes"),
                            &if lang.is_english() {
                                format!(
                                    "The following server processes could not be stopped. Please end them manually in Task Manager:\n{}",
                                    failed.join("\n")
                                )
                            } else {
                                format!(
                                    "下列伺服器行程無法終止，請至工作管理員手動結束：\n{}",
                                    failed.join("\n")
                                )
                            },
                            ToastSeverity::Error,
                        );
                    }
                },
            );
        }
        PendingConfirmAction::DeferredCallback { on_accept, .. } => {
            on_accept(w);
        }
    }
}

fn handle_confirm_delete_server(
    w: &MainWindow,
    ctx: &ConfirmAcceptCtx,
    root: PathBuf,
    name: String,
    delete_files: bool,
) {
    let lang = msm_app::i18n::active_language();
    let state_done = ctx.state.clone();
    let confirm_done = ctx.pending_confirm.clone();
    let name_bg = name.clone();
    let busy = if lang.is_english() {
        format!("Deleting server \"{name}\"...")
    } else {
        format!("正在刪除伺服器「{name}」...")
    };
    spawn_ui_task(
        w,
        &busy,
        move || {
            let backup_info = get_server_backup_files_if_any(&root, &name_bg);
            let res = delete_server(&root, &name_bg, delete_files);
            (res, backup_info)
        },
        move |w, (res, backup_info)| {
            let lang = msm_app::i18n::active_language();
            match res {
                Ok(()) => {
                    AppLogger::info(
                        "server",
                        format!("Deleted server: {name} (delete_files={delete_files})"),
                    );
                    w.set_selected_server_name("".into());
                    refresh_server_list(&w, &state_done, None);
                    if let Some((backup_dir, count)) = backup_info {
                        if !w.get_confirm_visible() && confirm_done.borrow().is_none() {
                            *confirm_done.borrow_mut() =
                                Some(PendingConfirmAction::DeleteServerBackups {
                                    server_name: name.clone(),
                                    backup_dir: backup_dir.clone(),
                                });
                            show_confirm(
                                &w,
                                lang.tr("是否一併刪除備份檔案？", "Delete Backup Files Too?"),
                                &if lang.is_english() {
                                    format!(
                                        "\"{name}\" still has {} stored at:\n{}\n\nDelete these backup files as well?",
                                        lang.plural(
                                            count,
                                            "個備份檔案",
                                            "backup file",
                                            "backup files"
                                        ),
                                        backup_dir.display()
                                    )
                                } else {
                                    format!(
                                        "偵測到「{name}」仍有 {count} 個備份檔案位於：\n{}\n\n是否要一併刪除這些備份？",
                                        backup_dir.display()
                                    )
                                },
                                lang.tr("一併刪除備份", "Delete Backups"),
                                true,
                            );
                        } else {
                            show_toast(
                                &w,
                                lang.tr("已刪除伺服器", "Server Deleted"),
                                &if lang.is_english() {
                                    format!(
                                        "\"{name}\" still has {} kept at: {}",
                                        lang.plural(
                                            count,
                                            "個備份檔案",
                                            "backup file",
                                            "backup files"
                                        ),
                                        backup_dir.display()
                                    )
                                } else {
                                    format!(
                                        "「{name}」仍有 {count} 個備份檔案保留於：{}",
                                        backup_dir.display()
                                    )
                                },
                                ToastSeverity::Warning,
                            );
                        }
                    }
                }
                Err(err) => {
                    AppLogger::warn_with_detail(
                        "server",
                        format!("Failed to delete server: {name}"),
                        &err,
                    );
                    show_toast(
                        &w,
                        lang.tr("刪除伺服器失敗", "Failed to Delete Server"),
                        &msm_app::i18n::format_core_error(&err, lang),
                        ToastSeverity::Error,
                    );
                }
            }
        },
    );
}

fn handle_confirm_delete_mods(
    w: &MainWindow,
    ctx: &ConfirmAcceptCtx,
    dir: &Path,
    file_names: &[String],
) {
    let lang = msm_app::i18n::active_language();
    let is_plugins = dir
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("plugins"));
    let term_zh = if is_plugins { "外掛" } else { "模組" };
    let term_en_sing = if is_plugins { "plugin" } else { "mod" };
    let term_en_plur = if is_plugins { "plugins" } else { "mods" };
    let term_en_title = if is_plugins { "Plugin" } else { "Mod" };
    let mut deleted: Vec<String> = Vec::new();
    let mut failures: Vec<String> = Vec::new();
    for file_name in file_names {
        match delete_server_mod(dir, file_name) {
            Ok(()) => deleted.push(file_name.clone()),
            Err(err) => {
                AppLogger::warn_with_detail(
                    "mods",
                    format!("Failed to delete {term_en_sing} ({file_name})"),
                    &err,
                );
                if lang.is_english() {
                    failures.push(format!("{file_name}: {err}"));
                } else {
                    failures.push(format!("{file_name}：{err}"));
                }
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
        refresh_mods_ui(w, &ctx.state, &ctx.mods_queue, &ctx.mods_keyword, None);
    }
    let sep = if lang.is_english() { "; " } else { "；" };
    if failures.is_empty() {
        let (title, msg) = if lang.is_english() {
            let m = if deleted.len() == 1 {
                format!("Deleted {term_en_sing} \"{}\".", deleted[0])
            } else {
                format!(
                    "Deleted {}.",
                    lang.plural(deleted.len(), term_zh, term_en_sing, term_en_plur)
                )
            };
            (format!("{term_en_title} Deleted"), m)
        } else {
            let m = if deleted.len() == 1 {
                format!("已刪除{term_zh}「{}」", deleted[0])
            } else {
                format!("已刪除 {} 個{term_zh}", deleted.len())
            };
            (format!("刪除{term_zh}完成"), m)
        };
        show_toast(w, &title, &msg, ToastSeverity::Success);
    } else if deleted.is_empty() {
        let title = if lang.is_english() {
            format!("Failed to Delete {term_en_title}")
        } else {
            format!("刪除{term_zh}失敗")
        };
        show_toast(w, &title, &failures.join(sep), ToastSeverity::Error);
    } else {
        let (title, msg) = if lang.is_english() {
            (
                format!("Partial {term_en_title} Deletion Failure"),
                format!(
                    "Deleted {}, {} failed: {}",
                    lang.plural(deleted.len(), term_zh, term_en_sing, term_en_plur),
                    failures.len(),
                    failures.join(sep)
                ),
            )
        } else {
            (
                format!("部分{term_zh}刪除失敗"),
                format!(
                    "已刪除 {} 個{term_zh}，{} 個失敗：{}",
                    deleted.len(),
                    failures.len(),
                    failures.join(sep)
                ),
            )
        };
        show_toast(w, &title, &msg, ToastSeverity::Warning);
    }
}

fn handle_confirm_restore_backup(
    w: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    root: PathBuf,
    server_name: String,
    file_name: String,
) {
    let lang = msm_app::i18n::active_language();
    let user_dir = state.borrow().user_data_dir().clone();
    let state_done = state.clone();
    let busy = if lang.is_english() {
        format!("Restoring backup for {server_name}...")
    } else {
        format!("正在還原 {server_name} 備份...")
    };
    spawn_ui_task(
        w,
        &busy,
        move || {
            restore_server_backup(&root, &user_dir, &server_name, &file_name)
                .map(|()| (server_name, file_name))
        },
        move |w, res| {
            let lang = msm_app::i18n::active_language();
            match res {
                Ok((srv, restored)) => {
                    refresh_server_list(&w, &state_done, Some(&srv));
                    AppLogger::info("backup", format!("Restored {srv}: {restored}"));
                    show_toast(
                        &w,
                        lang.tr("還原完成", "Restore Complete"),
                        &if lang.is_english() {
                            format!("Restored {restored} (existing diagnostic logs preserved).")
                        } else {
                            format!("已還原 {restored}（並保留現場診斷日誌）")
                        },
                        ToastSeverity::Success,
                    );
                }
                Err(err) => {
                    AppLogger::warn_with_detail("backup", "Failed to restore backup", &err);
                    show_toast(
                        &w,
                        lang.tr("還原備份失敗", "Backup Restore Failed"),
                        &msm_app::i18n::format_core_error(&err, lang),
                        ToastSeverity::Error,
                    );
                }
            }
        },
    );
}

fn handle_confirm_delete_backup(
    w: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    root: &Path,
    server_name: &str,
    file_name: &str,
) {
    let lang = msm_app::i18n::active_language();
    let Some(backup_dir) = ServerRegistryStore::new(root)
        .find_by_str(server_name)
        .ok()
        .flatten()
        .and_then(|c| {
            let bp = c.backup_path().trim();
            (!bp.is_empty()).then(|| PathBuf::from(bp))
        })
    else {
        show_toast(
            w,
            lang.tr("刪除備份失敗", "Failed to Delete Backup"),
            lang.tr(
                "尚未設定外部備份目錄。",
                "No external backup folder is configured.",
            ),
            ToastSeverity::Warning,
        );
        return;
    };
    match delete_server_backup(root, &backup_dir, server_name, file_name) {
        Ok(()) => {
            refresh_server_list(w, state, Some(server_name));
        }
        Err(err) => {
            show_toast(
                w,
                lang.tr("刪除備份失敗", "Failed to Delete Backup"),
                &msm_app::i18n::format_core_error(&err, lang),
                ToastSeverity::Error,
            );
        }
    }
}

fn handle_confirm_force_kill_monitor(
    w: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
) {
    let lang = msm_app::i18n::active_language();
    let user_dir = state.borrow().user_data_dir().clone();
    let session_opt = monitor.borrow_mut().take();
    let Some(mut session) = session_opt else {
        show_toast(
            w,
            lang.tr("強制終止失敗", "Force Stop Failed"),
            lang.tr(
                "尚未選擇監控的伺服器",
                "No server is currently selected in Monitor.",
            ),
            ToastSeverity::Error,
        );
        return;
    };
    let monitor_done = monitor.clone();
    let state_done = state.clone();
    spawn_ui_task(
        w,
        lang.tr(
            "正在強制終止伺服器行程...",
            "Force stopping server process...",
        ),
        move || {
            let res = session.force_kill(&user_dir);
            let warnings = session.take_warnings();
            (session, res, warnings)
        },
        move |w, (session, res, warnings)| {
            let lang = msm_app::i18n::active_language();
            if monitor_done.borrow().is_none() {
                *monitor_done.borrow_mut() = Some(session);
            }
            sync_monitor_ui(&w, &monitor_done, true);
            refresh_server_list(&w, &state_done, None);
            match res {
                Ok(()) => {
                    AppLogger::warn("monitor", "User force-stopped running server process");
                    show_toast(
                        &w,
                        lang.tr("已強制終止", "Server Force Stopped"),
                        lang.tr(
                            "伺服器行程已結束。",
                            "The server process has been terminated.",
                        ),
                        ToastSeverity::Warning,
                    );
                    for warn_msg in warnings {
                        show_toast(
                            &w,
                            lang.tr("登記表警告", "Registry Warning"),
                            &warn_msg,
                            ToastSeverity::Warning,
                        );
                    }
                }
                Err(err) => {
                    AppLogger::warn_with_detail("monitor", "Force stop failed", &err);
                    show_toast(
                        &w,
                        lang.tr("強制終止失敗", "Force Stop Failed"),
                        &msm_app::i18n::format_core_error(&err, lang),
                        ToastSeverity::Error,
                    );
                }
            }
        },
    );
}

fn handle_confirm_reset_create_form(w: &MainWindow, user_dir: &Path) {
    CREATE_CATALOG_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    w.set_create_loader_index(0);
    let cached_mc = try_read_cached_mc_versions(user_dir, 0).unwrap_or_default();
    let picked_mc = cached_mc.first().cloned().unwrap_or_default();
    if !cached_mc.is_empty() {
        let mc_model: Vec<SharedString> = cached_mc.iter().map(|v| v.clone().into()).collect();
        w.set_create_mc_versions(to_model(mc_model));
    }
    w.set_create_mc_version_index(0);
    w.set_create_mc_version(picked_mc.clone().into());
    w.set_create_name(default_server_name_for(0, &picked_mc).into());
    if !picked_mc.is_empty()
        && let Some(lv) = try_read_cached_loader_versions(user_dir, 0, &picked_mc)
    {
        let lv_model: Vec<SharedString> = lv.iter().map(|v| v.clone().into()).collect();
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
    w.set_create_java_hint(
        msm_app::i18n::tr_active(
            "留空將自動偵測並使用本機相容 Java",
            "Leave empty to auto-detect a compatible local Java runtime",
        )
        .into(),
    );
    w.set_create_accept_eula(true);
    refresh_create_jvm_preview(w, user_dir);
    AppLogger::info("create", "Reset create-server form to defaults");
}

fn handle_confirm_apply_ui_scale(
    w: &MainWindow,
    ctx: &ConfirmAcceptCtx,
    percent: Option<u32>,
    previous_index: i32,
) {
    let lang = msm_app::i18n::active_language();
    let any_running = ctx
        .monitor
        .borrow()
        .as_ref()
        .is_some_and(ServerMonitorSession::is_running)
        || ctx
            .bg_monitors
            .borrow()
            .values()
            .any(ServerMonitorSession::is_running);
    if any_running {
        w.set_ui_scale_index(previous_index);
        show_toast(
            w,
            lang.tr("無法立即重新啟動", "Cannot Restart Now"),
            lang.tr(
                "尚有伺服器正在執行中，請先安全停服後再調整介面縮放倍率。",
                "One or more servers are still running. Please stop them safely before changing UI scale.",
            ),
            ToastSeverity::Warning,
        );
        return;
    }
    if msm_app::server_pages::has_active_init_verification() {
        w.set_ui_scale_index(previous_index);
        show_toast(
            w,
            lang.tr("無法立即重新啟動", "Cannot Restart Now"),
            lang.tr(
                "伺服器正在進行初次啟動驗證，請等待完成後再調整介面縮放倍率。",
                "First-boot verification is in progress. Please wait for it to finish before changing UI scale.",
            ),
            ToastSeverity::Warning,
        );
        return;
    }
    if let Err(err) = ctx.state.borrow_mut().set_ui_scale(percent) {
        w.set_ui_scale_index(previous_index);
        show_toast(
            w,
            lang.tr("儲存縮放倍率失敗", "Failed to Save UI Scale"),
            &msm_app::i18n::format_core_error(&err, lang),
            ToastSeverity::Error,
        );
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        show_toast(
            w,
            lang.tr("無法自動重新啟動", "Unable to Restart Automatically"),
            lang.tr(
                "設定已儲存，但無法取得目前執行檔路徑，請手動重新開啟程式。",
                "Setting saved, but the executable path could not be resolved. Please restart the app manually.",
            ),
            ToastSeverity::Warning,
        );
        return;
    };
    AppLogger::close_global_for_cleanup();
    INSTANCE_GUARD.with(|cell| {
        let _ = cell.borrow_mut().take();
    });
    let weak_restart = w.as_weak();
    let state_restart = ctx.state.clone();
    let shutdown_guard = ShutdownFlightGuard::acquire();
    Timer::single_shot(Duration::from_millis(120), move || {
        let _shutdown_guard = shutdown_guard;
        let Some(win) = weak_restart.upgrade() else {
            return;
        };
        let lang = msm_app::i18n::active_language();
        match Command::new(exe).env_remove("SLINT_SCALE_FACTOR").spawn() {
            Ok(_) => {
                request_confirmed_close(&win, false);
            }
            Err(err) => {
                let user_dir = state_restart.borrow().user_data_dir().clone();
                let log_reopen_err = AppLogger::init_global(&user_dir.join("Logs"))
                    .err()
                    .map(|e| {
                        if lang.is_english() {
                            format!(" (failed to reopen log: {e})")
                        } else {
                            format!("（日誌重開失敗：{e}）")
                        }
                    })
                    .unwrap_or_default();
                if let Ok(Some(guard)) =
                    SingleInstanceGuard::try_acquire(SINGLE_INSTANCE_MUTEX_NAME)
                {
                    INSTANCE_GUARD.with(|cell| {
                        *cell.borrow_mut() = Some(guard);
                    });
                }
                AppLogger::warn_with_detail("ui", "Automatic restart failed", &err);
                show_toast(
                    &win,
                    lang.tr("無法自動重新啟動", "Unable to Restart Automatically"),
                    &if lang.is_english() {
                        format!(
                            "Setting saved. Please restart the app manually: {err}{log_reopen_err}"
                        )
                    } else {
                        format!("設定已儲存，請手動重新啟動程式：{err}{log_reopen_err}")
                    },
                    ToastSeverity::Warning,
                );
            }
        }
    });
}

fn handle_confirm_reset_accent_color(
    w: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    caps: &msm_win32::WindowVisualCapabilities,
) {
    let (save_res, resolved) = {
        let mut borrowed = state.borrow_mut();
        let res = borrowed.set_accent_color(None);
        let resolved = resolve_current_theme(&borrowed);
        (res, resolved)
    };
    match save_res {
        Ok(_) => {
            w.set_accent_input("#0078D4".into());
            apply_theme_to_ui(w, &resolved, caps);
            AppLogger::info("theme", "Reset accent color to default: #0078D4");
        }
        Err(err) => {
            AppLogger::warn_with_detail("theme", "Failed to reset accent color", &err);
            let lang = msm_app::i18n::active_language();
            show_toast(
                w,
                lang.tr("套用強調色失敗", "Failed to Apply Accent Color"),
                &msm_app::i18n::format_core_error(&err, lang),
                ToastSeverity::Error,
            );
        }
    }
}

fn handle_confirm_uninstall_java(
    w: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    package_id: String,
) {
    let lang = msm_app::i18n::active_language();
    let busy = if lang.is_english() {
        format!("Uninstalling {package_id} via winget...")
    } else {
        format!("正在透過 winget 解除安裝 {package_id}...")
    };
    let state_done = state.clone();
    spawn_ui_task(
        w,
        &busy,
        move || {
            msm_infra::java::JavaWingetInstaller::new()
                .uninstall_package(&package_id)
                .map(|()| package_id)
        },
        move |w, res| {
            let lang = msm_app::i18n::active_language();
            match res {
                Ok(pkg) => {
                    spawn_java_scan(&w, &state_done, true);
                    refresh_server_list(&w, &state_done, None);
                    AppLogger::info("java", format!("Uninstalled Java package: {pkg}"));
                    show_toast(
                        &w,
                        lang.tr("Java 已解除安裝", "Java Uninstalled"),
                        &if lang.is_english() {
                            format!("Uninstalled {pkg}.")
                        } else {
                            format!("已解除安裝 {pkg}")
                        },
                        ToastSeverity::Success,
                    );
                }
                Err(err) => {
                    AppLogger::warn_with_detail("java", "Java uninstallation failed", &err);
                    show_toast(
                        &w,
                        lang.tr("Java 解除安裝失敗", "Java Uninstall Failed"),
                        &msm_app::i18n::format_core_error(&err, lang),
                        ToastSeverity::Error,
                    );
                }
            }
        },
    );
}

fn handle_confirm_enter_trial_mode(w: &MainWindow, state: &Rc<RefCell<AppShellState>>) {
    let lang = msm_app::i18n::active_language();
    let res = state.borrow_mut().enter_trial_mode();
    match res {
        Ok(trial_servers_root) => {
            let root_str = trial_servers_root.display().to_string();
            w.set_is_trial_mode(true);
            w.set_servers_root_label(root_str.clone().into());
            w.set_data_dir_label(state.borrow().user_data_dir().display().to_string().into());
            w.set_needs_initial_setup(false);
            refresh_server_list(w, state, None);
            show_toast(
                w,
                lang.tr("已進入試用模式", "Entered Trial Mode"),
                lang.tr(
                    "關閉後可選擇清除或保留；欲轉正式使用請重新啟動並選擇正式伺服器存放目錄。",
                    "You can clear or keep trial data on exit. Restart and select a permanent folder to switch to regular mode.",
                ),
                ToastSeverity::Info,
            );
            AppLogger::info("trial", format!("Entered trial mode: {root_str}"));
        }
        Err(err) => {
            AppLogger::warn_with_detail("trial", "Failed to enter trial mode", &err);
            show_toast(
                w,
                lang.tr("無法進入試用模式", "Failed to Enter Trial Mode"),
                &msm_app::i18n::format_core_error(&err, lang),
                ToastSeverity::Error,
            );
        }
    }
}

fn handle_confirm_close_trial_mode(w: &MainWindow, ctx: &ConfirmAcceptCtx) {
    let lang = msm_app::i18n::active_language();
    let mut to_stop = collect_running_sessions(&ctx.monitor, &ctx.bg_monitors);
    let (user_dir, (trial_dir, official_dir)) = {
        let borrowed = ctx.state.borrow();
        (
            borrowed.user_data_dir().clone(),
            borrowed.trial_cleanup_targets(),
        )
    };
    let mon_restore = ctx.monitor.clone();
    let bg_restore = ctx.bg_monitors.clone();
    let shutdown_guard = ShutdownFlightGuard::acquire();
    spawn_ui_task(
        w,
        lang.tr(
            "正在停止試用伺服器並清除資料...",
            "Stopping trial servers and cleaning up data...",
        ),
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
                let lang = msm_app::i18n::active_language();
                restore_and_toast_stop_failure(
                    &win,
                    &mon_restore,
                    &bg_restore,
                    still_running,
                    lang.tr("無法清除試用資料", "Cannot Clean Up Trial Data"),
                    lang.tr(
                        "以下伺服器無法停止，為保護資料已取消刪除：",
                        "The following servers could not be stopped; cleanup was cancelled to protect data: ",
                    ),
                );
                return;
            }
            request_confirmed_close(&win, true);
        },
    );
}

fn handle_confirm_force_kill_shutdown(w: &MainWindow, ctx: &ConfirmAcceptCtx) {
    let lang = msm_app::i18n::active_language();
    let user_dir = ctx.state.borrow().user_data_dir().clone();
    let mut to_stop = collect_running_sessions(&ctx.monitor, &ctx.bg_monitors);
    let monitor_restore = ctx.monitor.clone();
    let bg_restore = ctx.bg_monitors.clone();
    let shutdown_guard = ShutdownFlightGuard::acquire();
    spawn_ui_task(
        w,
        lang.tr(
            "正在強制結束尚未退出的伺服器...",
            "Force stopping remaining servers...",
        ),
        move || {
            let mut failed = Vec::new();
            for mut session in to_stop.drain(..) {
                if session.is_running()
                    && let Err(err) = session.force_kill(&user_dir)
                {
                    AppLogger::error_with_detail(
                        "monitor",
                        format!(
                            "Failed to force-stop server before closing app ({})",
                            session.server_name()
                        ),
                        &err,
                    );
                    failed.push(session);
                }
            }
            failed
        },
        move |win, failed| {
            drop(shutdown_guard);
            if !failed.is_empty() {
                let lang = msm_app::i18n::active_language();
                restore_and_toast_stop_failure(
                    &win,
                    &monitor_restore,
                    &bg_restore,
                    failed,
                    lang.tr("無法安全關閉程式", "Cannot Close App Safely"),
                    lang.tr(
                        "以下伺服器仍無法停止，程式保持開啟以保留行程追蹤：",
                        "The following servers could not be stopped; keeping the app open to preserve process tracking: ",
                    ),
                );
                return;
            }
            request_confirmed_close(&win, false);
        },
    );
}

fn register_confirm_secondary(ctx: &super::AppContext<'_>) {
    let confirm_sec = ctx.pending_confirm.clone();
    let weak_sec = ctx.window.as_weak();
    let monitor_sec = ctx.monitor.clone();
    let bg_sec = ctx.background_monitors.clone();
    let state_sec = ctx.state.clone();
    ctx.window.on_confirm_secondary_clicked(move || {
        let action = confirm_sec.borrow_mut().take();
        let Some(w) = weak_sec.upgrade() else {
            return;
        };
        match action {
            Some(PendingConfirmAction::CloseTrialMode) => {
                let lang = msm_app::i18n::active_language();
                let mut to_stop = collect_running_sessions(&monitor_sec, &bg_sec);
                let user_dir = state_sec.borrow().user_data_dir().clone();
                let monitor_restore = monitor_sec.clone();
                let bg_restore = bg_sec.clone();
                let shutdown_guard = ShutdownFlightGuard::acquire();
                spawn_ui_task(
                    &w,
                    lang.tr(
                        "正在安全停止試用伺服器並保留資料...",
                        "Stopping trial servers safely and keeping data...",
                    ),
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
                            let lang = msm_app::i18n::active_language();
                            restore_and_toast_stop_failure(
                                &win,
                                &monitor_restore,
                                &bg_restore,
                                still_running,
                                lang.tr("無法安全關閉程式", "Cannot Close App Safely"),
                                lang.tr(
                                    "以下伺服器仍無法停止，程式保持開啟以保留行程追蹤：",
                                    "The following servers could not be stopped; keeping the app open to preserve process tracking: ",
                                ),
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
                let safe_url =
                    if msm_infra::updater::GitHubReleaseTrustPolicy::is_trusted_release_page_url(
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

fn register_confirm_cancelled(ctx: &super::AppContext<'_>) {
    let confirm_cancel = ctx.pending_confirm.clone();
    let weak_cancel = ctx.window.as_weak();
    ctx.window.on_confirm_cancelled(move || {
        let action = confirm_cancel.borrow_mut().take();
        let Some(w) = weak_cancel.upgrade() else {
            return;
        };
        match action {
            Some(PendingConfirmAction::ApplyUiScaleAndRestart { previous_index, .. }) => {
                w.set_ui_scale_index(previous_index);
            }
            Some(PendingConfirmAction::DeferredCallback {
                on_cancel: Some(cancel_fn),
                ..
            }) => {
                cancel_fn(&w);
            }
            _ => {}
        }
    });
}
