use crate::*;

thread_local! {
    static MONITOR_FILTER_TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
    static PLAYER_REFRESH_TIMER_600: RefCell<Option<Timer>> = const { RefCell::new(None) };
    static PLAYER_REFRESH_TIMER_1500: RefCell<Option<Timer>> = const { RefCell::new(None) };
}

pub(crate) fn register(ctx: &super::AppContext<'_>) -> Vec<Timer> {
    register_network_callbacks(ctx);
    register_lifecycle_callbacks(ctx);
    register_console_callbacks(ctx);
    register_players_and_crashes_callbacks(ctx);

    let scheduled_next_runs: Rc<RefCell<HashMap<String, SystemTime>>> =
        Rc::new(RefCell::new(HashMap::new()));
    let scheduled_in_flight: Rc<RefCell<HashSet<String>>> = Rc::new(RefCell::new(HashSet::new()));

    let poll_timer = spawn_monitor_poll_timer(ctx, scheduled_in_flight.clone());
    let scheduled_backup_timer =
        spawn_scheduled_backup_timer(ctx, scheduled_next_runs, scheduled_in_flight);

    vec![poll_timer, scheduled_backup_timer]
}

fn register_network_callbacks(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let monitor = ctx.monitor;

    {
        let monitor_net = monitor.clone();
        let weak_net = window.as_weak();
        window.on_monitor_refresh_network_requested(move || {
            let Some(w) = weak_net.upgrade() else {
                return;
            };
            if let Some(dir) = monitor_net
                .borrow()
                .as_ref()
                .map(|s| s.server_dir().to_path_buf())
            {
                trigger_monitor_network_probe(&w, &dir);
            }
        });
    }
    {
        let monitor_nf = monitor.clone();
        let weak_nf = window.as_weak();
        window.on_monitor_network_filter_changed(move |idx| {
            let Some(w) = weak_nf.upgrade() else {
                return;
            };
            w.set_monitor_network_filter_index(idx);
            if let Some(dir) = monitor_nf
                .borrow()
                .as_ref()
                .map(|s| s.server_dir().to_path_buf())
            {
                trigger_monitor_network_probe(&w, &dir);
            }
        });
    }
    {
        let weak_nc = window.as_weak();
        window.on_monitor_network_candidate_selected(move |idx| {
            let Some(w) = weak_nc.upgrade() else {
                return;
            };
            apply_network_candidate_selection(&w, idx);
        });
    }
    {
        let weak_cn = window.as_weak();
        window.on_monitor_copy_network_address_requested(move || {
            let Some(w) = weak_cn.upgrade() else {
                return;
            };
            let ip = w.get_monitor_network_ip_raw().to_string();
            if ip.is_empty() {
                return;
            }
            let port = w.get_monitor_network_port();
            let addr = format!("{ip}:{port}");
            if copy_text_to_clipboard(&addr) {
                let masked = w.get_monitor_network_ip_masked().to_string();
                let display = if masked.is_empty() {
                    format!(":{port}")
                } else {
                    format!("{masked}:{port}")
                };
                let lang = msm_app::i18n::active_language();
                show_toast(
                    &w,
                    lang.tr("已複製連線位址", "Server address copied"),
                    &display,
                    ToastSeverity::Info,
                );
            }
        });
    }
    {
        let weak_cp = window.as_weak();
        window.on_monitor_copy_player_name_requested(move |name| {
            let Some(w) = weak_cp.upgrade() else {
                return;
            };
            let trimmed = name.trim();
            if !trimmed.is_empty() && copy_text_to_clipboard(trimmed) {
                let lang = msm_app::i18n::active_language();
                show_toast(
                    &w,
                    lang.tr("已複製玩家名稱", "Player name copied"),
                    trimmed,
                    ToastSeverity::Info,
                );
            }
        });
    }
}

