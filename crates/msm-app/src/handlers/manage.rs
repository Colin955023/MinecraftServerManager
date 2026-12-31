use crate::*;

pub(crate) fn register(ctx: &super::AppContext<'_>) {
    register_upgrade_callbacks(ctx);
    register_backup_callbacks(ctx);
    register_server_list_and_lifecycle(ctx);
    register_server_settings_callbacks(ctx);
    register_properties_callbacks(ctx);
}

fn register_upgrade_callbacks(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;
    let pending_confirm = ctx.pending_confirm;

    {
        let state_ul = state.clone();
        let weak_ul = window.as_weak();
        window.on_upgrade_load_versions_requested(move || {
            let Some(w) = weak_ul.upgrade() else {
                return;
            };
            let selected = w.get_selected_server_name().to_string();
            let root = state_ul.borrow().servers_root_path();
            let Ok(Some(cfg)) = ServerRegistryStore::new(&root).find_by_str(&selected) else {
                return;
            };
            let Some(loader_idx) = msm_app::server_pages::CREATABLE_LOADERS
                .iter()
                .position(|&l| l == cfg.loader_type())
                .map(|i| i as i32)
            else {
                show_toast(
                    &w,
                    "不支援升級",
                    "此載入器目前不支援一鍵線上升級",
                    ToastSeverity::Warning,
                );
                return;
            };
            let current_mc = cfg.minecraft_version().as_str().to_owned();
            let user_dir = state_ul.borrow().user_data_dir().clone();
            spawn_ui_task(
                &w,
                "正在載入可升級版本清單...",
                move || {
                    let all_mc = fetch_mc_versions_for_loader_cached(&user_dir, loader_idx, false)?;
                    let cur_ver = msm_domain::FlexVersion::new(&current_mc);
                    let mc_list: Vec<String> = all_mc
                        .into_iter()
                        .filter(|cand| msm_domain::FlexVersion::new(cand) >= cur_ver)
                        .collect();
                    let picked = mc_list.first().cloned().unwrap_or_default();
                    let (lv, lv_err) = if picked.is_empty() {
                        (Vec::new(), None)
                    } else {
                        match fetch_loader_versions_for_mc_cached(
                            &user_dir, loader_idx, &picked, false,
                        ) {
                            Ok(list) => (list, None),
                            Err(err) => (Vec::new(), Some(err.to_string())),
                        }
                    };
                    Ok::<_, msm_core::CoreError>((mc_list, picked, lv, lv_err))
                },
                |w, res| match res {
                    Ok((mc_list, picked, lv, lv_err)) => {
                        let mc_m: Vec<SharedString> = mc_list.into_iter().map(Into::into).collect();
                        let lv_m: Vec<SharedString> = lv.iter().cloned().map(Into::into).collect();
                        w.set_upgrade_mc_versions(to_model(mc_m));
                        w.set_upgrade_target_mc(picked.into());
                        w.set_upgrade_loader_versions(to_model(lv_m));
                        w.set_upgrade_target_loader_ver(
                            lv.first().cloned().unwrap_or_default().into(),
                        );
                        if let Some(err_msg) = lv_err {
                            show_toast(
                                &w,
                                "載入升級載入器版本失敗",
                                &err_msg,
                                ToastSeverity::Warning,
                            );
                        }
                    }
                    Err(err) => {
                        AppLogger::warn("upgrade", format!("載入升級版本清單失敗：{err}"));
                        show_toast(&w, "載入版本失敗", &err.to_string(), ToastSeverity::Warning);
                    }
                },
            );
        });
    }
    {
        let state_um = state.clone();
        let weak_um = window.as_weak();
        window.on_upgrade_mc_changed(move |mc_ver| {
            let Some(w) = weak_um.upgrade() else {
                return;
            };
            let selected = w.get_selected_server_name().to_string();
            let root = state_um.borrow().servers_root_path();
            let Ok(Some(cfg)) = ServerRegistryStore::new(&root).find_by_str(&selected) else {
                return;
            };
            let Some(loader_idx) = msm_app::server_pages::CREATABLE_LOADERS
                .iter()
                .position(|&l| l == cfg.loader_type())
                .map(|i| i as i32)
            else {
                return;
            };
            let user_dir = state_um.borrow().user_data_dir().clone();
            let mc = mc_ver.to_string();
            spawn_ui_task(
                &w,
                "正在取得目標載入器版本...",
                move || fetch_loader_versions_for_mc_cached(&user_dir, loader_idx, &mc, false),
                |w, res| match res {
                    Ok(lv) => {
                        w.set_upgrade_loader_versions(to_string_model(&lv));
                        w.set_upgrade_target_loader_ver(
                            lv.first().cloned().unwrap_or_default().into(),
                        );
                    }
                    Err(err) => {
                        show_toast(
                            &w,
                            "載入目標載入器版本失敗",
                            &err.to_string(),
                            ToastSeverity::Warning,
                        );
                    }
                },
            );
        });
    }
    {
        let state_ux = state.clone();
        let confirm_ux = pending_confirm.clone();
        let weak_ux = window.as_weak();
        window.on_execute_upgrade_requested(move |target_mc, target_lv| {
            let Some(w) = weak_ux.upgrade() else {
                return;
            };
            let selected = w.get_selected_server_name().to_string();
            let (root, user_dir, retention) = {
                let b = state_ux.borrow();
                (
                    b.servers_root_path(),
                    b.user_data_dir().clone(),
                    b.settings().backup_retention_count,
                )
            };
            let mc_s = target_mc.to_string();
            let lv_s =
                msm_infra::loaders::strip_loader_version_label(target_lv.as_str()).to_owned();
            let current_mc_opt = ServerRegistryStore::new(&root)
                .find_by_str(&selected)
                .ok()
                .flatten()
                .map(|s| s.minecraft_version().as_str().to_owned());
            if let Some(cur_mc) = current_mc_opt
                && msm_domain::FlexVersion::new(&mc_s) < msm_domain::FlexVersion::new(&cur_mc)
            {
                show_toast(
                    &w,
                    "不允許降級核心",
                    &format!("目標版本 {mc_s} 低於目前版本 {cur_mc}，核心升級僅支援往上升級。"),
                    ToastSeverity::Warning,
                );
                return;
            }
            let state_done = state_ux.clone();
            let confirm_done = confirm_ux.clone();
            w.set_busy_progress(20);
            spawn_ui_task(
                &w,
                &format!("正在安全升級 {selected} 至 {mc_s}..."),
                move || upgrade_server_core(&root, &user_dir, &selected, &mc_s, &lv_s, retention),
                move |w, res| match res {
                    Ok(outcome) => {
                        let srv = outcome.updated_config.name().as_str().to_owned();
                        let mc_ver = outcome.updated_config.minecraft_version().as_str().to_owned();
                        let loader_ver = outcome.updated_config.loader_version().to_owned();
                        let supports_mods = outcome.updated_config.loader_type().descriptor().supports_creation;
                        refresh_server_list(&w, &state_done, Some(&srv));
                        AppLogger::info("upgrade", format!("{srv} 升級完成"));
                        show_toast(
                            &w,
                            "核心升級完成",
                            &format!("{srv} 已升級至 {mc_ver} {loader_ver}"),
                            ToastSeverity::Success,
                        );
                        if supports_mods {
                            let term = outcome.updated_config.loader_type().content_term();
                            if !w.get_confirm_visible() && confirm_done.borrow().is_none() {
                                let prompt = format!(
                                    "核心已升級至 {mc_ver} {loader_ver}。\n\n是否立即前往「模組與外掛管理」檢查{term}更新？"
                                );
                                *confirm_done.borrow_mut() = Some(
                                    PendingConfirmAction::OpenModsCheckUpdatesAfterUpgrade {
                                        server_name: srv,
                                    },
                                );
                                show_confirm(
                                    &w,
                                    &format!("檢查{term}更新"),
                                    &prompt,
                                    "前往檢查",
                                    false,
                                );
                            }
                        }
                    }
                    Err(err) => {
                        AppLogger::error_with_detail("upgrade", "核心升級失敗", &err);
                        show_toast(&w, "核心升級失敗", &err.to_string(), ToastSeverity::Error);
                    }
                },
            );
        });
    }
}

