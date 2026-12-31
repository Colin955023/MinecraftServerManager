use crate::*;

fn dispatch_init_boot_event(
    w: &MainWindow,
    _state: &Rc<RefCell<AppShellState>>,
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
    bg_mon: &Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
    init_started: &Rc<Cell<bool>>,
    init_server_name: &Rc<RefCell<Option<String>>>,
    event: InitBootEvent,
) {
    match event {
        InitBootEvent::Started {
            server_name,
            server_dir,
        } => {
            init_started.set(true);
            *init_server_name.borrow_mut() = Some(server_name.clone());
            w.invoke_navigate_requested(NavPage::Monitor.as_index());
            if let Some(prev) = monitor.borrow_mut().take()
                && prev.is_running()
            {
                bg_mon
                    .borrow_mut()
                    .insert(prev.server_name().to_ascii_lowercase(), prev);
            }
            let mut session = ServerMonitorSession::new(server_name, server_dir);
            session.push_display_lines(&[
                "[初始化驗證] 正在啟動伺服器並等待就緒（偵測到 Done (...) 後將自動停止）..."
                    .to_owned(),
            ]);
            *monitor.borrow_mut() = Some(session);
            sync_monitor_ui(w, monitor, true);
        }
        InitBootEvent::Stage(msg) => {
            w.set_busy_message(msg.into());
        }
        InitBootEvent::ConsoleLines(lines) => {
            if lines.is_empty() {
                return;
            }
            let expected = init_server_name.borrow().clone();
            let pushed_fg = {
                let mut guard = monitor.borrow_mut();
                if let (Some(session), Some(target)) = (guard.as_mut(), expected.as_deref())
                    && init_started.get()
                    && session.server_name().eq_ignore_ascii_case(target)
                {
                    session.push_display_lines(&lines);
                    true
                } else {
                    false
                }
            };
            if pushed_fg {
                sync_monitor_ui(w, monitor, false);
            }
        }
        InitBootEvent::Finished {
            verified_ready,
            summary,
        } => {
            let tag = if verified_ready {
                "[初始化驗證完成]"
            } else {
                "[初始化驗證未就緒]"
            };
            let line = format!("{tag} {summary}");
            let expected = init_server_name.borrow().clone();
            let pushed_fg = {
                let mut guard = monitor.borrow_mut();
                if let (Some(session), Some(target)) = (guard.as_mut(), expected.as_deref())
                    && init_started.get()
                    && session.server_name().eq_ignore_ascii_case(target)
                {
                    session.push_display_lines(&[line]);
                    true
                } else {
                    false
                }
            };
            if pushed_fg {
                sync_monitor_ui(w, monitor, false);
            }
        }
    }
}

type InitBootPumpHandle = (
    std::sync::mpsc::Sender<InitBootEvent>,
    Rc<dyn Fn(&MainWindow)>,
);