fn register_lifecycle_callbacks(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;
    let monitor = ctx.monitor;
    let background_monitors = ctx.background_monitors;
    let pending_confirm = ctx.pending_confirm;

    {
        let state_start = state.clone();
        let monitor_start = monitor.clone();
        let bg_mon_start = background_monitors.clone();
        let confirm_start = pending_confirm.clone();
        let weak_start = window.as_weak();
        window.on_monitor_start_requested(move || {
            let Some(w) = weak_start.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            if msm_app::server_pages::has_active_init_verification() {
                show_toast(
                    &w,
                    lang.tr("正在進行初始化驗證", "Init verification in progress"),
                    lang.tr(
                        "伺服器正在進行初次啟動驗證，請等待自動驗證完成。",
                        "Server is currently running initial boot verification. Please wait for it to finish.",
                    ),
                    ToastSeverity::Warning,
                );
                return;
            }
            let (root, user_dir, auto_backup, retention) = {
                let borrowed = state_start.borrow();
                (
                    borrowed.servers_root_path(),
                    borrowed.user_data_dir().clone(),
                    borrowed.settings().auto_backup_before_start,
                    borrowed.settings().backup_retention_count,
                )
            };
            let preflight = {
                let guard = monitor_start.borrow();
                match guard.as_ref() {
                    Some(session) => {
                        let srv_name = session.server_name().to_owned();
                        if let Ok(Some(cfg)) = ServerRegistryStore::new(&root).find_by_str(&srv_name)
                        {
                            let report = msm_infra::loaders::ServerIntegrityService::inspect(
                                session.server_dir(),
                                cfg.loader_type(),
                            );
                            if !report.is_valid {
                                let detail = if report.missing_items.is_empty() {
                                    lang.tr("伺服器檔案結構不完整", "Incomplete server file structure")
                                        .to_owned()
                                } else if lang.is_english() {
                                    format!(
                                        "Missing required files: {}",
                                        report.missing_items.join(", ")
                                    )
                                } else {
                                    format!("缺少必要檔案：{}", report.missing_items.join("、"))
                                };
                                Err((None, msm_core::CoreError::validation(detail)))
                            } else if !msm_infra::loaders::is_eula_accepted(session.server_dir()) {
                                Err((
                                    None,
                                    msm_core::CoreError::validation(lang.tr(
                                        "尚未同意 Minecraft EULA（eula.txt 不存在或非 eula=true），請先同意後再啟動伺服器",
                                        "Minecraft EULA is not accepted (eula.txt is missing or not set to eula=true). Please accept the EULA before starting the server.",
                                    )),
                                ))
                            } else if let Err(err) =
                                msm_app::server_pages::validate_memory_against_system(
                                    cfg.memory_max_mb(),
                                    cfg.memory_min_mb(),
                                )
                            {
                                Err((None, err))
                            } else {
                                let required =
                                    msm_app::server_pages::resolve_required_java_major_cached_only(
                                        &user_dir,
                                        cfg.minecraft_version().as_str(),
                                    );
                                let custom_java = cfg.java_path().trim();
                                let missing_major = if !custom_java.is_empty() {
                                    if Path::new(custom_java).is_file() {
                                        None
                                    } else {
                                        let msg = if lang.is_english() {
                                            format!("Custom Java path does not exist: {custom_java}")
                                        } else {
                                            format!("自訂 Java 路徑不存在：{custom_java}")
                                        };
                                        return show_toast(
                                            &w,
                                            lang.tr("啟動伺服器失敗", "Failed to start server"),
                                            &msg,
                                            ToastSeverity::Error,
                                        );
                                    }
                                } else {
                                    required.filter(|&req| {
                                        !msm_app::server_pages::has_exact_java_runtime(&user_dir, req)
                                    })
                                };
                                if let Some(req) = missing_major {
                                    let msg = if lang.is_english() {
                                        format!("Java {req} is required to start \"{srv_name}\".")
                                    } else {
                                        format!("缺少 Java {req}，無法啟動「{srv_name}」")
                                    };
                                    Err((Some(req), msm_core::CoreError::validation(msg)))
                                } else if let Err(err) =
                                    ServerMonitorSession::check_port_available(session.server_dir())
                                {
                                    Err((None, err))
                                } else {
                                    Ok(srv_name)
                                }
                            }
                        } else if let Err(err) =
                            ServerMonitorSession::check_port_available(session.server_dir())
                        {
                            Err((None, err))
                        } else {
                            Ok(srv_name)
                        }
                    }
                    None => Err((
                        None,
                        msm_core::CoreError::validation(lang.tr(
                            "尚未選擇監控的伺服器",
                            "No server selected for monitoring.",
                        )),
                    )),
                }
            };
            let srv_name = match preflight {
                Ok(name) => name,
                Err((Some(required_major), _)) => {
                    *confirm_start.borrow_mut() = Some(
                        PendingConfirmAction::OpenJavaPageForInstall { required_major },
                    );
                    let title = if lang.is_english() {
                        format!("Java {required_major} Required")
                    } else {
                        format!("缺少 Java {required_major}")
                    };
                    let msg = if lang.is_english() {
                        format!(
                            "Java {required_major} (or a compatible newer version) was not detected. Go to Java Management to scan and install it?"
                        )
                    } else {
                        format!(
                            "目前系統未偵測到 Java {required_major}（或更高相容版本）。是否前往「Java 管理」頁面掃描並安裝對應版本？"
                        )
                    };
                    show_confirm(
                        &w,
                        &title,
                        &msg,
                        lang.tr("前往 Java 管理", "Open Java Management"),
                        false,
                    );
                    return;
                }
                Err((None, err)) => {
                    let detail = msm_app::i18n::format_core_error(&err, lang);
                    show_toast(
                        &w,
                        lang.tr("啟動伺服器失敗", "Failed to start server"),
                        &detail,
                        ToastSeverity::Error,
                    );
                    return;
                }
            };

            if !auto_backup {
                spawn_start_server_task(
                    &w,
                    StartServerTaskCtx {
                        root,
                        user_dir,
                        srv_name,
                        monitor: monitor_start.clone(),
                        bg_mon: bg_mon_start.clone(),
                        state: state_start.clone(),
                        log_prefix: "Server start command sent",
                    },
                );
                return;
            }

            let existing_pre_backup = ServerRegistryStore::new(&root)
                .find_by_str(&srv_name)
                .ok()
                .flatten()
                .map(|c| c.backup_path().trim().to_owned())
                .unwrap_or_default();
            if existing_pre_backup.is_empty() {
                let hwnd = window_hwnd(&w).unwrap_or(0);
                let Some(picked) = pick_folder(
                    hwnd,
                    lang.tr(
                        "啟動前自動備份：請選擇外部備份目錄（不可位於伺服器或程式目錄內）",
                        "Pre-start Auto Backup: Select an external backup folder (outside server and app directories)",
                    ),
                ) else {
                    show_toast(
                        &w,
                        lang.tr("已取消啟動", "Start cancelled"),
                        lang.tr(
                            "尚未設定外部備份目錄，已取消本次啟動前自動備份與啟動。",
                            "No external backup folder configured; pre-start backup and server launch cancelled.",
                        ),
                        ToastSeverity::Info,
                    );
                    return;
                };
                let picked_str = picked.to_string_lossy().into_owned();
                if let Err(err) =
                    save_server_backup_path(&root, &user_dir, &srv_name, &picked_str)
                {
                    let detail = msm_app::i18n::format_core_error(&err, lang);
                    show_toast(
                        &w,
                        lang.tr("備份路徑無效", "Invalid backup path"),
                        &detail,
                        ToastSeverity::Error,
                    );
                    return;
                }
            }
            let root_bg = root.clone();
            let user_bg = user_dir.clone();
            let srv_bg = srv_name.clone();
            let state_done = state_start.clone();
            let monitor_done = monitor_start.clone();
            let bg_mon_done = bg_mon_start.clone();
            let confirm_done = confirm_start.clone();
            let busy = if lang.is_english() {
                format!("Running pre-start backup for {srv_name}...")
            } else {
                format!("正在執行 {srv_name} 啟動前自動備份...")
            };
            spawn_ui_task(
                &w,
                &busy,
                move || {
                    create_backup_with_mode(
                        &root_bg,
                        &user_bg,
                        &srv_bg,
                        retention,
                        msm_core::BackupMode::Offline,
                    )
                },
                move |w, backup_res| {
                    let lang = msm_app::i18n::active_language();
                    if let Err(err) = backup_res {
                        AppLogger::warn_with_detail(
                            "backup",
                            format!("Pre-start auto backup failed ({srv_name})"),
                            &err,
                        );
                        let detail = msm_app::i18n::format_core_error(&err, lang);
                        if !w.get_confirm_visible() && confirm_done.borrow().is_none() {
                            let prompt = if lang.is_english() {
                                format!(
                                    "Pre-start auto backup failed:\n{detail}\n\nStart \"{srv_name}\" anyway?"
                                )
                            } else {
                                format!(
                                    "啟動前自動備份失敗：\n{detail}\n\n是否仍要繼續啟動「{srv_name}」？"
                                )
                            };
                            let root_c = root.clone();
                            let user_dir_c = user_dir.clone();
                            let srv_c = srv_name.clone();
                            let mon_c = monitor_done.clone();
                            let bg_c = bg_mon_done.clone();
                            let state_c = state_done.clone();
                            *confirm_done.borrow_mut() =
                                Some(PendingConfirmAction::DeferredCallback {
                                    on_accept: Box::new(move |win| {
                                        spawn_start_server_task(
                                            win,
                                            StartServerTaskCtx {
                                                root: root_c,
                                                user_dir: user_dir_c,
                                                srv_name: srv_c,
                                                monitor: mon_c,
                                                bg_mon: bg_c,
                                                state: state_c,
                                                log_prefix: "Skipped failed pre-start backup and sent start command",
                                            },
                                        );
                                    }),
                                    on_cancel: None,
                                });
                            show_confirm(
                                &w,
                                lang.tr("啟動前自動備份失敗", "Pre-start Auto Backup Failed"),
                                &prompt,
                                lang.tr("繼續啟動", "Start Anyway"),
                                true,
                            );
                        } else {
                            let msg = if lang.is_english() {
                                format!("Backup failed; launch of \"{srv_name}\" cancelled: {detail}")
                            } else {
                                format!("備份失敗，已取消啟動「{srv_name}」：{detail}")
                            };
                            show_toast(
                                &w,
                                lang.tr("啟動前自動備份失敗", "Pre-start auto backup failed"),
                                &msg,
                                ToastSeverity::Error,
                            );
                        }
                        return;
                    }
                    refresh_backups_for(&w, &root, &user_dir, &srv_name);
                    spawn_start_server_task(
                        &w,
                        StartServerTaskCtx {
                            root: root.clone(),
                            user_dir: user_dir.clone(),
                            srv_name: srv_name.clone(),
                            monitor: monitor_done.clone(),
                            bg_mon: bg_mon_done.clone(),
                            state: state_done,
                            log_prefix: "Pre-start backup completed and start command sent",
                        },
                    );
                },
            );
        });
    }

    {
        let monitor_stop = monitor.clone();
        let weak_stop = window.as_weak();
        window.on_monitor_stop_requested(move || {
            let Some(w) = weak_stop.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            if msm_app::server_pages::has_active_init_verification() {
                show_toast(
                    &w,
                    lang.tr("正在進行初始化驗證", "Init verification in progress"),
                    lang.tr(
                        "伺服器正在進行初次啟動驗證，請等待自動驗證完成。",
                        "Server is currently running initial boot verification. Please wait for it to finish.",
                    ),
                    ToastSeverity::Warning,
                );
                return;
            }
            let result = {
                let mut guard = monitor_stop.borrow_mut();
                match guard.as_mut() {
                    Some(session) => session.stop_server(),
                    None => Err(msm_core::CoreError::validation(lang.tr(
                        "尚未選擇監控的伺服器",
                        "No server selected for monitoring.",
                    ))),
                }
            };
            match result {
                Ok(()) => {
                    sync_monitor_ui(&w, &monitor_stop, false);
                }
                Err(err) => {
                    let detail = msm_app::i18n::format_core_error(&err, lang);
                    show_toast(
                        &w,
                        lang.tr("停止失敗", "Failed to stop server"),
                        &detail,
                        ToastSeverity::Error,
                    );
                }
            }
        });
    }

    {
        let monitor_kill = monitor.clone();
        let confirm_kill = pending_confirm.clone();
        let weak_kill = window.as_weak();
        window.on_monitor_force_kill_requested(move || {
            let Some(w) = weak_kill.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            if msm_app::server_pages::has_active_init_verification() {
                show_toast(
                    &w,
                    lang.tr("正在進行初始化驗證", "Init verification in progress"),
                    lang.tr(
                        "伺服器正在進行初次啟動驗證，請等待自動驗證完成。",
                        "Server is currently running initial boot verification. Please wait for it to finish.",
                    ),
                    ToastSeverity::Warning,
                );
                return;
            }
            let srv_name = monitor_kill
                .borrow()
                .as_ref()
                .map(|s| s.server_name().to_owned())
                .unwrap_or_default();
            if srv_name.is_empty() {
                show_toast(
                    &w,
                    lang.tr("強制終止失敗", "Force stop failed"),
                    lang.tr("尚未選擇監控的伺服器", "No server selected for monitoring."),
                    ToastSeverity::Warning,
                );
                return;
            }
            *confirm_kill.borrow_mut() = Some(PendingConfirmAction::ForceKillMonitorServer);
            let msg = if lang.is_english() {
                format!(
                    "Force stopping will immediately terminate the Java process for \"{srv_name}\", which may cause loss of unsaved world chunks or player data. Are you sure you want to force stop?"
                )
            } else {
                format!(
                    "強制終止會立即結束「{srv_name}」的 Java 行程，可能導致尚未儲存的地圖區塊或玩家資料遺失。確定要強制終止嗎？"
                )
            };
            show_confirm(
                &w,
                lang.tr("強制終止伺服器確認", "Confirm Force Stop"),
                &msg,
                lang.tr("確認強制終止", "Force Stop"),
                true,
            );
        });
    }
}