fn register_backup_callbacks(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;
    let monitor = ctx.monitor;
    let background_monitors = ctx.background_monitors;
    let pending_confirm = ctx.pending_confirm;

    {
        let state_bi = state.clone();
        let weak_bi = window.as_weak();
        window.on_backup_interval_changed(move |idx| {
            let Some(w) = weak_bi.upgrade() else {
                return;
            };
            let hours: u32 = match idx {
                1 => 1,
                2 => 3,
                3 => 6,
                4 => 12,
                5 => 24,
                _ => 0,
            };
            let selected = w.get_selected_server_name().to_string();
            let root = state_bi.borrow().servers_root_path();
            let store = ServerRegistryStore::new(&root);
            if let Ok(Some(cfg)) = store.find_by_str(&selected) {
                let updated = match cfg.with_backup_interval_hours(hours) {
                    Ok(u) => u,
                    Err(err) => {
                        show_toast(&w, "儲存排程失敗", &err.to_string(), ToastSeverity::Error);
                        return;
                    }
                };
                if let Err(err) = store.set(&updated) {
                    AppLogger::warn("backup", format!("儲存排程備份間隔失敗：{err}"));
                    show_toast(&w, "儲存排程失敗", &err.to_string(), ToastSeverity::Error);
                } else {
                    let status_text = format_backup_schedule_status(hours);
                    w.set_manage_backup_schedule_status(status_text.clone().into());
                    AppLogger::info("backup", format!("伺服器 {selected} {status_text}"));
                    show_toast(&w, "排程備份已更新", &status_text, ToastSeverity::Info);
                }
            }
        });
    }

    {
        let state_bak = state.clone();
        let monitor_bak = monitor.clone();
        let bg_mon_bak = background_monitors.clone();
        let weak_bak = window.as_weak();
        window.on_create_backup_requested(move || {
            let Some(w) = weak_bak.upgrade() else {
                return;
            };
            let selected = w.get_selected_server_name().to_string();
            let (root, user_dir, retention) = {
                let borrowed = state_bak.borrow();
                (
                    borrowed.servers_root_path(),
                    borrowed.user_data_dir().clone(),
                    borrowed.settings().backup_retention_count,
                )
            };
            let existing_backup_path = ServerRegistryStore::new(&root)
                .find_by_str(&selected)
                .ok()
                .flatten()
                .map(|c| c.backup_path().trim().to_owned())
                .unwrap_or_default();
            if existing_backup_path.is_empty() {
                let hwnd = window_hwnd(&w).unwrap_or(0);
                let Some(picked) =
                    pick_folder(hwnd, "選擇外部備份目錄（不可位於伺服器或程式資料目錄內）")
                else {
                    return;
                };
                let picked_str = picked.to_string_lossy().into_owned();
                match save_server_backup_path(&root, &user_dir, &selected, &picked_str) {
                    Ok(valid_dir) => {
                        w.set_edit_backup_path(valid_dir.to_string_lossy().into_owned().into());
                    }
                    Err(err) => {
                        show_toast(&w, "備份路徑無效", &err.to_string(), ToastSeverity::Error);
                        return;
                    }
                }
            }
            let backup_note = {
                let raw = w.get_manage_backup_note().to_string();
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_owned())
                }
            };
            let is_live = is_server_running_in_monitors(&monitor_bak, &bg_mon_bak, &selected);
            if is_live {
                let is_ready = monitor_bak.borrow().as_ref().is_some_and(|s| {
                    s.server_name().eq_ignore_ascii_case(&selected)
                        && s.is_running()
                        && s.is_ready()
                }) || bg_mon_bak
                    .borrow()
                    .get(&selected.to_ascii_lowercase())
                    .is_some_and(|s| s.is_running() && s.is_ready());
                if !is_ready {
                    show_toast(
                        &w,
                        "即時熱備份前置存檔失敗",
                        &format!("伺服器「{selected}」尚在啟動中，請待就緒後再備份"),
                        ToastSeverity::Warning,
                    );
                    return;
                }
                let selected_key = selected.to_ascii_lowercase();
                let already_pending =
                    ACTIVE_LIVE_BACKUPS.with(|slot| slot.borrow().contains(&selected_key))
                        || PENDING_LIVE_BACKUPS.with(|slot| {
                            slot.borrow()
                                .iter()
                                .any(|p| p.server_name.eq_ignore_ascii_case(&selected))
                        });
                if already_pending {
                    show_toast(
                        &w,
                        "備份進行中",
                        &format!("伺服器「{selected}」正在進行即時熱備份，請等待完成"),
                        ToastSeverity::Info,
                    );
                    return;
                }
                let (job, init_cmds) =
                    PendingLiveBackup::new(selected.clone(), root, user_dir, retention, None);
                let job = job.with_note(backup_note);
                if !crate::handlers::monitor::send_live_backup_init_cmds(
                    &monitor_bak,
                    &bg_mon_bak,
                    &job.user_dir,
                    &selected,
                    &init_cmds,
                    "即時熱備份",
                ) {
                    show_toast(
                        &w,
                        "即時熱備份失敗",
                        &format!(
                            "無法送出存檔指令至執行中的「{selected}」，請確認伺服器仍在執行後重試（若已送出 `save-off` 會嘗試自動補送 `save-on`）。"
                        ),
                        ToastSeverity::Error,
                    );
                    return;
                }
                w.set_manage_backup_note("".into());
                w.set_busy_message(
                    format!("正在等待 {selected} 完成世界存檔以建立即時熱備份...").into(),
                );
                ACTIVE_LIVE_BACKUPS.with(|slot| {
                    slot.borrow_mut().insert(selected_key);
                });
                PENDING_LIVE_BACKUPS.with(|slot| {
                    slot.borrow_mut().push(job);
                });
                return;
            }
            let busy = format!("正在建立 {selected} 備份...");
            let state_done = state_bak.clone();
            spawn_ui_task(
                &w,
                &busy,
                move || {
                    create_backup_with_note(
                        &root,
                        &user_dir,
                        &selected,
                        retention,
                        msm_core::BackupMode::Offline,
                        backup_note.as_deref(),
                    )
                    .map(|r| (selected, r))
                },
                move |w, res| match res {
                    Ok((srv, result)) => {
                        w.set_manage_backup_note("".into());
                        let (cur_root, cur_user) = {
                            let b = state_done.borrow();
                            (b.servers_root_path(), b.user_data_dir().clone())
                        };
                        refresh_backups_for(&w, &cur_root, &cur_user, &srv);
                        AppLogger::info(
                            "backup",
                            format!(
                                "建立離線備份完成：{}（{} 檔）",
                                result.file_name, result.summary.entry_count
                            ),
                        );
                        show_toast(
                            &w,
                            "備份完成",
                            &format!(
                                "{}（共 {} 個檔案）",
                                result.file_name, result.summary.entry_count
                            ),
                            ToastSeverity::Success,
                        );
                    }
                    Err(err) => {
                        AppLogger::warn("backup", format!("建立備份失敗：{err}"));
                        show_toast(&w, "建立備份失敗", &err.to_string(), ToastSeverity::Error);
                    }
                },
            );
        });
    }

    {
        let state_cfg = state.clone();
        let weak_cfg = window.as_weak();
        window.on_create_config_backup_requested(move || {
            let Some(w) = weak_cfg.upgrade() else {
                return;
            };
            let selected = w.get_selected_server_name().to_string();
            let (root, user_dir) = {
                let borrowed = state_cfg.borrow();
                (
                    borrowed.servers_root_path(),
                    borrowed.user_data_dir().clone(),
                )
            };
            let existing_backup_path = ServerRegistryStore::new(&root)
                .find_by_str(&selected)
                .ok()
                .flatten()
                .map(|c| c.backup_path().trim().to_owned())
                .unwrap_or_default();
            if existing_backup_path.is_empty() {
                let hwnd = window_hwnd(&w).unwrap_or(0);
                let Some(picked) =
                    pick_folder(hwnd, "選擇外部備份目錄（不可位於伺服器或程式資料目錄內）")
                else {
                    return;
                };
                let picked_str = picked.to_string_lossy().into_owned();
                match save_server_backup_path(&root, &user_dir, &selected, &picked_str) {
                    Ok(valid_dir) => {
                        w.set_edit_backup_path(valid_dir.to_string_lossy().into_owned().into());
                    }
                    Err(err) => {
                        show_toast(&w, "備份路徑無效", &err.to_string(), ToastSeverity::Error);
                        return;
                    }
                }
            }
            let backup_note = {
                let raw = w.get_manage_backup_note().to_string();
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_owned())
                }
            };
            let busy = format!("正在建立 {selected} 設定備份...");
            let state_done = state_cfg.clone();
            spawn_ui_task(
                &w,
                &busy,
                move || {
                    create_config_backup_with_note(
                        &root,
                        &user_dir,
                        &selected,
                        backup_note.as_deref(),
                    )
                    .map(|r| (selected, r))
                },
                move |w, res| match res {
                    Ok((srv, result)) => {
                        w.set_manage_backup_note("".into());
                        let (cur_root, cur_user) = {
                            let b = state_done.borrow();
                            (b.servers_root_path(), b.user_data_dir().clone())
                        };
                        refresh_backups_for(&w, &cur_root, &cur_user, &srv);
                        AppLogger::info(
                            "backup",
                            format!(
                                "建立伺服器設定備份完成：{}（{} 檔）",
                                result.file_name, result.summary.entry_count
                            ),
                        );
                        show_toast(
                            &w,
                            "設定備份完成",
                            &format!(
                                "{}（共 {} 個設定檔）",
                                result.file_name, result.summary.entry_count
                            ),
                            ToastSeverity::Success,
                        );
                    }
                    Err(err) => {
                        AppLogger::warn("backup", format!("建立設定備份失敗：{err}"));
                        show_toast(
                            &w,
                            "建立設定備份失敗",
                            &err.to_string(),
                            ToastSeverity::Error,
                        );
                    }
                },
            );
        });
    }

    {
        let monitor_rst = monitor.clone();
        let bg_mon_rst = background_monitors.clone();
        let confirm_rst = pending_confirm.clone();
        let weak_rst = window.as_weak();
        window.on_restore_backup_requested(move |file_name| {
            let Some(w) = weak_rst.upgrade() else {
                return;
            };
            let selected = w.get_selected_server_name().to_string();
            let running = monitor_rst
                .borrow()
                .as_ref()
                .is_some_and(|s| s.server_name().eq_ignore_ascii_case(&selected) && s.is_running())
                || bg_mon_rst
                    .borrow()
                    .get(&selected.to_ascii_lowercase())
                    .is_some_and(ServerMonitorSession::is_running);
            if running {
                show_toast(
                    &w,
                    "無法還原備份",
                    "伺服器正在執行中，請先安全停服再執行還原。",
                    ToastSeverity::Warning,
                );
                return;
            }
            let file_str = file_name.to_string();
            *confirm_rst.borrow_mut() = Some(PendingConfirmAction::RestoreBackup {
                server_name: selected.clone(),
                file_name: file_str.clone(),
            });
            show_confirm(
                &w,
                "確認還原備份",
                &format!(
                    "確定要將「{selected}」還原至備份「{file_str}」嗎？（會保留現場 logs 與 crash-reports）"
                ),
                "確認還原",
                true,
            );
        });
    }

    {
        let confirm_dbk = pending_confirm.clone();
        let weak_dbk = window.as_weak();
        window.on_delete_backup_requested(move |file_name| {
            let Some(w) = weak_dbk.upgrade() else {
                return;
            };
            let selected = w.get_selected_server_name().to_string();
            let file_str = file_name.to_string();
            *confirm_dbk.borrow_mut() = Some(PendingConfirmAction::DeleteBackup {
                server_name: selected.clone(),
                file_name: file_str.clone(),
            });
            show_confirm(
                &w,
                "確認刪除備份",
                &format!("確定要永久刪除「{selected}」的備份檔「{file_str}」嗎？"),
                "刪除備份",
                true,
            );
        });
    }
}