fn spawn_init_boot_pump(
    w: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
    bg_mon: &Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
) -> InitBootPumpHandle {
    let (tx, rx) = std::sync::mpsc::channel::<InitBootEvent>();
    let rx_cell = Rc::new(RefCell::new(Some(rx)));
    let init_started = Rc::new(Cell::new(false));
    let init_server_name: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let timer_slot: Rc<RefCell<Option<Timer>>> = Rc::new(RefCell::new(None));

    let rx_drain = rx_cell;
    let timer_drain = timer_slot.clone();
    let state_drain = state.clone();
    let mon_drain = monitor.clone();
    let bg_drain = bg_mon.clone();
    let started_drain = init_started;
    let server_name_drain = init_server_name;
    let drain_fn: Rc<dyn Fn(&MainWindow)> = Rc::new(move |win: &MainWindow| {
        let mut disconnected = false;
        let mut pending = Vec::new();
        if let Some(rx) = rx_drain.borrow().as_ref() {
            loop {
                match rx.try_recv() {
                    Ok(ev) => pending.push(ev),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        for ev in pending {
            dispatch_init_boot_event(
                win,
                &state_drain,
                &mon_drain,
                &bg_drain,
                &started_drain,
                &server_name_drain,
                ev,
            );
        }
        if disconnected {
            if let Some(t) = timer_drain.borrow_mut().take() {
                t.stop();
            }
            *rx_drain.borrow_mut() = None;
        }
    });

    let weak_pump = w.as_weak();
    let drain_tick = drain_fn.clone();
    let timer_tick = Rc::downgrade(&timer_slot);
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
        if let Some(win) = weak_pump.upgrade() {
            drain_tick(&win);
        } else if let Some(slot) = timer_tick.upgrade()
            && let Some(t) = slot.borrow_mut().take()
        {
            t.stop();
        }
    });
    *timer_slot.borrow_mut() = Some(timer);

    (tx, drain_fn)
}

pub(crate) fn register(ctx: &super::AppContext<'_>) {
    register_catalog_callbacks(ctx);
    register_create_form_callbacks(ctx);
    register_create_submit(ctx);
    register_import_submit(ctx);
}

fn register_catalog_callbacks(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;

    {
        let state_rl = state.clone();
        let weak_rl = window.as_weak();
        window.on_create_reload_loader_versions_requested(move || {
            let Some(w) = weak_rl.upgrade() else {
                return;
            };
            let user_dir = state_rl.borrow().user_data_dir().clone();
            let loader_idx = w.get_create_loader_index();
            let current_mc = w.get_create_mc_version().to_string();
            if current_mc.trim().is_empty() {
                show_toast(
                    &w,
                    "無法重新載入載入器版本",
                    "請先選擇一個 Minecraft 版本。",
                    ToastSeverity::Warning,
                );
                return;
            }
            let req_gen = CREATE_CATALOG_GEN.with(|g| {
                let next = g.get().wrapping_add(1);
                g.set(next);
                next
            });
            spawn_ui_task(
                &w,
                "正在重新載入載入器版本清單...",
                move || {
                    fetch_loader_versions_for_mc_cached(&user_dir, loader_idx, &current_mc, true)
                },
                move |w, res| {
                    if CREATE_CATALOG_GEN.with(|g| g.get()) != req_gen {
                        return;
                    }
                    match res {
                        Ok(loader_list) => {
                            w.set_create_loader_versions(to_string_model(&loader_list));
                            w.set_create_loader_version(
                                loader_list.first().cloned().unwrap_or_default().into(),
                            );
                            let msg = if loader_list.is_empty() {
                                "已是最新狀態，目前沒有新的版本資料。".to_owned()
                            } else {
                                format!(
                                    "已更新載入器版本清單，共 {} 筆可用版本。",
                                    loader_list.len()
                                )
                            };
                            show_toast(&w, "已更新載入器版本", &msg, ToastSeverity::Success);
                        }
                        Err(err) => {
                            show_toast(
                                &w,
                                "重新載入載入器版本失敗",
                                &err.to_string(),
                                ToastSeverity::Error,
                            );
                        }
                    }
                },
            );
        });
    }

    {
        let state_cat = state.clone();
        let weak_cat = window.as_weak();
        window.on_create_reload_catalog_requested(move || {
            let Some(w) = weak_cat.upgrade() else {
                return;
            };
            let user_dir = state_cat.borrow().user_data_dir().clone();
            let user_dir_done = user_dir.clone();
            let loader_idx = w.get_create_loader_index();
            let current_mc = w.get_create_mc_version().to_string();
            let req_gen = CREATE_CATALOG_GEN.with(|g| {
                let next = g.get().wrapping_add(1);
                g.set(next);
                next
            });
            spawn_ui_task(
                &w,
                "正在重新載入 Minecraft 版本清單...",
                move || {
                    let mc_list = fetch_mc_versions_for_loader_cached(&user_dir, loader_idx, true)?;
                    let picked_mc = if mc_list.iter().any(|v| v == &current_mc) {
                        current_mc
                    } else {
                        mc_list.first().cloned().unwrap_or(current_mc)
                    };
                    Ok::<_, msm_core::CoreError>((mc_list, picked_mc))
                },
                move |w, res| {
                    if CREATE_CATALOG_GEN.with(|g| g.get()) != req_gen {
                        return;
                    }
                    match res {
                        Ok((mc_list, picked_mc)) => {
                            let mc_count = mc_list.len();
                            let picked_idx =
                                mc_list.iter().position(|v| v == &picked_mc).unwrap_or(0) as i32;
                            let mc_model: Vec<SharedString> =
                                mc_list.into_iter().map(Into::into).collect();
                            w.set_create_mc_versions(to_model(mc_model));
                            w.set_create_mc_version_index(picked_idx);
                            w.set_create_mc_version(picked_mc.clone().into());
                            maybe_apply_default_server_name(&w, loader_idx, &picked_mc);
                            refresh_create_jvm_preview(&w, &user_dir_done);
                            let msg = if mc_count == 0 {
                                "已是最新狀態，目前沒有可用的 Minecraft 版本資料。".to_owned()
                            } else {
                                format!("已更新 Minecraft 版本清單，共 {mc_count} 筆可用版本。")
                            };
                            show_toast(
                                &w,
                                "已更新 Minecraft 版本清單",
                                &msg,
                                ToastSeverity::Success,
                            );
                        }
                        Err(err) => {
                            AppLogger::warn_with_detail(
                                "catalog",
                                "載入 Minecraft 版本清單失敗",
                                &err,
                            );
                            show_toast(
                                &w,
                                "載入版本清單失敗",
                                &err.to_string(),
                                ToastSeverity::Warning,
                            );
                        }
                    }
                },
            );
        });
    }

    {
        let state_lc = state.clone();
        let weak_lc = window.as_weak();
        window.on_create_loader_changed(move |loader_idx| {
            let Some(w) = weak_lc.upgrade() else {
                return;
            };
            let user_dir = state_lc.borrow().user_data_dir().clone();
            if let Some(mc_list) = try_read_cached_mc_versions(&user_dir, loader_idx) {
                let picked_mc = mc_list.first().cloned().unwrap_or_default();
                let mc_model: Vec<SharedString> = mc_list.into_iter().map(Into::into).collect();
                w.set_create_mc_versions(to_model(mc_model));
                w.set_create_mc_version_index(0);
                if !picked_mc.is_empty() {
                    w.set_create_mc_version(picked_mc.clone().into());
                    maybe_apply_default_server_name(&w, loader_idx, &picked_mc);
                }
                refresh_create_jvm_preview(&w, &user_dir);
                if let Some(lv) = try_read_cached_loader_versions(&user_dir, loader_idx, &picked_mc)
                {
                    let lv_model: Vec<SharedString> = lv.iter().cloned().map(Into::into).collect();
                    w.set_create_loader_versions(to_model(lv_model));
                    w.set_create_loader_version(lv.first().cloned().unwrap_or_default().into());
                    return;
                }
                if !picked_mc.is_empty() {
                    let mc_bg = picked_mc;
                    let req_gen = CREATE_CATALOG_GEN.with(|g| {
                        let next = g.get().wrapping_add(1);
                        g.set(next);
                        next
                    });
                    spawn_ui_task(
                        &w,
                        "正在取得載入器版本...",
                        move || {
                            fetch_loader_versions_for_mc_cached(
                                &user_dir, loader_idx, &mc_bg, false,
                            )
                        },
                        move |w, res| {
                            if CREATE_CATALOG_GEN.with(|g| g.get()) != req_gen {
                                return;
                            }
                            match res {
                                Ok(loader_list) => {
                                    let lv_model: Vec<SharedString> =
                                        loader_list.iter().cloned().map(Into::into).collect();
                                    w.set_create_loader_versions(to_model(lv_model));
                                    w.set_create_loader_version(
                                        loader_list.first().cloned().unwrap_or_default().into(),
                                    );
                                }
                                Err(err) => {
                                    show_toast(
                                        &w,
                                        "載入載入器版本失敗",
                                        &err.to_string(),
                                        ToastSeverity::Warning,
                                    );
                                }
                            }
                        },
                    );
                }
                return;
            }
            let req_gen = CREATE_CATALOG_GEN.with(|g| {
                let next = g.get().wrapping_add(1);
                g.set(next);
                next
            });
            let user_dir_done = user_dir.clone();
            spawn_ui_task(
                &w,
                "正在切換載入器版本清單...",
                move || {
                    let mc_list =
                        fetch_mc_versions_for_loader_cached(&user_dir, loader_idx, false)?;
                    let picked_mc = mc_list.first().cloned().unwrap_or_default();
                    let (loader_list, loader_err) = if picked_mc.is_empty() {
                        (Vec::new(), None)
                    } else {
                        match fetch_loader_versions_for_mc_cached(
                            &user_dir, loader_idx, &picked_mc, false,
                        ) {
                            Ok(list) => (list, None),
                            Err(err) => (Vec::new(), Some(err.to_string())),
                        }
                    };
                    Ok::<_, msm_core::CoreError>((mc_list, picked_mc, loader_list, loader_err))
                },
                move |w, res| {
                    if CREATE_CATALOG_GEN.with(|g| g.get()) != req_gen {
                        return;
                    }
                    match res {
                        Ok((mc_list, picked_mc, loader_list, loader_err)) => {
                            let mc_model: Vec<SharedString> =
                                mc_list.into_iter().map(Into::into).collect();
                            let lv_model: Vec<SharedString> =
                                loader_list.iter().cloned().map(Into::into).collect();
                            w.set_create_mc_versions(to_model(mc_model));
                            w.set_create_mc_version_index(0);
                            if !picked_mc.is_empty() {
                                w.set_create_mc_version(picked_mc.clone().into());
                                maybe_apply_default_server_name(&w, loader_idx, &picked_mc);
                            }
                            refresh_create_jvm_preview(&w, &user_dir_done);
                            w.set_create_loader_versions(to_model(lv_model));
                            w.set_create_loader_version(
                                loader_list.first().cloned().unwrap_or_default().into(),
                            );
                            if let Some(err_msg) = loader_err {
                                show_toast(
                                    &w,
                                    "載入載入器版本失敗",
                                    &err_msg,
                                    ToastSeverity::Warning,
                                );
                            }
                        }
                        Err(err) => {
                            AppLogger::warn("catalog", format!("切換載入器清單失敗：{err}"));
                            show_toast(
                                &w,
                                "載入版本失敗",
                                &err.to_string(),
                                ToastSeverity::Warning,
                            );
                        }
                    }
                },
            );
        });
    }

    {
        let state_mc = state.clone();
        let weak_mc = window.as_weak();
        window.on_create_mc_version_changed(move |mc_ver| {
            let Some(w) = weak_mc.upgrade() else {
                return;
            };
            let user_dir = state_mc.borrow().user_data_dir().clone();
            let loader_idx = w.get_create_loader_index();
            let mc = mc_ver.to_string();
            w.set_create_mc_version(mc.clone().into());
            maybe_apply_default_server_name(&w, loader_idx, &mc);
            refresh_create_jvm_preview(&w, &user_dir);
            if let Some(loader_list) = try_read_cached_loader_versions(&user_dir, loader_idx, &mc) {
                let lv_model: Vec<SharedString> =
                    loader_list.iter().cloned().map(Into::into).collect();
                w.set_create_loader_versions(to_model(lv_model));
                w.set_create_loader_version(
                    loader_list.first().cloned().unwrap_or_default().into(),
                );
                return;
            }
            let req_gen = CREATE_CATALOG_GEN.with(|g| {
                let next = g.get().wrapping_add(1);
                g.set(next);
                next
            });
            spawn_ui_task(
                &w,
                "正在取得載入器版本...",
                move || fetch_loader_versions_for_mc_cached(&user_dir, loader_idx, &mc, false),
                move |w, res| {
                    if CREATE_CATALOG_GEN.with(|g| g.get()) != req_gen {
                        return;
                    }
                    match res {
                        Ok(loader_list) => {
                            w.set_create_loader_versions(to_string_model(&loader_list));
                            w.set_create_loader_version(
                                loader_list.first().cloned().unwrap_or_default().into(),
                            );
                        }
                        Err(err) => {
                            show_toast(
                                &w,
                                "載入載入器版本失敗",
                                &err.to_string(),
                                ToastSeverity::Warning,
                            );
                        }
                    }
                },
            );
        });
    }
}

fn register_create_form_callbacks(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;
    let pending_confirm = ctx.pending_confirm;

    let weak_url = window.as_weak();
    window.on_open_url_requested(move |raw_url| {
        let url = raw_url.trim();
        let Some(w) = weak_url.upgrade() else {
            return;
        };
        if url.chars().any(char::is_control) {
            show_toast(
                &w,
                "無法開啟連結",
                "已拒絕開啟含控制字元的外部 URL",
                ToastSeverity::Warning,
            );
            return;
        }
        match msm_infra::http::TrustedHostPolicy::parse_external_https(url) {
            Ok(parsed) => {
                let rundll32_path = std::env::var_os("SystemRoot")
                    .filter(|v| !v.is_empty())
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
                    .join("System32")
                    .join("rundll32.exe");
                if let Err(err) = Command::new(&rundll32_path)
                    .args(["url.dll,FileProtocolHandler", parsed.as_str()])
                    .spawn()
                {
                    show_toast(
                        &w,
                        "開啟外部連結失敗",
                        &format!("無法啟動瀏覽器開啟連結：{err}"),
                        ToastSeverity::Warning,
                    );
                }
            }
            Err(err) => {
                show_toast(
                    &w,
                    "已拒絕開啟外部連結",
                    &err.to_string(),
                    ToastSeverity::Warning,
                );
            }
        }
    });

    {
        let state_cj = state.clone();
        let weak_cj = window.as_weak();
        window.on_create_auto_detect_java_requested(move || {
            let Some(w) = weak_cj.upgrade() else {
                return;
            };
            let user_dir = state_cj.borrow().user_data_dir().clone();
            let mc_ver = w.get_create_mc_version().to_string();
            let user_dir_bg = user_dir.clone();
            spawn_ui_task(
                &w,
                "正在自動偵測相容的 Java 環境...",
                move || auto_detect_java_for_mc(&user_dir_bg, &mc_ver),
                move |w, res| match res {
                    Ok((java_path, hint)) => {
                        w.set_create_java_path(java_path.into());
                        w.set_create_java_hint(hint.into());
                        refresh_create_jvm_preview(&w, &user_dir);
                    }
                    Err(err) => {
                        w.set_create_java_hint(err.to_string().into());
                        show_toast(
                            &w,
                            "自動偵測 Java 失敗",
                            &err.to_string(),
                            ToastSeverity::Warning,
                        );
                    }
                },
            );
        });
    }
    {
        let state_jp = state.clone();
        let weak_jp = window.as_weak();
        window.on_create_refresh_jvm_preview_requested(move || {
            if let Some(w) = weak_jp.upgrade() {
                let user_dir = state_jp.borrow().user_data_dir().clone();
                refresh_create_jvm_preview(&w, &user_dir);
            }
        });
    }
    {
        let state_jt = state.clone();
        let weak_jt = window.as_weak();
        window.on_create_recommended_jvm_toggled(move |enabled| {
            if let Some(w) = weak_jt.upgrade() {
                if enabled {
                    let user_dir = state_jt.borrow().user_data_dir().clone();
                    refresh_create_jvm_preview(&w, &user_dir);
                } else {
                    w.set_create_jvm_args("".into());
                }
            }
        });
    }
    {
        let weak_je = window.as_weak();
        window.on_create_jvm_args_edited(move |text| {
            if let Some(w) = weak_je.upgrade()
                && w.get_create_use_recommended_jvm()
            {
                let preview = w.get_create_recommended_jvm_preview().to_string();
                let raw_flags = preview
                    .split_once('：')
                    .map(|(_, args)| args.trim())
                    .unwrap_or("");
                if !raw_flags.is_empty()
                    && !jvm_args_match_ignoring_case_and_order(text.as_str(), raw_flags)
                {
                    w.set_create_use_recommended_jvm(false);
                }
            }
        });
    }
    {
        let confirm_rf = pending_confirm.clone();
        let weak_rf = window.as_weak();
        window.on_create_reset_form_requested(move || {
            if let Some(w) = weak_rf.upgrade() {
                *confirm_rf.borrow_mut() = Some(PendingConfirmAction::ResetCreateForm);
                show_confirm(
                    &w,
                    "重設建立表單確認",
                    "確定要將建立伺服器表單重設為初次啟動預設值嗎？目前的輸入內容將會清除。",
                    "確認重設",
                    true,
                );
            }
        });
    }
    {
        let user_dir_init = state.borrow().user_data_dir().clone();
        refresh_create_jvm_preview(window, &user_dir_init);
    }
}

fn is_valid_loader_version_format(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return false;
    }
    if trimmed.contains("..") || trimmed.starts_with('.') || trimmed.starts_with('-') {
        return false;
    }
    let has_digit = trimmed.chars().any(|c| c.is_ascii_digit());
    let chars_ok = trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'));
    has_digit && chars_ok
}