fn register_console_callbacks(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let monitor = ctx.monitor;

    {
        let weak_tab = window.as_weak();
        window.on_monitor_console_tab_activated(move || {
            let weak_scroll = weak_tab.clone();
            Timer::single_shot(Duration::from_millis(30), move || {
                if let Some(w) = weak_scroll.upgrade() {
                    w.set_monitor_console_scroll_tick(
                        w.get_monitor_console_scroll_tick().wrapping_add(1),
                    );
                }
            });
        });
    }

    {
        let monitor_ref = monitor.clone();
        let weak_ref = window.as_weak();
        window.on_monitor_refresh_requested(move || {
            if let Some(w) = weak_ref.upgrade() {
                sync_monitor_ui(&w, &monitor_ref, true);
            }
        });
    }

    {
        let monitor_flt = monitor.clone();
        let weak_flt = window.as_weak();
        window.on_monitor_filter_changed(move |level_idx, keyword| {
            let kw = keyword.to_string();
            let level_changed = {
                let mut guard = monitor_flt.borrow_mut();
                if let Some(session) = guard.as_mut() {
                    session.set_filter(level_idx, &kw);
                }
                kw.trim().is_empty()
            };
            if level_changed {
                MONITOR_FILTER_TIMER.with(|slot| {
                    *slot.borrow_mut() = None;
                });
                if let Some(w) = weak_flt.upgrade() {
                    sync_monitor_ui(&w, &monitor_flt, false);
                }
                return;
            }
            let mon_cb = monitor_flt.clone();
            let weak_cb = weak_flt.clone();
            let timer = Timer::default();
            timer.start(
                TimerMode::SingleShot,
                Duration::from_millis(120),
                move || {
                    if let Some(w) = weak_cb.upgrade() {
                        sync_monitor_ui(&w, &mon_cb, false);
                    }
                },
            );
            MONITOR_FILTER_TIMER.with(|slot| {
                *slot.borrow_mut() = Some(timer);
            });
        });
    }

    {
        let monitor_clr = monitor.clone();
        let weak_clr = window.as_weak();
        window.on_monitor_clear_logs_requested(move || {
            if let Some(session) = monitor_clr.borrow_mut().as_mut() {
                session.clear_logs();
            }
            if let Some(w) = weak_clr.upgrade() {
                sync_monitor_ui(&w, &monitor_clr, false);
            }
        });
    }

    {
        let monitor_copy = monitor.clone();
        let weak_copy = window.as_weak();
        window.on_monitor_copy_logs_requested(move || {
            let Some(w) = weak_copy.upgrade() else {
                return;
            };
            let text = monitor_copy
                .borrow()
                .as_ref()
                .map(|session| session.export_console_text())
                .unwrap_or_default();
            if text.trim().is_empty() {
                let lang = msm_app::i18n::active_language();
                show_toast(
                    &w,
                    lang.tr("尚無可複製內容", "Nothing to copy"),
                    lang.tr(
                        "目前主控台沒有任何輸出紀錄。",
                        "The console currently has no output.",
                    ),
                    ToastSeverity::Info,
                );
                return;
            }
            let lang = msm_app::i18n::active_language();
            if copy_text_to_clipboard(&text) {
                let line_count = text.lines().count();
                let msg = if lang.is_english() {
                    format!(
                        "Copied {} of console output to clipboard.",
                        lang.plural(line_count, "行", "line", "lines")
                    )
                } else {
                    format!("已複製 {line_count} 行主控台輸出至剪貼簿。")
                };
                show_toast(
                    &w,
                    lang.tr("已複製主控台輸出", "Console output copied"),
                    &msg,
                    ToastSeverity::Success,
                );
            } else {
                show_toast(
                    &w,
                    lang.tr("複製失敗", "Copy failed"),
                    lang.tr(
                        "無法將主控台輸出寫入系統剪貼簿。",
                        "Unable to write console output to the system clipboard.",
                    ),
                    ToastSeverity::Error,
                );
            }
        });
    }

    {
        let monitor_cmd = monitor.clone();
        let weak_cmd = window.as_weak();
        window.on_monitor_send_command_requested(move |raw_cmd| {
            let Some(w) = weak_cmd.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let result = {
                let mut guard = monitor_cmd.borrow_mut();
                match guard.as_mut() {
                    Some(session) => session.send_command(raw_cmd.as_str()),
                    None => Err(msm_core::CoreError::validation(
                        lang.tr("尚未選擇監控的伺服器", "No server selected for monitoring."),
                    )),
                }
            };
            match result {
                Ok(()) => {
                    w.set_monitor_command_input("".into());
                    if msm_app::monitor_view::is_player_list_command(raw_cmd.as_str()) {
                        schedule_player_list_refresh(&w, &monitor_cmd);
                    } else {
                        sync_monitor_ui(&w, &monitor_cmd, false);
                    }
                }
                Err(err) => {
                    let detail = msm_app::i18n::format_core_error(&err, lang);
                    show_toast(
                        &w,
                        lang.tr("送出指令失敗", "Failed to send command"),
                        &detail,
                        ToastSeverity::Error,
                    );
                }
            }
        });
    }

    {
        let monitor_prev = monitor.clone();
        let weak_prev = window.as_weak();
        window.on_monitor_history_prev_requested(move || {
            if let Some(cmd) = monitor_prev
                .borrow_mut()
                .as_mut()
                .and_then(|s| s.history_prev().map(str::to_owned))
                && let Some(w) = weak_prev.upgrade()
            {
                w.set_monitor_command_input(cmd.into());
            }
        });
    }
    {
        let monitor_next = monitor.clone();
        let weak_next = window.as_weak();
        window.on_monitor_history_next_requested(move || {
            if let Some(cmd) = monitor_next
                .borrow_mut()
                .as_mut()
                .and_then(|s| s.history_next().map(str::to_owned))
                && let Some(w) = weak_next.upgrade()
            {
                w.set_monitor_command_input(cmd.into());
            }
        });
    }
}