fn register_server_list_and_lifecycle(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;
    let monitor = ctx.monitor;
    let background_monitors = ctx.background_monitors;
    let pending_confirm = ctx.pending_confirm;

    {
        let state_refresh = state.clone();
        let weak_refresh = window.as_weak();
        window.on_refresh_servers_requested(move || {
            if let Some(w) = weak_refresh.upgrade() {
                refresh_server_list(&w, &state_refresh, None);
            }
        });
    }

    {
        let state_reloc = state.clone();
        let monitor_reloc = monitor.clone();
        let bg_mon_reloc = background_monitors.clone();
        let weak_reloc = window.as_weak();
        window.on_relocate_root_requested(move |raw_new_root| {
            let Some(w) = weak_reloc.upgrade() else {
                return;
            };
            let any_running = monitor_reloc
                .borrow()
                .as_ref()
                .is_some_and(ServerMonitorSession::is_running)
                || bg_mon_reloc
                    .borrow()
                    .values()
                    .any(ServerMonitorSession::is_running);
            if any_running {
                show_toast(
                    &w,
                    "無法遷移根目錄",
                    "尚有伺服器正在執行中，請先安全停服後再遷移。",
                    ToastSeverity::Warning,
                );
                return;
            }
            let new_trimmed = raw_new_root.trim();
            if new_trimmed.is_empty() {
                show_toast(
                    &w,
                    "請輸入路徑",
                    "請填寫新的伺服器根目錄完整路徑。",
                    ToastSeverity::Warning,
                );
                return;
            }
            let (user_dir, old_root) = {
                let borrowed = state_reloc.borrow();
                (
                    borrowed.user_data_dir().clone(),
                    borrowed.servers_root_path(),
                )
            };
            let new_root_buf = PathBuf::from(new_trimmed);
            let state_done = state_reloc.clone();
            spawn_ui_task(
                &w,
                "正在遷移伺服器根目錄...",
                move || relocate_servers_root(&user_dir, &old_root, &new_root_buf),
                move |w, res| match res {
                    Ok(moved) => {
                        let reload_err = state_done.borrow_mut().reload_settings().err();
                        let new_root_str = state_done
                            .borrow()
                            .servers_root_path()
                            .display()
                            .to_string();
                        w.set_servers_root_label(new_root_str.clone().into());
                        w.set_new_root_input("".into());
                        refresh_server_list(&w, &state_done, None);
                        if let Some(err) = reload_err {
                            AppLogger::warn("relocate", format!("遷移後重載設定失敗：{err}"));
                            show_toast(
                                &w,
                                "遷移完成但重載設定失敗",
                                &format!(
                                    "已遷移 {moved} 台伺服器，但重新載入設定檔失敗：{err}。請重新啟動程式確認路徑。"
                                ),
                                ToastSeverity::Warning,
                            );
                        } else {
                            AppLogger::info(
                                "relocate",
                                format!("已遷移 {moved} 台伺服器至 {new_root_str}"),
                            );
                            show_toast(
                                &w,
                                "根目錄遷移完成",
                                &format!("已遷移 {moved} 台伺服器至 {new_root_str}"),
                                ToastSeverity::Success,
                            );
                        }
                    }
                    Err(err) => {
                        AppLogger::warn("relocate", format!("根目錄遷移失敗：{err}"));
                        show_toast(&w, "根目錄遷移失敗", &err.to_string(), ToastSeverity::Error);
                    }
                },
            );
        });
    }

    {
        let state_sel = state.clone();
        let weak_sel = window.as_weak();
        window.on_select_server_requested(move |name| {
            if let Some(w) = weak_sel.upgrade() {
                let current = w.get_selected_server_name();
                if current.as_str().eq_ignore_ascii_case(name.as_str()) {
                    return;
                }
                refresh_server_list(&w, &state_sel, Some(name.as_str()));
            }
        });
    }

    {
        let weak_srv_dir = window.as_weak();
        window.on_open_server_dir_requested(move |path_str| {
            if let Some(w) = weak_srv_dir.upgrade() {
                open_dir_with_toast(&w, Path::new(path_str.as_str()));
            }
        });
    }

    {
        let monitor_del = monitor.clone();
        let bg_mon_del = background_monitors.clone();
        let confirm_del = pending_confirm.clone();
        let weak_del = window.as_weak();
        window.on_delete_server_requested(move |name, delete_files| {
            let Some(w) = weak_del.upgrade() else {
                return;
            };
            let running = monitor_del.borrow().as_ref().is_some_and(|s| {
                s.server_name().eq_ignore_ascii_case(name.as_str()) && s.is_running()
            }) || bg_mon_del
                .borrow()
                .get(&name.as_str().to_ascii_lowercase())
                .is_some_and(ServerMonitorSession::is_running);
            if running {
                show_toast(
                    &w,
                    "無法刪除伺服器",
                    "伺服器正在執行中，請先安全停服再刪除。",
                    ToastSeverity::Warning,
                );
                return;
            }
            let msg = if delete_files {
                format!("確定要移除「{name}」並永久刪除其伺服器資料夾嗎？此動作無法復原。")
            } else {
                format!("確定要從清單移除「{name}」嗎？（伺服器資料夾仍會保留）")
            };
            *confirm_del.borrow_mut() = Some(PendingConfirmAction::DeleteServer {
                name: name.to_string(),
                delete_files,
            });
            show_confirm(&w, "刪除伺服器確認", &msg, "確認刪除", true);
        });
    }

    {
        let state_mon = state.clone();
        let monitor_open = monitor.clone();
        let bg_mon_open = background_monitors.clone();
        let weak_mon = window.as_weak();
        window.on_open_monitor_requested(move |name| {
            let Some(w) = weak_mon.upgrade() else {
                return;
            };
            let root = {
                let borrowed = state_mon.borrow();
                borrowed.servers_root_path()
            };
            let current_page = state_mon.borrow().active_page();
            if current_page != NavPage::Monitor {
                w.invoke_navigate_requested(NavPage::Monitor.as_index());
            }
            let target_dir = ServerRegistryStore::new(&root)
                .find_by_str(name.as_str())
                .ok()
                .flatten()
                .map(|cfg| PathBuf::from(cfg.path()))
                .unwrap_or_else(|| root.join(name.as_str()));

            let key_lower = name.as_str().to_ascii_lowercase();
            let needs_switch = monitor_open
                .borrow()
                .as_ref()
                .is_none_or(|s| !s.server_name().eq_ignore_ascii_case(name.as_str()));
            if needs_switch {
                if let Some(prev) = monitor_open.borrow_mut().take()
                    && prev.is_running()
                {
                    bg_mon_open
                        .borrow_mut()
                        .insert(prev.server_name().to_ascii_lowercase(), prev);
                }
                let (next_session, pending_log_dir) =
                    if let Some(restored) = bg_mon_open.borrow_mut().remove(&key_lower) {
                        (restored, None)
                    } else {
                        let log_dir = target_dir.clone();
                        (
                            ServerMonitorSession::new(name.to_string(), target_dir),
                            Some(log_dir),
                        )
                    };
                *monitor_open.borrow_mut() = Some(next_session);
                sync_monitor_ui(&w, &monitor_open, true);
                if let Some(log_dir) = pending_log_dir {
                    let srv_expected = name.to_string();
                    let mon_log = monitor_open.clone();
                    spawn_ui_task(
                        &w,
                        "正在讀取最新日誌...",
                        move || ServerMonitorSession::read_latest_log_lines(&log_dir),
                        move |win, res| match res {
                            Ok(lines) if !lines.is_empty() => {
                                let applied = {
                                    let mut guard = mon_log.borrow_mut();
                                    if let Some(session) = guard.as_mut()
                                        && session.server_name().eq_ignore_ascii_case(&srv_expected)
                                        && !session.is_running()
                                        && session.displayed_rows().is_empty()
                                    {
                                        session.push_display_lines(&lines);
                                        true
                                    } else {
                                        false
                                    }
                                };
                                if applied {
                                    sync_monitor_ui(&win, &mon_log, false);
                                }
                            }
                            Ok(_) => {}
                            Err(err) => {
                                show_toast(
                                    &win,
                                    "讀取最新日誌失敗",
                                    &err.to_string(),
                                    ToastSeverity::Warning,
                                );
                            }
                        },
                    );
                }
            } else {
                sync_monitor_ui(&w, &monitor_open, true);
            }
            if let Some(dir) = monitor_open
                .borrow()
                .as_ref()
                .map(|s| s.server_dir().to_path_buf())
            {
                trigger_monitor_network_probe(&w, &dir);
            }
        });
    }

    {
        let state_scan = state.clone();
        let weak_scan = window.as_weak();
        window.on_scan_servers_requested(move || {
            let Some(w) = weak_scan.upgrade() else {
                return;
            };
            let root = state_scan.borrow().servers_root_path();
            let state_done = state_scan.clone();
            spawn_ui_task(
                &w,
                "正在重新偵測伺服器存放區...",
                move || scan_servers_directory(&root),
                move |w, res| match res {
                    Ok(report) => {
                        let newly_first = report.newly_added.first().cloned();
                        refresh_server_list(&w, &state_done, newly_first.as_deref());
                        let mut msg = format!(
                            "已管理 {} 個，新增 {} 個，跳過 {} 個",
                            report.already_managed,
                            report.newly_added.len(),
                            report.skipped.len()
                        );
                        if !report.newly_added.is_empty() {
                            msg.push_str(&format!("（新增：{}）", report.newly_added.join("、")));
                        }
                        show_toast(&w, "伺服器存放區重新偵測完成", &msg, ToastSeverity::Success);
                    }
                    Err(err) => {
                        show_toast(&w, "重新偵測失敗", &err.to_string(), ToastSeverity::Error);
                    }
                },
            );
        });
    }

    {
        let state_rd = state.clone();
        let weak_rd = window.as_weak();
        window.on_redetect_server_requested(move |name| {
            let Some(w) = weak_rd.upgrade() else {
                return;
            };
            let root = state_rd.borrow().servers_root_path();
            let name_owned = name.to_string();
            let state_done = state_rd.clone();
            spawn_ui_task(
                &w,
                &format!("正在重新偵測伺服器「{name_owned}」..."),
                move || redetect_single_server(&root, &name_owned),
                move |w, res| match res {
                    Ok(updated) => {
                        refresh_server_list(&w, &state_done, Some(updated.name().as_str()));
                        show_toast(
                            &w,
                            "重新偵測完成",
                            &format!(
                                "{}：{} / MC {}",
                                updated.name().as_str(),
                                updated.loader_type().descriptor().display_name,
                                updated.minecraft_version().as_str()
                            ),
                            ToastSeverity::Success,
                        );
                    }
                    Err(err) => {
                        show_toast(&w, "重新偵測失敗", &err.to_string(), ToastSeverity::Error);
                    }
                },
            );
        });
    }
}