fn normalize_jvm_tokens(raw: &str) -> Vec<String> {
    let mut tokens: Vec<String> = raw
        .split_whitespace()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    tokens.sort();
    tokens
}

fn jvm_args_match_ignoring_case_and_order(a: &str, b: &str) -> bool {
    normalize_jvm_tokens(a) == normalize_jvm_tokens(b)
}

fn register_create_submit(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;
    let monitor = ctx.monitor;
    let background_monitors = ctx.background_monitors;

    let state_create = state.clone();
    let monitor_create = monitor.clone();
    let bg_mon_create = background_monitors.clone();
    let weak_create = window.as_weak();
    window.on_create_server_submitted(move || {
        let Some(w) = weak_create.upgrade() else {
            return;
        };
        let (root, user_dir) = {
            let borrowed = state_create.borrow();
            (
                borrowed.servers_root_path(),
                borrowed.user_data_dir().clone(),
            )
        };
        let loader_idx = w.get_create_loader_index();
        let loader_kind = match loader_from_index(loader_idx) {
            Ok(kind) => kind,
            Err(err) => {
                show_toast(&w, "表單驗證失敗", &err.to_string(), ToastSeverity::Warning);
                return;
            }
        };
        let name_raw = w.get_create_name().to_string();
        let name_trimmed = name_raw.trim();
        if name_trimmed.is_empty() {
            show_toast(
                &w,
                "表單驗證失敗",
                "請輸入伺服器名稱。",
                ToastSeverity::Warning,
            );
            return;
        }
        if let Err(err) = msm_domain::ServerName::parse(name_trimmed) {
            show_toast(
                &w,
                "表單驗證失敗",
                &format!("伺服器名稱無效：{err}"),
                ToastSeverity::Warning,
            );
            return;
        }
        if ServerRegistryStore::new(&root)
            .find_by_str(name_trimmed)
            .ok()
            .flatten()
            .is_some()
            || root.join(name_trimmed).exists()
        {
            show_toast(
                &w,
                "表單驗證失敗",
                &format!("伺服器名稱或目錄「{name_trimmed}」已存在，請更換名稱。"),
                ToastSeverity::Warning,
            );
            return;
        }
        let mc_ver_str = w.get_create_mc_version().to_string();
        if mc_ver_str.trim().is_empty() {
            show_toast(
                &w,
                "表單驗證失敗",
                "請先選擇 Minecraft 版本。",
                ToastSeverity::Warning,
            );
            return;
        }
        if let Err(err) = msm_domain::MinecraftVersion::parse(mc_ver_str.trim()) {
            show_toast(
                &w,
                "表單驗證失敗",
                &format!("Minecraft 版本無效：{err}"),
                ToastSeverity::Warning,
            );
            return;
        }
        let java_path_str = w.get_create_java_path().to_string();
        if !java_path_str.trim().is_empty() && !Path::new(java_path_str.trim()).is_file() {
            show_toast(
                &w,
                "表單驗證失敗",
                &format!("指定的 Java 路徑不存在：{}", java_path_str.trim()),
                ToastSeverity::Warning,
            );
            return;
        }
        let mem_max = w.get_create_memory_max().to_string();
        let mem_min_raw = w.get_create_memory_min().to_string();
        let (mem_max_mb, mem_min_opt) =
            match msm_app::server_pages::parse_memory_pair(&mem_max, &mem_min_raw) {
                Ok(pair) => pair,
                Err(err) => {
                    show_toast(&w, "表單驗證失敗", &err.to_string(), ToastSeverity::Warning);
                    return;
                }
            };
        if let Err(err) =
            msm_app::server_pages::validate_memory_against_system(mem_max_mb, mem_min_opt)
        {
            show_toast(&w, "記憶體設定無效", &err.to_string(), ToastSeverity::Error);
            return;
        }
        if !w.get_create_accept_eula() {
            show_toast(
                &w,
                "表單驗證失敗",
                "請先閱讀並同意 Minecraft EULA，未同意前無法建立伺服器。",
                ToastSeverity::Warning,
            );
            return;
        }
        let use_rec_on_submit =
            w.get_create_use_recommended_jvm() && w.get_create_jvm_args().trim().is_empty();
        let combined_jvm = match combine_recommended_and_custom_jvm_args(
            &user_dir,
            &mc_ver_str,
            &java_path_str,
            mem_max_mb,
            loader_kind,
            use_rec_on_submit,
            w.get_create_jvm_args().as_str(),
        ) {
            Ok(v) => v,
            Err(err) => {
                show_toast(&w, "JVM 參數無效", &err.to_string(), ToastSeverity::Error);
                return;
            }
        };
        let stripped_loader_version = msm_infra::loaders::strip_loader_version_label(
            w.get_create_loader_version().as_str(),
        )
        .trim()
        .to_owned();
        if !stripped_loader_version.is_empty()
            && !is_valid_loader_version_format(&stripped_loader_version)
        {
            show_toast(
                &w,
                "Invalid loader version",
                "Loader version may only contain letters, digits, '.', '-', '_', '+' and must include a digit.",
                ToastSeverity::Warning,
            );
            return;
        }
        let input = CreateServerFormInput {
            name: w.get_create_name().to_string(),
            minecraft_version: mc_ver_str,
            loader_index: loader_idx,
            loader_version: stripped_loader_version,
            memory_max_mb_text: mem_max,
            memory_min_mb_text: w.get_create_memory_min().to_string(),
            jvm_args_text: combined_jvm,
            java_path: java_path_str,
            backup_path: String::new(),
            accept_eula: w.get_create_accept_eula(),
        };
        let Some(create_reset) = BG_TASKS.create_or_import.try_acquire() else {
            show_toast(
                &w,
                "建立／匯入進行中",
                "已有伺服器正在建立或匯入中，請待完成後再試。",
                ToastSeverity::Warning,
            );
            return;
        };
        let state_done = state_create.clone();
        let weak_stage = w.as_weak();
        let stage_target = std::sync::Arc::new(std::sync::atomic::AtomicI32::new(48));
        let stage_done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let anim_timer_slot: Rc<RefCell<Option<Timer>>> = Rc::new(RefCell::new(None));
        w.set_busy_message("步驟 1/3：正在驗證 Java 並下載安裝載入器核心...".into());
        w.set_busy_progress(5);
        {
            let weak_anim = w.as_weak();
            let target_anim = stage_target.clone();
            let done_anim = stage_done.clone();
            let timer_stop = Rc::downgrade(&anim_timer_slot);
            let ticks = std::cell::Cell::new(0u32);
            let anim_timer = Timer::default();
            anim_timer.start(TimerMode::Repeated, Duration::from_millis(80), move || {
                let count = ticks.get().saturating_add(1);
                ticks.set(count);
                if count >= 3750 || done_anim.load(std::sync::atomic::Ordering::Acquire) {
                    if let Some(slot) = timer_stop.upgrade()
                        && let Some(t) = slot.borrow_mut().take()
                    {
                        t.stop();
                    }
                    return;
                }
                if let Some(win) = weak_anim.upgrade() {
                    let cur = win.get_busy_progress();
                    let tgt = target_anim.load(std::sync::atomic::Ordering::Acquire);
                    if cur >= 0 && cur < tgt {
                        let step = ((tgt - cur) / 8).max(1);
                        win.set_busy_progress((cur + step).min(tgt));
                    }
                } else if let Some(slot) = timer_stop.upgrade()
                    && let Some(t) = slot.borrow_mut().take()
                {
                    t.stop();
                }
            });
            *anim_timer_slot.borrow_mut() = Some(anim_timer);
        }
        let target_cb = stage_target;
        let done_cb = stage_done;
        let anim_hold = anim_timer_slot;
        let (boot_tx, drain_boot) =
            spawn_init_boot_pump(&w, &state_create, &monitor_create, &bg_mon_create);
        spawn_ui_task(
            &w,
            "步驟 1/3：正在驗證 Java 並下載安裝載入器核心...",
            move || {
                let _create_reset = create_reset;
                create_server_online_and_verify_with_events(
                    &root,
                    &user_dir,
                    &input,
                    |stage| {
                        let (base_pct, ceil_pct) = if stage.starts_with("步驟 3/") {
                            (82, 98)
                        } else if stage.starts_with("步驟 2/") {
                            (50, 80)
                        } else {
                            (10, 48)
                        };
                        target_cb.store(ceil_pct, std::sync::atomic::Ordering::Release);
                        let msg = stage.to_owned();
                        let weak_s = weak_stage.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = weak_s.upgrade() {
                                win.set_busy_message(msg.into());
                                let cur = win.get_busy_progress();
                                if cur < base_pct {
                                    win.set_busy_progress(base_pct);
                                }
                            }
                        });
                    },
                    move |ev| {
                        let _ = boot_tx.send(ev);
                    },
                )
            },
            move |w, res| {
                done_cb.store(true, std::sync::atomic::Ordering::Release);
                if let Some(t) = anim_hold.borrow_mut().take() {
                    t.stop();
                }
                drain_boot(&w);
                match res {
                    Ok((created, init_report)) => {
                        let created_name = created.config.name().as_str().to_owned();
                        let go_manage = init_report.verified_ready || init_report.skipped;
                        if go_manage {
                            w.set_create_name("".into());
                            w.set_create_loader_version("".into());
                            w.set_create_jvm_args("".into());
                            let user_dir_done = state_done.borrow().user_data_dir().clone();
                            refresh_create_jvm_preview(&w, &user_dir_done);
                            w.invoke_navigate_requested(NavPage::Manage.as_index());
                        }
                        refresh_server_list(&w, &state_done, Some(&created_name));
                        let (toast_title, sev) = if go_manage {
                            AppLogger::info(
                                "create",
                                format!("建立伺服器 {created_name}：{}", init_report.summary),
                            );
                            ("已建立伺服器", ToastSeverity::Success)
                        } else {
                            AppLogger::warn(
                                "create",
                                format!("建立伺服器 {created_name}：{}", init_report.summary),
                            );
                            ("已建立伺服器（初始化未就緒）", ToastSeverity::Error)
                        };
                        show_toast(
                            &w,
                            toast_title,
                            &format!("{created_name}：{}", init_report.summary),
                            sev,
                        );
                    }
                    Err(err) => {
                        AppLogger::warn_with_detail("create", "建立伺服器失敗", &err);
                        show_toast(&w, "建立伺服器失敗", &err.to_string(), ToastSeverity::Error);
                    }
                }
            },
        );
    });
}