fn register_players_and_crashes_callbacks(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let monitor = ctx.monitor;
    let pending_confirm = ctx.pending_confirm;

    {
        let monitor_ap = monitor.clone();
        let weak_ap = window.as_weak();
        window.on_monitor_add_player_requested(move |kind_idx, player_name| {
            let Some(w) = weak_ap.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let target = player_name.trim().to_owned();
            if target.is_empty() {
                return;
            }
            let kind = match kind_idx {
                0 => PlayerListKind::Ops,
                1 => PlayerListKind::Whitelist,
                2 => PlayerListKind::Banned,
                _ => PlayerListKind::BannedIps,
            };
            let res = {
                let mut guard = monitor_ap.borrow_mut();
                let Some(session) = guard.as_mut() else {
                    return;
                };
                if session.is_running() {
                    if target.chars().any(|c| c.is_control() || c.is_whitespace()) {
                        Err(msm_core::CoreError::validation(lang.tr(
                            "玩家名稱或 IP 不可包含空白或控制字元",
                            "Player name or IP cannot contain whitespace or control characters.",
                        )))
                    } else {
                        let cmd = match kind {
                            PlayerListKind::Ops => format!("op {target}"),
                            PlayerListKind::Whitelist => format!("whitelist add {target}"),
                            PlayerListKind::Banned => format!("ban {target}"),
                            PlayerListKind::BannedIps => format!("ban-ip {target}"),
                        };
                        session.send_command(&cmd)
                    }
                } else {
                    add_player_to_list(session.server_dir(), kind, &target)
                }
            };
            match res {
                Ok(()) => {
                    schedule_player_list_refresh(&w, &monitor_ap);
                }
                Err(err) => {
                    let detail = msm_app::i18n::format_core_error(&err, lang);
                    show_toast(
                        &w,
                        lang.tr("新增玩家失敗", "Failed to add player"),
                        &detail,
                        ToastSeverity::Warning,
                    );
                }
            }
        });
    }
    {
        let monitor_rp = monitor.clone();
        let weak_rp = window.as_weak();
        window.on_monitor_remove_player_requested(move |kind_idx, player_name| {
            let Some(w) = weak_rp.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let target = player_name.trim().to_owned();
            if target.is_empty() {
                return;
            }
            let kind = match kind_idx {
                0 => PlayerListKind::Ops,
                1 => PlayerListKind::Whitelist,
                2 => PlayerListKind::Banned,
                _ => PlayerListKind::BannedIps,
            };
            let res = {
                let mut guard = monitor_rp.borrow_mut();
                let Some(session) = guard.as_mut() else {
                    return;
                };
                if session.is_running() {
                    if target.chars().any(|c| c.is_control() || c.is_whitespace()) {
                        Err(msm_core::CoreError::validation(lang.tr(
                            "玩家名稱或 IP 不可包含空白或控制字元",
                            "Player name or IP cannot contain whitespace or control characters.",
                        )))
                    } else {
                        let cmd = match kind {
                            PlayerListKind::Ops => format!("deop {target}"),
                            PlayerListKind::Whitelist => format!("whitelist remove {target}"),
                            PlayerListKind::Banned => format!("pardon {target}"),
                            PlayerListKind::BannedIps => format!("pardon-ip {target}"),
                        };
                        session.send_command(&cmd)
                    }
                } else {
                    remove_player_from_list(session.server_dir(), kind, &target)
                }
            };
            match res {
                Ok(()) => {
                    schedule_player_list_refresh(&w, &monitor_rp);
                }
                Err(err) => {
                    let detail = msm_app::i18n::format_core_error(&err, lang);
                    show_toast(
                        &w,
                        lang.tr("移除玩家失敗", "Failed to remove player"),
                        &detail,
                        ToastSeverity::Warning,
                    );
                }
            }
        });
    }

    {
        let monitor_dcr = monitor.clone();
        let confirm_dcr = pending_confirm.clone();
        let weak_dcr = window.as_weak();
        window.on_monitor_delete_crash_report_requested(move |file_name| {
            let Some(w) = weak_dcr.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let Some(dir) = monitor_dcr
                .borrow()
                .as_ref()
                .map(|s| s.server_dir().to_path_buf())
            else {
                return;
            };
            let file_str = file_name.to_string();
            *confirm_dcr.borrow_mut() = Some(PendingConfirmAction::DeleteCrashReport {
                dir,
                file_name: file_str.clone(),
            });
            let msg = if lang.is_english() {
                format!("Permanently delete crash report \"{file_str}\"?")
            } else {
                format!("確定要永久刪除崩潰報告「{file_str}」嗎？")
            };
            show_confirm(
                &w,
                lang.tr("確認刪除崩潰報告", "Delete Crash Report"),
                &msg,
                lang.tr("刪除報告", "Delete Report"),
                true,
            );
        });
    }

    {
        let monitor_cr = monitor.clone();
        let weak_cr = window.as_weak();
        window.on_monitor_select_crash_report_requested(move |file_name| {
            let Some(w) = weak_cr.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let dir_opt = monitor_cr
                .borrow()
                .as_ref()
                .map(|s| s.server_dir().to_path_buf());
            let Some(dir) = dir_opt else {
                return;
            };
            let file_owned = file_name.to_string();
            let file_done = file_owned.clone();
            let dir_check = dir.clone();
            let monitor_done = monitor_cr.clone();
            spawn_ui_task(
                &w,
                lang.tr("正在讀取崩潰報告...", "Loading crash report..."),
                move || read_crash_report(&dir, &file_owned),
                move |w, res| {
                    let still_same_dir = monitor_done
                        .borrow()
                        .as_ref()
                        .is_some_and(|s| s.server_dir() == dir_check.as_path());
                    if !still_same_dir {
                        return;
                    }
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok(content) => {
                            w.set_monitor_selected_crash_file(file_done.into());
                            w.set_monitor_crash_report_content(
                                msm_app::monitor_view::truncate_crash_report_preview(content)
                                    .into(),
                            );
                        }
                        Err(err) => {
                            let detail = msm_app::i18n::format_core_error(&err, lang);
                            show_toast(
                                &w,
                                lang.tr("讀取崩潰報告失敗", "Failed to read crash report"),
                                &detail,
                                ToastSeverity::Error,
                            );
                        }
                    }
                },
            );
        });
    }
}