fn register_server_settings_callbacks(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;

    {
        let state_mj = state.clone();
        let weak_mj = window.as_weak();
        window.on_manage_auto_detect_java_requested(move || {
            let Some(w) = weak_mj.upgrade() else {
                return;
            };
            let selected = w.get_selected_server_name().to_string();
            let (root, user_dir) = {
                let b = state_mj.borrow();
                (b.servers_root_path(), b.user_data_dir().clone())
            };
            let mc_ver = ServerRegistryStore::new(&root)
                .find_by_str(&selected)
                .ok()
                .flatten()
                .map(|c| c.minecraft_version().as_str().to_owned())
                .unwrap_or_default();
            spawn_ui_task(
                &w,
                "正在偵測相容 Java...",
                move || auto_detect_java_for_mc(&user_dir, &mc_ver),
                move |w, res| match res {
                    Ok((java_path, _hint)) => {
                        w.set_edit_java_path(java_path.into());
                    }
                    Err(err) => {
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
        let state_save = state.clone();
        let weak_save = window.as_weak();
        window.on_save_server_settings_requested(move || {
            let Some(w) = weak_save.upgrade() else {
                return;
            };
            let selected = w.get_selected_server_name().to_string();
            let (root, user_dir) = {
                let borrowed = state_save.borrow();
                (
                    borrowed.servers_root_path(),
                    borrowed.user_data_dir().clone(),
                )
            };
            let (mc_ver, loader_kind) = ServerRegistryStore::new(&root)
                .find_by_str(&selected)
                .ok()
                .flatten()
                .map(|c| (c.minecraft_version().as_str().to_owned(), c.loader_type()))
                .unwrap_or_else(|| (String::new(), LoaderKind::Paper));
            let mem_max_str = w.get_edit_memory_max().to_string();
            let mem_max_mb = mem_max_str.trim().parse::<u32>().unwrap_or(4096);
            let combined_jvm = match combine_recommended_and_custom_jvm_args(
                &user_dir,
                &mc_ver,
                w.get_edit_java_path().as_str(),
                mem_max_mb,
                loader_kind,
                false,
                w.get_edit_jvm_args().as_str(),
            ) {
                Ok(v) => v,
                Err(err) => {
                    show_toast(&w, "JVM 參數無效", &err.to_string(), ToastSeverity::Error);
                    return;
                }
            };
            match update_server_settings(&UpdateServerSettingsInput {
                servers_root: &root,
                user_data_dir: &user_dir,
                server_name: &selected,
                memory_max_text: &mem_max_str,
                memory_min_text: w.get_edit_memory_min().as_str(),
                jvm_args_text: &combined_jvm,
                backup_path: w.get_edit_backup_path().as_str(),
                java_path: w.get_edit_java_path().as_str(),
            }) {
                Ok(_) => {
                    refresh_server_list(&w, &state_save, Some(&selected));
                }
                Err(err) => {
                    show_toast(&w, "儲存設定失敗", &err.to_string(), ToastSeverity::Error);
                }
            }
        });
    }

    {
        let state_rb = state.clone();
        let weak_rb = window.as_weak();
        window.on_rebuild_start_script_requested(move || {
            let Some(w) = weak_rb.upgrade() else {
                return;
            };
            let selected = w.get_selected_server_name().to_string();
            if selected.trim().is_empty() {
                return;
            }
            let (root, user_dir) = {
                let borrowed = state_rb.borrow();
                (
                    borrowed.servers_root_path(),
                    borrowed.user_data_dir().clone(),
                )
            };
            match msm_app::server_pages::rebuild_server_start_scripts(&root, &user_dir, &selected) {
                Ok(target) => {
                    AppLogger::info(
                        "server",
                        format!("已重建伺服器啟動腳本：{selected}（目標：{target}）"),
                    );
                    refresh_server_list(&w, &state_rb, Some(&selected));
                    show_toast(
                        &w,
                        "已重建啟動腳本",
                        &format!(
                            "已依目前設定重建「{selected}」的 start_server.bat（目標：{target}）"
                        ),
                        ToastSeverity::Success,
                    );
                }
                Err(err) => {
                    AppLogger::warn_with_detail(
                        "server",
                        format!("重建啟動腳本失敗：{selected}"),
                        &err,
                    );
                    show_toast(
                        &w,
                        "重建啟動腳本失敗",
                        &err.to_string(),
                        ToastSeverity::Error,
                    );
                }
            }
        });
    }

    {
        let state_eula = state.clone();
        let weak_eula = window.as_weak();
        window.on_toggle_eula_requested(move |accepted| {
            let Some(w) = weak_eula.upgrade() else {
                return;
            };
            let selected = w.get_selected_server_name().to_string();
            if selected.trim().is_empty() {
                w.set_edit_eula_accepted(false);
                return;
            }
            let root = state_eula.borrow().servers_root_path();
            match msm_app::server_pages::set_server_eula_accepted(&root, &selected, accepted) {
                Ok(()) => {
                    AppLogger::info(
                        "server",
                        format!("已更新伺服器 EULA 狀態：{selected} -> eula={accepted}"),
                    );
                    refresh_server_list(&w, &state_eula, Some(&selected));
                    if accepted {
                        show_toast(
                            &w,
                            "已同意 EULA",
                            &format!("已將「{selected}」的 eula.txt 更新為 eula=true"),
                            ToastSeverity::Success,
                        );
                    } else {
                        show_toast(
                            &w,
                            "已取消同意 EULA",
                            &format!("已將「{selected}」的 eula.txt 更新為 eula=false（下次啟動前需重新同意）"),
                            ToastSeverity::Info,
                        );
                    }
                }
                Err(err) => {
                    w.set_edit_eula_accepted(!accepted);
                    AppLogger::warn_with_detail(
                        "server",
                        format!("更新 EULA 失敗：{selected}"),
                        &err,
                    );
                    show_toast(&w, "更新 EULA 失敗", &err.to_string(), ToastSeverity::Error);
                }
            }
        });
    }
}

fn register_properties_callbacks(ctx: &super::AppContext<'_>) {
    let window = ctx.window;

    {
        let weak_reload_prop = window.as_weak();
        window.on_reload_properties_requested(move || {
            let Some(w) = weak_reload_prop.upgrade() else {
                return;
            };
            let dir = w.get_selected_server_path().to_string();
            if dir.is_empty() {
                return;
            }
            match load_properties_text(Path::new(&dir)) {
                Ok(text) => {
                    apply_visual_properties_to_ui(&w, &text);
                    w.set_properties_text(text.into());
                }
                Err(err) => {
                    show_toast(
                        &w,
                        "讀取 server.properties 失敗",
                        &err.to_string(),
                        ToastSeverity::Error,
                    );
                }
            }
        });
    }

    {
        window.on_advanced_prop_changed(move |key, val| {
            ADVANCED_PROPS_CACHE.with(|cell| {
                let mut list = cell.borrow_mut();
                if let Some(item) = list.iter_mut().find(|e| e.key == key.as_str()) {
                    let v = val.to_string();
                    item.value = v.clone();
                    if item.control_kind == 1 {
                        item.bool_value = v.eq_ignore_ascii_case("true");
                    } else if item.control_kind == 2
                        && let Some(idx) =
                            item.options.iter().position(|o| o.eq_ignore_ascii_case(&v))
                    {
                        item.option_index = idx as i32;
                    }
                }
            });
        });
    }
    {
        let weak_filter = window.as_weak();
        window.on_advanced_prop_filter_changed(move |cat_idx, kw| {
            let Some(w) = weak_filter.upgrade() else {
                return;
            };
            ADVANCED_PROPS_CACHE.with(|cell| {
                sync_advanced_properties_model(&w, &cell.borrow(), cat_idx, kw.as_str());
            });
        });
    }

    {
        let weak_vp = window.as_weak();
        window.on_save_visual_properties_requested(move || {
            let Some(w) = weak_vp.upgrade() else {
                return;
            };
            let dir = w.get_selected_server_path().to_string();
            if dir.is_empty() {
                return;
            }
            let form = ServerPropertiesForm {
                server_port: w.get_prop_port().to_string(),
                max_players: w.get_prop_max_players().to_string(),
                motd: w.get_prop_motd().to_string(),
                gamemode_index: w.get_prop_gamemode_index(),
                difficulty_index: w.get_prop_difficulty_index(),
                online_mode: w.get_prop_online_mode(),
                white_list: w.get_prop_white_list(),
                pvp: w.get_prop_pvp(),
                allow_flight: w.get_prop_allow_flight(),
                enable_command_block: w.get_prop_enable_command_block(),
                hardcore: w.get_prop_hardcore(),
                view_distance: w.get_prop_view_distance().to_string(),
                simulation_distance: w.get_prop_simulation_distance().to_string(),
                level_name: w.get_prop_level_name().to_string(),
                level_seed: w.get_prop_level_seed().to_string(),
            };
            let raw_base = w.get_properties_text().to_string();
            let merged_common = form.apply_to_raw(&raw_base);
            let merged = ADVANCED_PROPS_CACHE.with(|cell| {
                apply_advanced_property_entries_to_raw(&merged_common, &cell.borrow())
            });
            match save_properties_text(Path::new(&dir), &merged) {
                Ok(count) => {
                    w.set_properties_text(merged.clone().into());
                    let refreshed = build_advanced_property_entries(&merged);
                    sync_advanced_properties_model(
                        &w,
                        &refreshed,
                        w.get_manage_advanced_prop_category_index(),
                        w.get_manage_advanced_prop_search().as_str(),
                    );
                    ADVANCED_PROPS_CACHE.with(|cell| {
                        *cell.borrow_mut() = refreshed;
                    });
                    show_toast(
                        &w,
                        "已儲存 server.properties",
                        &format!("設定已通過驗證並成功寫入檔案（共 {count} 項屬性）。"),
                        ToastSeverity::Success,
                    );
                }
                Err(err) => {
                    show_toast(
                        &w,
                        "server.properties 驗證失敗",
                        &err.to_string(),
                        ToastSeverity::Error,
                    );
                }
            }
        });
    }
}