fn register_import_submit(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;
    let monitor = ctx.monitor;
    let background_monitors = ctx.background_monitors;
    let pending_confirm = ctx.pending_confirm;

    let state_import = state.clone();
    let monitor_import = monitor.clone();
    let bg_mon_import = background_monitors.clone();
    let confirm_import = pending_confirm.clone();
    let weak_import = window.as_weak();
    window.on_import_server_submitted(move || {
        let Some(w) = weak_import.upgrade() else {
            return;
        };
        let (root, user_dir) = {
            let borrowed = state_import.borrow();
            (
                borrowed.servers_root_path(),
                borrowed.user_data_dir().clone(),
            )
        };
        let raw_source = w.get_import_source_path().to_string();
        let raw_name = w.get_import_server_name().to_string();
        let src_kind = ImportSourceKind::from_index(w.get_import_source_kind());
        let resolved_name = if raw_name.trim().is_empty() && !raw_source.trim().is_empty() {
            suggest_import_server_name(
                Path::new(raw_source.trim()),
                matches!(src_kind, ImportSourceKind::Mrpack),
            )
            .unwrap_or(raw_name)
        } else {
            raw_name
        };
        let transfer_mode = if w.get_import_transfer_mode() == 1 {
            ImportTransferMode::Move
        } else {
            ImportTransferMode::Copy
        };
        let input = ImportServerFormInput {
            source_kind: src_kind,
            source_path: raw_source.clone(),
            name: resolved_name.clone(),
            minecraft_version: w.get_import_mc_version().to_string(),
            loader_override_index: w.get_import_loader_override_index(),
            transfer_mode,
        };
        if transfer_mode == ImportTransferMode::Move {
            if w.get_confirm_visible() || confirm_import.borrow().is_some() {
                show_toast(
                    &w,
                    "請先處理目前對話框",
                    "目前仍有未關閉的確認視窗，請先完成後再執行遷移匯入。",
                    ToastSeverity::Warning,
                );
                return;
            }
            let confirm_msg = format!(
                "您選擇了「遷移模式」，匯入完成並驗證後將刪除原始來源：\n{}\n\n確定要繼續嗎？",
                raw_source.trim()
            );
            let state_c = state_import.clone();
            let monitor_c = monitor_import.clone();
            let bg_c = bg_mon_import.clone();
            let confirm_c = confirm_import.clone();
            let followup_ctx = ImportFollowupCtx {
                state: state_c,
                monitor: monitor_c,
                bg_monitors: bg_c,
                pending_confirm: confirm_c,
            };
            *confirm_import.borrow_mut() = Some(PendingConfirmAction::DeferredCallback {
                on_accept: Box::new(move |win| {
                    start_import_server_task(win, root, user_dir, input, followup_ctx);
                }),
                on_cancel: None,
            });
            show_confirm(&w, "確認遷移匯入", &confirm_msg, "確認遷移", true);
            return;
        }
        AppLogger::info(
            "import",
            format!(
                "開始匯入伺服器：kind={src_kind:?}, mode={transfer_mode:?}, name={resolved_name}"
            ),
        );
        start_import_server_task(
            &w,
            root,
            user_dir,
            input,
            ImportFollowupCtx {
                state: state_import.clone(),
                monitor: monitor_import.clone(),
                bg_monitors: bg_mon_import.clone(),
                pending_confirm: confirm_import.clone(),
            },
        );
    });
}