fn spawn_monitor_poll_timer(
    ctx: &super::AppContext<'_>,
    scheduled_in_flight: Rc<RefCell<HashSet<String>>>,
) -> Timer {
    let poll_timer = Timer::default();
    let last_minimized = Rc::new(Cell::new(false));
    let state_poll = ctx.state.clone();
    let monitor_poll = ctx.monitor.clone();
    let bg_mon_poll = ctx.background_monitors.clone();
    let bounds_poll = ctx.restored_bounds.clone();
    let last_min_poll = last_minimized;
    let in_flight_poll = scheduled_in_flight;
    let idle_tick = Cell::new(0u8);
    let weak_poll = ctx.window.as_weak();
    poll_timer.start(TimerMode::Repeated, Duration::from_millis(250), move || {
        let user_dir = state_poll.borrow().user_data_dir().clone();
        let prev_fg_running = monitor_poll
            .borrow()
            .as_ref()
            .is_some_and(ServerMonitorSession::is_running);
        let prev_fg_ready = monitor_poll
            .borrow()
            .as_ref()
            .is_some_and(ServerMonitorSession::is_ready);
        let mut poll_warnings: Vec<String> = Vec::new();
        let poll_delta = monitor_poll
            .borrow_mut()
            .as_mut()
            .map(|session| {
                let d = session.poll_process_detailed(&user_dir);
                poll_warnings.extend(session.take_warnings());
                d
            })
            .unwrap_or_default();
        let (now_fg_running, now_fg_ready, ready_info) = {
            let guard = monitor_poll.borrow();
            match guard.as_ref() {
                Some(s) => (
                    s.is_running(),
                    s.is_ready(),
                    Some((s.server_name().to_owned(), s.server_dir().to_path_buf())),
                ),
                None => (false, false, None),
            }
        };
        let mut bg_raw_lines: HashMap<String, Vec<String>> = HashMap::new();
        let bg_stopped = {
            let mut bg = bg_mon_poll.borrow_mut();
            let before = bg.len();
            for (key, session) in bg.iter_mut() {
                let d = session.poll_process_detailed(&user_dir);
                poll_warnings.extend(session.take_warnings());
                if !d.raw_output_lines.is_empty() {
                    bg_raw_lines.insert(key.clone(), d.raw_output_lines);
                }
            }
            bg.retain(|_, s| s.is_running());
            bg.len() < before
        };
        let any_running = now_fg_running || !bg_mon_poll.borrow().is_empty();
        let run_win_check = if any_running {
            idle_tick.set(0);
            true
        } else {
            let next = idle_tick.get().wrapping_add(1) % 4;
            idle_tick.set(next);
            next == 0
        };
        if let Some(w) = weak_poll.upgrade() {
            let lang = msm_app::i18n::active_language();
            for warn_msg in poll_warnings {
                show_toast(
                    &w,
                    lang.tr("登記表警告", "Registry warning"),
                    &warn_msg,
                    ToastSeverity::Warning,
                );
            }
            if run_win_check && let Some(hwnd) = window_hwnd(&w) {
                let max_now = is_window_maximized(hwnd);
                let min_now = is_window_minimized(hwnd);
                if min_now != last_min_poll.get() {
                    last_min_poll.set(min_now);
                    let _ = set_current_process_eco_qos(min_now);
                }
                if max_now != w.get_window_maximized() {
                    w.set_window_maximized(max_now);
                }
                if !max_now
                    && !min_now
                    && let Some(rect) = get_window_rect_px(hwnd)
                {
                    *bounds_poll.borrow_mut() = Some(rect);
                }
            }
            if poll_delta.any_changed() {
                sync_monitor_ui_delta(&w, &monitor_poll, false, Some(&poll_delta));
            }
            if !prev_fg_ready
                && now_fg_ready
                && let Some((srv_name, srv_dir)) = ready_info
            {
                let port = read_server_bind_endpoint(&srv_dir).1;
                let (title, msg) = if lang.is_english() {
                    (
                        format!("Server Online — {srv_name}"),
                        format!("Server {srv_name} is ready and listening on port {port}."),
                    )
                } else {
                    (
                        format!("伺服器啟動成功 — {srv_name}"),
                        format!("伺服器 {srv_name} 啟動完成！已在通訊埠 {port} 開啟服務。"),
                    )
                };
                show_toast(&w, &title, &msg, ToastSeverity::Success);
                trigger_monitor_network_probe(&w, &srv_dir);
                sync_monitor_ui(&w, &monitor_poll, true);
            }
            if (prev_fg_running && !now_fg_running) || bg_stopped {
                refresh_server_list(&w, &state_poll, None);
            }
            enum LiveBackupTickAction {
                SendCmd {
                    server_name: String,
                    cmd: &'static str,
                },
                FinishWithToast {
                    scheduled_key: Option<String>,
                    title: &'static str,
                    message: String,
                    severity: ToastSeverity,
                },
                StartArchive(PendingLiveBackup),
            }
            let tick_actions: Vec<LiveBackupTickAction> = PENDING_LIVE_BACKUPS.with(|slot| {
                let mut pending = slot.borrow_mut();
                if pending.is_empty() {
                    return Vec::new();
                }
                let mut actions = Vec::new();
                let now = std::time::Instant::now();
                let fg_name_lower = monitor_poll
                    .borrow()
                    .as_ref()
                    .map(|s| s.server_name().to_ascii_lowercase());
                let shutting_down = is_shutdown_in_flight();
                let mut idx = 0;
                while idx < pending.len() {
                    let srv_name = pending[idx].server_name.clone();
                    let srv_key = srv_name.to_ascii_lowercase();
                    let still_running =
                        is_server_running_in_monitors(&monitor_poll, &bg_mon_poll, &srv_name);
                    if !still_running {
                        if shutting_down {
                            idx += 1;
                            continue;
                        }
                        let mut removed = pending.remove(idx);
                        ACTIVE_LIVE_BACKUPS.with(|s| {
                            s.borrow_mut().remove(&srv_key);
                        });
                        let _ = removed.coordinator.begin_resume_save();
                        removed.coordinator.finish_resume();
                        actions.push(LiveBackupTickAction::FinishWithToast {
                            scheduled_key: removed.scheduled_key,
                            title: lang.tr("即時熱備份已取消", "Live backup cancelled"),
                            message: if lang.is_english() {
                                format!("Server \"{srv_name}\" has stopped.")
                            } else {
                                format!("伺服器「{srv_name}」已停止運作。")
                            },
                            severity: ToastSeverity::Warning,
                        });
                        continue;
                    }
                    let lines: &[String] = if fg_name_lower.as_deref() == Some(srv_key.as_str()) {
                        &poll_delta.raw_output_lines
                    } else {
                        bg_raw_lines.get(&srv_key).map(Vec::as_slice).unwrap_or(&[])
                    };
                    let mut saved = false;
                    let mut unknown = false;
                    for line in lines {
                        let clean = msm_app::console_log::strip_ansi_codes(line);
                        match msm_core::LiveBackupCoordinator::classify_output_line(&clean) {
                            msm_core::SaveOutputSignal::WorldSaved => saved = true,
                            msm_core::SaveOutputSignal::UnknownCommand => unknown = true,
                            _ => {}
                        }
                    }
                    if saved {
                        let mut job = pending.remove(idx);
                        let _ = job.coordinator.mark_saved_and_begin_archiving();
                        actions.push(LiveBackupTickAction::StartArchive(job));
                        continue;
                    }
                    if unknown && !pending[idx].fell_back_save_all {
                        pending[idx].fell_back_save_all = true;
                        if let Some(cmd) = pending[idx].coordinator.fallback_flush_command() {
                            actions.push(LiveBackupTickAction::SendCmd {
                                server_name: srv_name,
                                cmd,
                            });
                        }
                        idx += 1;
                        continue;
                    }
                    if unknown || now >= pending[idx].deadline {
                        let mut removed = pending.remove(idx);
                        ACTIVE_LIVE_BACKUPS.with(|s| {
                            s.borrow_mut().remove(&srv_key);
                        });
                        if let Some(resume_cmd) = removed.coordinator.begin_resume_save() {
                            actions.push(LiveBackupTickAction::SendCmd {
                                server_name: srv_name.clone(),
                                cmd: resume_cmd,
                            });
                            removed.coordinator.finish_resume();
                        }
                        actions.push(LiveBackupTickAction::FinishWithToast {
                            scheduled_key: removed.scheduled_key,
                            title: lang.tr("即時熱備份前置存檔失敗", "Live backup pre-save failed"),
                            message: if lang.is_english() {
                                format!(
                                    "Server \"{srv_name}\" did not finish saving within 30s or does not support the save command. Backup aborted."
                                )
                            } else {
                                format!(
                                    "伺服器「{srv_name}」未於 30 秒內完成存檔或指令不支援，已中止備份。"
                                )
                            },
                            severity: ToastSeverity::Warning,
                        });
                        continue;
                    }
                    idx += 1;
                }
                actions
            });
            let retry_names: Vec<String> = PENDING_SAVE_ON_RETRY.with(|slot| {
                let mut list = slot.borrow_mut();
                std::mem::take(&mut *list)
            });
            let mut still_pending_save_on = Vec::new();
            for srv_name in retry_names {
                if !is_server_running_in_monitors(&monitor_poll, &bg_mon_poll, &srv_name) {
                    continue;
                }
                if send_command_to_running_session(
                    &monitor_poll,
                    &bg_mon_poll,
                    &srv_name,
                    "save-on",
                ) {
                    let user_dir = state_poll.borrow().user_data_dir().clone();
                    set_live_backup_active_logged(&user_dir, &srv_name, false);
                    AppLogger::info(
                        "backup",
                        format!("Automatically retried and sent save-on to server: {srv_name}"),
                    );
                    let msg = if lang.is_english() {
                        format!("Successfully sent `save-on` to \"{srv_name}\".")
                    } else {
                        format!("已成功對「{srv_name}」補送 `save-on` 指令。")
                    };
                    show_toast(
                        &w,
                        lang.tr("已恢復自動存檔", "Auto-save resumed"),
                        &msg,
                        ToastSeverity::Success,
                    );
                } else {
                    still_pending_save_on.push(srv_name);
                }
            }
            if !still_pending_save_on.is_empty() {
                PENDING_SAVE_ON_RETRY.with(|slot| {
                    let mut list = slot.borrow_mut();
                    for name in still_pending_save_on {
                        if !list.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                            list.push(name);
                        }
                    }
                });
            }

            let mut ready_backups: Vec<PendingLiveBackup> = Vec::new();
            for act in tick_actions {
                match act {
                    LiveBackupTickAction::SendCmd { server_name, cmd } => {
                        if send_command_to_running_session(
                            &monitor_poll,
                            &bg_mon_poll,
                            &server_name,
                            cmd,
                        ) {
                            if cmd == "save-on" {
                                let user_dir = state_poll.borrow().user_data_dir().clone();
                                set_live_backup_active_logged(&user_dir, &server_name, false);
                            }
                        } else {
                            if cmd == "save-on" {
                                PENDING_SAVE_ON_RETRY.with(|slot| {
                                    let mut list = slot.borrow_mut();
                                    if !list.iter().any(|n| n.eq_ignore_ascii_case(&server_name))
                                    {
                                        list.push(server_name.clone());
                                    }
                                });
                            }
                            AppLogger::warn(
                                "backup",
                                format!(
                                    "Live backup failed to send command `{cmd}` to running server: {server_name}"
                                ),
                            );
                        }
                    }
                    LiveBackupTickAction::FinishWithToast {
                        scheduled_key,
                        title,
                        message,
                        severity,
                    } => {
                        if let Some(key) = scheduled_key {
                            in_flight_poll.borrow_mut().remove(&key);
                        }
                        w.set_busy_message("".into());
                        show_toast(&w, title, &message, severity);
                    }
                    LiveBackupTickAction::StartArchive(job) => ready_backups.push(job),
                }
            }

            for job in ready_backups {
                let selected = job.server_name;
                let root_bg = job.root;
                let user_bg = job.user_dir;
                let retention = job.retention;
                let sched_key = job.scheduled_key;
                let state_done = state_poll.clone();
                let monitor_done = monitor_poll.clone();
                let bg_mon_done = bg_mon_poll.clone();
                let in_flight_done = in_flight_poll.clone();
                let mut coordinator = job.coordinator;
                let selected_for_resume = selected.clone();
                let busy_label = if sched_key.is_some() {
                    if lang.is_english() {
                        format!("Creating scheduled backup for {selected} (auto-save paused)...")
                    } else {
                        format!("正在建立 {selected} 排程自動備份（已暫停自動存檔）...")
                    }
                } else if lang.is_english() {
                    format!("Creating live backup for {selected} (auto-save paused)...")
                } else {
                    format!("正在建立 {selected} 即時熱備份（已暫停自動存檔）...")
                };
                let user_dir_resume = user_bg.clone();
                let backup_note = job.note;
                spawn_ui_task(
                    &w,
                    &busy_label,
                    move || {
                        create_backup_with_note(
                            &root_bg,
                            &user_bg,
                            &selected,
                            retention,
                            msm_core::BackupMode::Live,
                            backup_note.as_deref(),
                        )
                        .map(|r| (selected, r))
                    },
                    move |w, res| {
                        ACTIVE_LIVE_BACKUPS.with(|s| {
                            s.borrow_mut()
                                .remove(&selected_for_resume.to_ascii_lowercase());
                        });
                        if let Some(key_done) = sched_key {
                            in_flight_done.borrow_mut().remove(&key_done);
                        }
                        let mut save_on_failed = false;
                        if let Some(resume_cmd) = coordinator.begin_resume_save() {
                            if send_command_to_running_session(
                                &monitor_done,
                                &bg_mon_done,
                                &selected_for_resume,
                                resume_cmd,
                            ) {
                                coordinator.finish_resume();
                                set_live_backup_active_logged(
                                    &user_dir_resume,
                                    &selected_for_resume,
                                    false,
                                );
                            } else {
                                save_on_failed = true;
                                coordinator.abort_keeping_recovery_flag();
                                PENDING_SAVE_ON_RETRY.with(|slot| {
                                    let mut list = slot.borrow_mut();
                                    if !list
                                        .iter()
                                        .any(|n| n.eq_ignore_ascii_case(&selected_for_resume))
                                    {
                                        list.push(selected_for_resume.clone());
                                    }
                                });
                                AppLogger::warn(
                                    "backup",
                                    format!(
                                        "Failed to send save-on after live backup to running server: {selected_for_resume} (queued for auto-retry)"
                                    ),
                                );
                            }
                        }
                        let lang = msm_app::i18n::active_language();
                        match res {
                            Ok((srv, result)) => {
                                let (cur_root, cur_user) = {
                                    let b = state_done.borrow();
                                    (b.servers_root_path(), b.user_data_dir().clone())
                                };
                                refresh_backups_for(&w, &cur_root, &cur_user, &srv);
                                AppLogger::info(
                                    "backup",
                                    format!(
                                        "Live backup created: {} ({} files)",
                                        result.file_name, result.summary.entry_count
                                    ),
                                );
                                if save_on_failed {
                                    let msg = if lang.is_english() {
                                        format!(
                                            "Created {}, but could not automatically send `save-on`. Please run `save-on` manually in the server console to resume world auto-saving.",
                                            result.file_name
                                        )
                                    } else {
                                        format!(
                                            "已建立 {}，但無法自動送出 `save-on` 恢復自動存檔。請至伺服器主控台手動輸入 `save-on`，以免世界停止自動存檔。",
                                            result.file_name
                                        )
                                    };
                                    show_toast(
                                        &w,
                                        lang.tr(
                                            "即時熱備份已建立（請手動執行 save-on）",
                                            "Live backup created (run save-on manually)",
                                        ),
                                        &msg,
                                        ToastSeverity::Warning,
                                    );
                                } else if !result.critical_skipped.is_empty() {
                                    let msg = if lang.is_english() {
                                        format!(
                                            "Created {}, but skipped {} critical file(s) (old backups not rotated): {}",
                                            result.file_name,
                                            result.critical_skipped.len(),
                                            result.critical_skipped.join(", ")
                                        )
                                    } else {
                                        format!(
                                            "已建立 {}，但略過 {} 個重要檔案（未輪替舊備份）：{}",
                                            result.file_name,
                                            result.critical_skipped.len(),
                                            result.critical_skipped.join(", ")
                                        )
                                    };
                                    show_toast(
                                        &w,
                                        lang.tr(
                                            "即時熱備份完成（有警告）",
                                            "Live backup completed with warnings",
                                        ),
                                        &msg,
                                        ToastSeverity::Warning,
                                    );
                                } else {
                                    let msg = if lang.is_english() {
                                        format!(
                                            "Created {} ({})",
                                            result.file_name,
                                            lang.plural(
                                                result.summary.entry_count,
                                                "檔",
                                                "file",
                                                "files",
                                            )
                                        )
                                    } else {
                                        format!(
                                            "已建立 {}（{} 檔）",
                                            result.file_name, result.summary.entry_count
                                        )
                                    };
                                    show_toast(
                                        &w,
                                        lang.tr("即時熱備份完成", "Live backup complete"),
                                        &msg,
                                        ToastSeverity::Success,
                                    );
                                }
                            }
                            Err(err) => {
                                AppLogger::error_with_detail("backup", "Live backup failed", &err);
                                let detail = msm_app::i18n::format_core_error(&err, lang);
                                let msg = if save_on_failed {
                                    if lang.is_english() {
                                        format!(
                                            "{detail}\n(Also failed to send `save-on`; please run `save-on` manually in the console to resume auto-save.)"
                                        )
                                    } else {
                                        format!(
                                            "{detail}\n（另無法自動送出 `save-on`，請至主控台手動輸入 `save-on` 恢復自動存檔）"
                                        )
                                    }
                                } else {
                                    detail
                                };
                                show_toast(
                                    &w,
                                    lang.tr("建立備份失敗", "Backup failed"),
                                    &msg,
                                    ToastSeverity::Error,
                                );
                            }
                        }
                    },
                );
            }
        }
    });
    poll_timer
}