#[derive(Clone)]
struct ImportFollowupCtx {
    state: Rc<RefCell<AppShellState>>,
    monitor: Rc<RefCell<Option<ServerMonitorSession>>>,
    bg_monitors: Rc<RefCell<BTreeMap<String, ServerMonitorSession>>>,
    pending_confirm: Rc<RefCell<Option<PendingConfirmAction>>>,
}

fn start_import_server_task(
    w: &MainWindow,
    root: PathBuf,
    user_dir: PathBuf,
    input: ImportServerFormInput,
    ctx: ImportFollowupCtx,
) {
    let state_done = ctx.state.clone();
    let monitor_done = ctx.monitor.clone();
    let bg_mon_done = ctx.bg_monitors.clone();
    let Some(import_reset) = BG_TASKS.create_or_import.try_acquire() else {
        show_toast(
            w,
            "建立／匯入進行中",
            "已有伺服器正在建立或匯入中，請待完成後再試。",
            ToastSeverity::Warning,
        );
        return;
    };
    let weak_imp_prog = w.as_weak();
    let (boot_tx, drain_boot) = spawn_init_boot_pump(w, &state_done, &monitor_done, &bg_mon_done);
    w.set_busy_progress(5);
    let user_dir_bg = user_dir;
    spawn_ui_task(
        w,
        "正在準備匯入伺服器...",
        move || {
            let _import_reset = import_reset;
            let outcome = import_server_online_with_events(
                &root,
                &user_dir_bg,
                &input,
                |pct, msg| {
                    let msg_owned = msg.to_owned();
                    let weak_cb = weak_imp_prog.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(win) = weak_cb.upgrade() {
                            win.set_busy_progress(pct.clamp(0, 100));
                            win.set_busy_message(msg_owned.into());
                        }
                    });
                },
                move |ev| {
                    let _ = boot_tx.send(ev);
                },
            )?;
            let missing_java = msm_app::server_pages::resolve_required_java_major(
                &user_dir_bg,
                &outcome.minecraft_version,
            )
            .filter(|&req| !msm_app::server_pages::has_exact_java_runtime(&user_dir_bg, req));
            Ok::<_, msm_core::CoreError>((outcome, missing_java))
        },
        move |w, res| {
            drain_boot(&w);
            match res {
                Ok((outcome, missing_java)) => {
                    w.set_import_source_path("".into());
                    w.set_import_server_name("".into());
                    let init_failed = outcome.init_verified_ready == Some(false);
                    if !init_failed {
                        w.invoke_navigate_requested(NavPage::Manage.as_index());
                    }
                    let selected_row =
                        refresh_server_list(&w, &state_done, Some(&outcome.server_name));
                    let mut detail = if outcome.pending_mrpack_files > 0 {
                        format!(
                            "{}（{} {}，待下載資源 {} 項）",
                            outcome.server_name,
                            outcome.loader_display,
                            outcome.minecraft_version,
                            outcome.pending_mrpack_files
                        )
                    } else {
                        format!(
                            "{}（{} {}）",
                            outcome.server_name, outcome.loader_display, outcome.minecraft_version
                        )
                    };
                    if let Some(note) = &outcome.transfer_note {
                        detail.push('；');
                        detail.push_str(note);
                    }
                    if init_failed {
                        AppLogger::warn("import", &detail);
                        show_toast(&w, "匯入初始化未就緒", &detail, ToastSeverity::Error);
                    } else {
                        AppLogger::info("import", &detail);
                        show_toast(&w, "匯入完成", &detail, ToastSeverity::Success);
                    }

                    let weak_follow = w.as_weak();
                    let followup_ctx = ctx;
                    Timer::single_shot(Duration::from_millis(80), move || {
                        let Some(w) = weak_follow.upgrade() else {
                            return;
                        };
                        handle_post_import_followups(
                            &w,
                            outcome,
                            selected_row.as_ref(),
                            missing_java,
                            followup_ctx,
                        );
                    });
                }
                Err(err) => {
                    AppLogger::warn("import", format!("匯入伺服器失敗：{err}"));
                    show_toast(&w, "匯入伺服器失敗", &err.to_string(), ToastSeverity::Error);
                }
            }
        },
    );
}

fn handle_post_import_followups(
    w: &MainWindow,
    outcome: msm_app::server_pages::ImportServerOutcome,
    selected_row: Option<&msm_app::server_pages::ServerSummaryRow>,
    resolved_missing_java: Option<u32>,
    ctx: ImportFollowupCtx,
) {
    let state_follow = ctx.state.clone();
    let confirm_follow = ctx.pending_confirm.clone();
    let matched_row = selected_row.filter(|r| r.name.eq_ignore_ascii_case(&outcome.server_name));
    let mem_info = if let Some(row) = matched_row {
        Some((row.memory_max_mb, row.memory_min_mb))
    } else {
        let srv_root = state_follow.borrow().servers_root_path();
        ServerRegistryStore::new(&srv_root)
            .find_by_str(&outcome.server_name)
            .ok()
            .flatten()
            .map(|c| (c.memory_max_mb(), c.memory_min_mb()))
    };
    let missing_java = resolved_missing_java;
    let sys_total_mb = msm_win32::process_safety::query_system_total_memory_mb();
    if let Some((mem_max_mb, mem_min_mb)) = mem_info
        && sys_total_mb > 0
        && u64::from(mem_max_mb) > sys_total_mb
    {
        let suggested = msm_app::server_pages::suggested_max_memory_mb(sys_total_mb);
        if !w.get_confirm_visible() && confirm_follow.borrow().is_none() {
            let prompt = format!(
                "匯入的伺服器「{}」最大記憶體設定為 {} MB，已超過系統實體總記憶體（{} MB）。\n\n是否要立即自動調整為建議值 {} MB（若最小記憶體大於建議值將同步調降），並儲存至設定檔與啟動腳本？",
                outcome.server_name, mem_max_mb, sys_total_mb, suggested
            );
            let outcome_ok = outcome.clone();
            let ctx_ok = ctx.clone();
            let state_ok = ctx_ok.state.clone();

            let outcome_cancel = outcome.clone();
            let ctx_cancel = ctx;

            *confirm_follow.borrow_mut() = Some(PendingConfirmAction::DeferredCallback {
                on_accept: Box::new(move |win| {
                    let (srv_root, u_dir) = {
                        let b = state_ok.borrow();
                        (b.servers_root_path(), b.user_data_dir().clone())
                    };
                    let existing_cfg = ServerRegistryStore::new(&srv_root)
                        .find_by_str(&outcome_ok.server_name)
                        .ok()
                        .flatten();
                    let next_min_text = mem_min_mb
                        .map(|m| m.min(suggested).to_string())
                        .unwrap_or_default();
                    let jvm_joined = existing_cfg
                        .as_ref()
                        .map(|c| c.jvm_args().join(" "))
                        .unwrap_or_default();
                    let backup_path = existing_cfg
                        .as_ref()
                        .map(|c| c.backup_path().to_owned())
                        .unwrap_or_default();
                    let java_path = existing_cfg
                        .as_ref()
                        .map(|c| c.java_path().to_owned())
                        .unwrap_or_default();
                    let mut defer_eula = false;
                    match update_server_settings(&UpdateServerSettingsInput {
                        servers_root: &srv_root,
                        user_data_dir: &u_dir,
                        server_name: &outcome_ok.server_name,
                        memory_max_text: &suggested.to_string(),
                        memory_min_text: &next_min_text,
                        jvm_args_text: &jvm_joined,
                        backup_path: &backup_path,
                        java_path: &java_path,
                    }) {
                        Ok(_) => {
                            AppLogger::info(
                                "import",
                                format!(
                                    "已自動調整匯入伺服器記憶體：{} -> 最大 {} MB / 最小 {} MB",
                                    outcome_ok.server_name,
                                    suggested,
                                    if next_min_text.is_empty() {
                                        "未指定"
                                    } else {
                                        next_min_text.as_str()
                                    }
                                ),
                            );
                            win.invoke_navigate_requested(NavPage::Manage.as_index());
                            refresh_server_list(win, &state_ok, Some(&outcome_ok.server_name));
                            show_toast(
                                win,
                                "已自動調整記憶體",
                                &format!(
                                    "已將「{}」最大記憶體調整為 {} MB 並寫入設定檔與啟動腳本。",
                                    outcome_ok.server_name, suggested
                                ),
                                ToastSeverity::Success,
                            );
                        }
                        Err(err) => {
                            defer_eula = true;
                            AppLogger::warn_with_detail(
                                "import",
                                format!("自動調整匯入伺服器記憶體失敗：{}", outcome_ok.server_name),
                                &err,
                            );
                            win.invoke_navigate_requested(NavPage::Manage.as_index());
                            refresh_server_list(win, &state_ok, Some(&outcome_ok.server_name));
                            show_toast(
                                win,
                                "自動調整記憶體失敗",
                                &err.to_string(),
                                ToastSeverity::Error,
                            );
                        }
                    }
                    prompt_import_eula_or_java(win, outcome_ok, missing_java, defer_eula, ctx_ok);
                }),
                on_cancel: Some(Box::new(move |win| {
                    prompt_import_eula_or_java(
                        win,
                        outcome_cancel,
                        missing_java,
                        false,
                        ctx_cancel,
                    );
                })),
            });
            show_confirm(w, "記憶體設定超過系統總量", &prompt, "自動調整", false);
            return;
        }
        show_toast(
            w,
            "記憶體設定超過系統總量",
            &format!(
                "「{}」最大記憶體 {} MB 超過系統總量 {} MB，建議調整為 {} MB。",
                outcome.server_name, mem_max_mb, sys_total_mb, suggested
            ),
            ToastSeverity::Warning,
        );
    }

    prompt_import_eula_or_java(w, outcome, missing_java, false, ctx);
}