fn spawn_scheduled_backup_timer(
    ctx: &super::AppContext<'_>,
    scheduled_next_runs: Rc<RefCell<HashMap<String, SystemTime>>>,
    scheduled_in_flight: Rc<RefCell<HashSet<String>>>,
) -> Timer {
    let scheduled_backup_timer = Timer::default();
    let state_sched = ctx.state.clone();
    let monitor_sched = ctx.monitor.clone();
    let bg_mon_sched = ctx.background_monitors.clone();
    let next_runs = scheduled_next_runs;
    let in_flight = scheduled_in_flight;
    scheduled_backup_timer.start(TimerMode::Repeated, Duration::from_secs(60), move || {
        let (root, user_dir, retention) = {
            let b = state_sched.borrow();
            (
                b.servers_root_path(),
                b.user_data_dir().clone(),
                b.settings().backup_retention_count,
            )
        };
        let snapshot = match ServerRegistryStore::new(&root).snapshot() {
            Ok(s) => s,
            Err(err) => {
                AppLogger::warn_with_detail(
                    "backup",
                    "Scheduled backup failed to read server registry",
                    &err,
                );
                return;
            }
        };
        let now = SystemTime::now();
        for cfg in snapshot.into_values().filter_map(|p| p.to_domain(&root)) {
            let name = cfg.name().as_str().to_owned();
            let key = name.to_ascii_lowercase();
            if !cfg.is_scheduled_backup_enabled() {
                next_runs.borrow_mut().remove(&key);
                continue;
            }
            let ready = monitor_sched.borrow().as_ref().is_some_and(|s| {
                s.server_name().eq_ignore_ascii_case(&name) && s.is_running() && s.is_ready()
            }) || bg_mon_sched
                .borrow()
                .get(&key)
                .is_some_and(|s| s.is_running() && s.is_ready());
            if !ready {
                next_runs.borrow_mut().remove(&key);
                continue;
            }
            let scheduled_at = {
                let mut map = next_runs.borrow_mut();
                let entry = map.entry(key.clone()).or_insert_with(|| {
                    ScheduledBackupPolicy::next_run_time(&cfg, now).unwrap_or(now)
                });
                Some(*entry)
            };
            let is_busy = in_flight.borrow().contains(&key)
                || ACTIVE_LIVE_BACKUPS.with(|slot| slot.borrow().contains(&key))
                || PENDING_LIVE_BACKUPS.with(|slot| {
                    slot.borrow()
                        .iter()
                        .any(|p| p.server_name.eq_ignore_ascii_case(&name))
                });
            if !ScheduledBackupPolicy::should_trigger(&cfg, ready, is_busy, now, scheduled_at) {
                continue;
            }
            if let Some(next_at) = ScheduledBackupPolicy::next_run_time(&cfg, now) {
                next_runs.borrow_mut().insert(key.clone(), next_at);
            }
            in_flight.borrow_mut().insert(key.clone());
            let (job, init_cmds) = PendingLiveBackup::new(
                name.clone(),
                root.clone(),
                user_dir.clone(),
                retention,
                Some(key.clone()),
            );
            if !send_live_backup_init_cmds(
                &monitor_sched,
                &bg_mon_sched,
                &job.user_dir,
                &name,
                &init_cmds,
                "Scheduled live backup",
            ) {
                in_flight.borrow_mut().remove(&key);
                continue;
            }
            ACTIVE_LIVE_BACKUPS.with(|slot| {
                slot.borrow_mut().insert(key.clone());
            });
            PENDING_LIVE_BACKUPS.with(|slot| {
                slot.borrow_mut().push(job);
            });
        }
    });
    scheduled_backup_timer
}

struct StartServerTaskCtx {
    root: PathBuf,
    user_dir: PathBuf,
    srv_name: String,
    monitor: Rc<RefCell<Option<ServerMonitorSession>>>,
    bg_mon: Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
    state: Rc<RefCell<AppShellState>>,
    log_prefix: &'static str,
}

fn spawn_start_server_task(w: &MainWindow, ctx: StartServerTaskCtx) {
    let StartServerTaskCtx {
        root,
        user_dir,
        srv_name,
        monitor,
        bg_mon,
        state,
        log_prefix,
    } = ctx;
    let lang = msm_app::i18n::active_language();
    let root_bg = root;
    let user_bg = user_dir.clone();
    let srv_bg = srv_name.clone();
    let busy = if lang.is_english() {
        format!("Preparing to start {srv_name}...")
    } else {
        format!("正在準備啟動 {srv_name}...")
    };
    spawn_ui_task(
        w,
        &busy,
        move || ServerMonitorSession::prepare_start_server(&root_bg, &user_bg, &srv_bg),
        move |w, prep_res| {
            let lang = msm_app::i18n::active_language();
            let result = prep_res.and_then(|prepared| {
                ServerMonitorSession::check_port_available(&prepared.server_dir)?;
                let mut guard = monitor.borrow_mut();
                if let Some(session) = guard.as_mut()
                    && session.server_name().eq_ignore_ascii_case(&srv_name)
                {
                    session
                        .spawn_prepared_server(prepared, &user_dir)
                        .map(|pid| (pid, session.take_warnings()))
                } else {
                    drop(guard);
                    let key = srv_name.to_ascii_lowercase();
                    if bg_mon
                        .borrow()
                        .get(&key)
                        .is_some_and(ServerMonitorSession::is_running)
                    {
                        let msg = if lang.is_english() {
                            format!("Server \"{srv_name}\" is already running in the background.")
                        } else {
                            format!("伺服器「{srv_name}」已在背景執行中")
                        };
                        return Err(msm_core::CoreError::process(msg));
                    }
                    let mut bg_session =
                        ServerMonitorSession::new(srv_name.clone(), prepared.server_dir.clone());
                    let pid = bg_session.spawn_prepared_server(prepared, &user_dir)?;
                    let warns = bg_session.take_warnings();
                    bg_mon.borrow_mut().insert(key, bg_session);
                    Ok((pid, warns))
                }
            });
            match result {
                Ok((pid, warnings)) => {
                    AppLogger::info("server", format!("{log_prefix}: {srv_name} (PID={pid})"));
                    sync_monitor_ui(&w, &monitor, true);
                    refresh_server_list(&w, &state, None);
                    for warn_msg in warnings {
                        show_toast(
                            &w,
                            lang.tr("登記表警告", "Registry warning"),
                            &warn_msg,
                            ToastSeverity::Warning,
                        );
                    }
                }
                Err(err) => {
                    let detail = msm_app::i18n::format_core_error(&err, lang);
                    show_toast(
                        &w,
                        lang.tr("啟動伺服器失敗", "Failed to start server"),
                        &detail,
                        ToastSeverity::Error,
                    );
                }
            }
        },
    );
}