fn prompt_import_eula_or_java(
    w: &MainWindow,
    outcome: msm_app::server_pages::ImportServerOutcome,
    missing_java: Option<u32>,
    defer_eula_init: bool,
    ctx: ImportFollowupCtx,
) {
    let state_follow = ctx.state;
    let mon_follow = ctx.monitor;
    let bg_follow = ctx.bg_monitors;
    let confirm_follow = &ctx.pending_confirm;
    if outcome.is_mrpack && !msm_infra::loaders::is_eula_accepted(&outcome.server_dir) {
        show_toast(
            w,
            "尚未同意 EULA",
            "已匯入 .mrpack 模組包；為確保安全不會自動啟動，請先於管理頁面同意 Minecraft EULA 並確認設定後，再於監控頁手動啟動。",
            ToastSeverity::Info,
        );
    } else if !defer_eula_init && !msm_infra::loaders::is_eula_accepted(&outcome.server_dir) {
        if !w.get_confirm_visible() && confirm_follow.borrow().is_none() {
            let eula_prompt = format!(
                "匯入的伺服器「{}」尚未建立或同意 Minecraft EULA（eula.txt）。\n\n是否同意 Minecraft EULA 並寫入 eula=true，並立即執行初始化與結構檢查？",
                outcome.server_name
            );
            let outcome_ok = outcome.clone();
            let outcome_cancel = outcome;
            let confirm_ok = confirm_follow.clone();
            let confirm_cancel = confirm_follow.clone();
            *confirm_follow.borrow_mut() = Some(PendingConfirmAction::DeferredCallback {
                on_accept: Box::new(move |win| {
                    let eula_path = outcome_ok
                        .server_dir
                        .join(msm_domain::ServerDefaults::EULA_FILE);
                    if let Err(err) =
                        msm_infra::SafeFileSystem::write_atomic(&eula_path, b"eula=true\r\n")
                    {
                        AppLogger::warn_with_detail("import", "寫入 eula.txt 失敗", &err);
                        show_toast(
                            win,
                            "寫入 EULA 失敗",
                            &err.to_string(),
                            ToastSeverity::Warning,
                        );
                        prompt_missing_java_after_import(
                            win,
                            &outcome_ok,
                            missing_java,
                            &confirm_ok,
                        );
                        return;
                    }
                    if missing_java.is_some() {
                        prompt_missing_java_after_import(
                            win,
                            &outcome_ok,
                            missing_java,
                            &confirm_ok,
                        );
                        return;
                    }
                    let (init_root, init_user_dir) = {
                        let b = state_follow.borrow();
                        (b.servers_root_path(), b.user_data_dir().clone())
                    };
                    let init_name = outcome_ok.server_name.clone();
                    let init_name_done = outcome_ok.server_name.clone();
                    let init_dir = outcome_ok.server_dir.clone();
                    let state_init = state_follow.clone();
                    let weak_prog = win.as_weak();
                    let (init_tx, drain_init) =
                        spawn_init_boot_pump(win, &state_follow, &mon_follow, &bg_follow);
                    win.set_busy_progress(10);
                    spawn_ui_task(
                        win,
                        "正在補跑伺服器初始化與啟動驗證...",
                        move || {
                            finalize_imported_server_init_with_events(
                                &init_root,
                                &init_user_dir,
                                &init_name,
                                &init_dir,
                                |pct, msg| {
                                    let msg_owned = msg.to_owned();
                                    let weak_cb = weak_prog.clone();
                                    let _ = slint::invoke_from_event_loop(move || {
                                        if let Some(w_cb) = weak_cb.upgrade() {
                                            w_cb.set_busy_progress(pct);
                                            w_cb.set_busy_message(msg_owned.into());
                                        }
                                    });
                                },
                                move |ev| {
                                    let _ = init_tx.send(ev);
                                },
                            )
                        },
                        move |win_done, init_res| {
                            drain_init(&win_done);
                            win_done.set_busy_progress(-1);
                            match init_res {
                                Ok(report) if report.verified_ready => {
                                    win_done.invoke_navigate_requested(NavPage::Manage.as_index());
                                    refresh_server_list(
                                        &win_done,
                                        &state_init,
                                        Some(&init_name_done),
                                    );
                                    AppLogger::info("import", &report.summary);
                                    show_toast(
                                        &win_done,
                                        "初始化驗證完成",
                                        &report.summary,
                                        ToastSeverity::Success,
                                    );
                                }
                                Ok(report) => {
                                    refresh_server_list(&win_done, &state_init, None);
                                    AppLogger::warn("import", &report.summary);
                                    show_toast(
                                        &win_done,
                                        "初始化驗證失敗",
                                        &report.summary,
                                        ToastSeverity::Error,
                                    );
                                }
                                Err(err) => {
                                    refresh_server_list(&win_done, &state_init, None);
                                    AppLogger::warn_with_detail("import", "補跑初始化失敗", &err);
                                    show_toast(
                                        &win_done,
                                        "初始化驗證失敗",
                                        &err.to_string(),
                                        ToastSeverity::Error,
                                    );
                                }
                            }
                        },
                    );
                }),
                on_cancel: Some(Box::new(move |win| {
                    prompt_missing_java_after_import(
                        win,
                        &outcome_cancel,
                        missing_java,
                        &confirm_cancel,
                    );
                })),
            });
            show_confirm(
                w,
                "確認 Minecraft EULA",
                &eula_prompt,
                "同意並初始化",
                false,
            );
            return;
        }
        show_toast(
            w,
            "尚未同意 EULA",
            "請先於管理頁面同意 Minecraft EULA 後再啟動伺服器進行初始化。",
            ToastSeverity::Info,
        );
    } else if defer_eula_init && !msm_infra::loaders::is_eula_accepted(&outcome.server_dir) {
        show_toast(
            w,
            "請先儲存記憶體設定",
            "已為你帶入建議記憶體值；儲存並同意 EULA 後再啟動伺服器進行初始化。",
            ToastSeverity::Info,
        );
    }

    prompt_missing_java_after_import(w, &outcome, missing_java, confirm_follow);
}

fn prompt_missing_java_after_import(
    w: &MainWindow,
    outcome: &msm_app::server_pages::ImportServerOutcome,
    missing_java: Option<u32>,
    confirm_follow: &Rc<RefCell<Option<PendingConfirmAction>>>,
) {
    let Some(required_major) = missing_java else {
        return;
    };
    if !w.get_confirm_visible() && confirm_follow.borrow().is_none() {
        *confirm_follow.borrow_mut() =
            Some(PendingConfirmAction::OpenJavaPageForInstall { required_major });
        show_confirm(
            w,
            &format!("缺少 Java {required_major}"),
            &format!(
                "匯入的伺服器「{}」（MC {}）需要 Java {required_major}，目前本機未安裝。是否前往「Java 管理」頁面安裝？",
                outcome.server_name, outcome.minecraft_version
            ),
            "前往 Java 管理",
            false,
        );
    } else {
        show_toast(
            w,
            &format!("缺少 Java {required_major}"),
            &format!(
                "匯入的伺服器「{}」（MC {}）需要 Java {required_major}，請至「Java 管理」安裝。",
                outcome.server_name, outcome.minecraft_version
            ),
            ToastSeverity::Warning,
        );
    }
}