pub(super) fn send_live_backup_init_cmds(
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
    bg_mon: &Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
    user_dir: &Path,
    server_name: &str,
    init_cmds: &[&'static str],
    label: &str,
) -> bool {
    let mut save_off_sent = false;
    for &cmd in init_cmds {
        if !send_command_to_running_session(monitor, bg_mon, server_name, cmd) {
            AppLogger::warn(
                "backup",
                format!("{label} failed to send command: server={server_name}, cmd={cmd}"),
            );
            if save_off_sent {
                if send_command_to_running_session(monitor, bg_mon, server_name, "save-on") {
                    set_live_backup_active_logged(user_dir, server_name, false);
                    AppLogger::info(
                        "backup",
                        format!("{label} aborted; automatically sent save-on to {server_name}"),
                    );
                } else {
                    set_live_backup_active_logged(user_dir, server_name, true);
                    PENDING_SAVE_ON_RETRY.with(|slot| {
                        let mut list = slot.borrow_mut();
                        if !list.iter().any(|n| n.eq_ignore_ascii_case(server_name)) {
                            list.push(server_name.to_owned());
                        }
                    });
                    AppLogger::warn(
                        "backup",
                        format!(
                            "{label} aborted; failed to send save-on, marked live_backup_active and queued for retry: {server_name}"
                        ),
                    );
                }
            }
            return false;
        }
        if cmd == "save-off" {
            save_off_sent = true;
        }
    }
    set_live_backup_active_logged(user_dir, server_name, true);
    true
}

fn schedule_player_list_refresh(
    w: &MainWindow,
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
) {
    sync_monitor_ui(w, monitor, true);
    let w_600 = w.as_weak();
    let m_600 = monitor.clone();
    let t600 = Timer::default();
    t600.start(
        TimerMode::SingleShot,
        Duration::from_millis(600),
        move || {
            if let Some(win) = w_600.upgrade() {
                sync_monitor_ui(&win, &m_600, true);
            }
        },
    );
    PLAYER_REFRESH_TIMER_600.with(|slot| *slot.borrow_mut() = Some(t600));
    let w_1500 = w.as_weak();
    let m_1500 = monitor.clone();
    let t1500 = Timer::default();
    t1500.start(
        TimerMode::SingleShot,
        Duration::from_millis(1500),
        move || {
            if let Some(win) = w_1500.upgrade() {
                sync_monitor_ui(&win, &m_1500, true);
            }
        },
    );
    PLAYER_REFRESH_TIMER_1500.with(|slot| *slot.borrow_mut() = Some(t1500));
}
