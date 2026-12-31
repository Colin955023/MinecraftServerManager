use crate::*;

pub(crate) fn refresh_java_install_versions(
    window: &MainWindow,
    user_data_dir: &Path,
    ensure_major: Option<u32>,
) -> Option<i32> {
    let mut majors: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
    let cache_dir = user_data_dir.join("Cache").join("versions");
    if let Ok(map) =
        msm_infra::loaders::MinecraftJavaRequirementService::new(&cache_dir).load_cache()
    {
        for &m in map.values() {
            if m >= 8 {
                majors.insert(m);
            }
        }
    }
    if let Some(req) = ensure_major
        && req >= 8
    {
        majors.insert(req);
    }
    let labels: Vec<String> = majors.iter().map(|m| format!("Java {m}")).collect();
    window.set_java_install_versions(to_string_model(&labels));
    ensure_major.and_then(|req| majors.iter().position(|&m| m == req).map(|i| i as i32))
}

pub(crate) fn register(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;
    let pending_confirm = ctx.pending_confirm;
    let pending_update = ctx.pending_update;
    {
        let u_dir = state.borrow().user_data_dir().clone();
        let _ = refresh_java_install_versions(window, &u_dir, None);
    }
    {
        let weak_jl = window.as_weak();
        let state_jl = state.clone();
        window.on_java_install_label_requested(move |label| {
            let Some(w) = weak_jl.upgrade() else {
                return;
            };
            let trimmed = label.trim();
            let major_str = trimmed.strip_prefix("Java ").unwrap_or(trimmed).trim();
            let Ok(major) = major_str.parse::<i32>() else {
                return;
            };
            if major < 8 {
                return;
            }
            let major_u32 = major as u32;
            let vendor = if w.get_java_vendor_index() == 1 {
                "temurin"
            } else {
                "microsoft"
            };
            let busy = format!("正在透過 winget 安裝 Java {major_u32}...");
            let state_done = state_jl.clone();
            spawn_ui_task(
                &w,
                &busy,
                move || install_java_major_with_vendor(major_u32, vendor),
                move |w, res| match res {
                    Ok(pkg) => {
                        spawn_java_scan(&w, &state_done, true);
                        refresh_server_list(&w, &state_done, None);
                        AppLogger::info("java", format!("已安裝 {pkg}"));
                        show_toast(
                            &w,
                            "Java 安裝完成",
                            &format!("已安裝 {pkg}"),
                            ToastSeverity::Success,
                        );
                    }
                    Err(err) => {
                        AppLogger::warn_with_detail("java", "Java 安裝失敗", &err);
                        show_toast(&w, "Java 安裝失敗", &err.to_string(), ToastSeverity::Error);
                    }
                },
            );
        });
    }
    {
        let state_js = state.clone();
        let weak_js = window.as_weak();
        window.on_java_scan_requested(move || {
            if let Some(w) = weak_js.upgrade() {
                spawn_java_scan(&w, &state_js, true);
            }
        });
    }
    {
        let state_jcu = state.clone();
        let weak_jcu = window.as_weak();
        window.on_java_check_updates_requested(move || {
            let Some(w) = weak_jcu.upgrade() else {
                return;
            };
            let cache_dir = state_jcu
                .borrow()
                .user_data_dir()
                .join("Cache")
                .join("versions");
            spawn_ui_task(
                &w,
                "正在透過 winget list 檢查 Java 更新...",
                move || {
                    let mut rows = detect_java_runtimes(&cache_dir)?;
                    let (updates, failed_pkgs) = check_java_updates_winget(&mut rows);
                    Ok::<_, msm_core::CoreError>((rows, updates, failed_pkgs))
                },
                move |w, res| match res {
                    Ok((rows, updates, failed_pkgs)) => {
                        apply_java_rows_to_ui(&w, rows);
                        let (msg, is_ok) = if !failed_pkgs.is_empty() {
                            let failed_text = failed_pkgs.join("、");
                            let text = if updates > 0 {
                                format!(
                                    "檢查完成：有 {updates} 個 Java 可更新，但部分套件查詢失敗（{failed_text}）。"
                                )
                            } else {
                                format!("部分 Java 套件更新查詢失敗（{failed_text}），請確認 winget 狀態或網路。")
                            };
                            show_toast(&w, "部分 Java 更新檢查失敗", &text, ToastSeverity::Warning);
                            (text, false)
                        } else if updates > 0 {
                            (format!("檢查完成：有 {updates} 個 Java 可透過 winget 更新。"), false)
                        } else {
                            ("檢查完成：所有已偵測 Java 皆已是最新版本。".to_owned(), true)
                        };
                        w.set_java_status_text(msg.into());
                        w.set_java_status_is_ok(is_ok);
                    }
                    Err(err) => {
                        w.set_java_status_is_ok(false);
                        AppLogger::warn("java", format!("winget 更新檢查失敗：{err}"));
                        show_toast(&w, "檢查更新失敗", &err.to_string(), ToastSeverity::Warning);
                    }
                },
            );
        });
    }
    {
        let confirm_jun = pending_confirm.clone();
        let weak_jun = window.as_weak();
        window.on_java_uninstall_package_requested(move |pkg_id| {
            let Some(w) = weak_jun.upgrade() else {
                return;
            };
            let pkg = pkg_id.to_string();
            let prompt = format!("確定要透過 winget 解除安裝 {pkg} 嗎？");
            *confirm_jun.borrow_mut() =
                Some(PendingConfirmAction::UninstallJavaPackage { package_id: pkg });
            show_confirm(&w, "解除安裝 Java", &prompt, "解除安裝", true);
        });
    }
    {
        let state_ju = state.clone();
        let weak_ju = window.as_weak();
        window.on_java_upgrade_requested(move |pkg_id| {
            let Some(w) = weak_ju.upgrade() else {
                return;
            };
            let pkg = pkg_id.to_string();
            let busy = format!("正在檢查並更新 {pkg}...");
            let state_done = state_ju.clone();
            spawn_ui_task(
                &w,
                &busy,
                move || {
                    use msm_core::JavaInstallerPort;
                    msm_infra::java::JavaWingetInstaller::new()
                        .upgrade_package(&pkg)
                        .map(|()| pkg)
                },
                move |w, res| match res {
                    Ok(pkg) => {
                        spawn_java_scan(&w, &state_done, true);
                        AppLogger::info("java", format!("已完成 {pkg} 更新檢查"));
                        show_toast(
                            &w,
                            "Java 更新完成",
                            &format!("已完成 {pkg} 的更新作業。"),
                            ToastSeverity::Success,
                        );
                    }
                    Err(err) => {
                        AppLogger::warn("java", format!("Java 更新失敗：{err}"));
                        show_toast(&w, "Java 更新失敗", &err.to_string(), ToastSeverity::Error);
                    }
                },
            );
        });
    }

    {
        let confirm_ac = pending_confirm.clone();
        let weak_ac = window.as_weak();
        window.on_reset_accent_color_requested(move || {
            if let Some(w) = weak_ac.upgrade() {
                *confirm_ac.borrow_mut() = Some(PendingConfirmAction::ResetAccentColor);
                show_confirm(
                    &w,
                    "還原預設強調色確認",
                    "確定要將強調色重設為預設經典藍（#0078D4）嗎？",
                    "確認還原",
                    true,
                );
            }
        });
    }

    {
        let state_au = state.clone();
        let weak_au = window.as_weak();
        window.on_auto_update_toggled(move |enabled| {
            if let Err(err) = state_au.borrow_mut().set_auto_update_enabled(enabled)
                && let Some(w) = weak_au.upgrade()
            {
                show_toast(&w, "儲存設定失敗", &err.to_string(), ToastSeverity::Error);
            }
        });
    }
    {
        let state_cu = state.clone();
        let pending_cu = pending_update.clone();
        let confirm_cu = pending_confirm.clone();
        let weak_cu = window.as_weak();
        window.on_check_update_requested(move || {
            let Some(w) = weak_cu.upgrade() else {
                return;
            };
            let Some(update_reset) = BG_TASKS.update_check.try_acquire() else {
                return;
            };
            let current_ver = env!("CARGO_PKG_VERSION");
            let user_data_dir = state_cu.borrow().user_data_dir().clone();
            let pending_cb = pending_cu.clone();
            let confirm_cb = confirm_cu.clone();
            w.set_update_check_status("正在檢查更新...".into());
            w.set_update_status_kind(0);
            spawn_ui_task(
                &w,
                "正在檢查最新版本...",
                move || {
                    let _update_reset = update_reset;
                    fetch_latest_release_status(current_ver, &user_data_dir)
                },
                move |w, res| match res {
                    Ok(UpdateCheckStatus::UpToDate) => {
                        if let Ok(mut slot) = pending_cb.lock() {
                            *slot = None;
                        }
                        w.set_update_available(false);
                        let msg = format!("目前已是最新版本（v{current_ver}）");
                        w.set_update_check_status(msg.clone().into());
                        w.set_update_status_kind(1);
                        AppLogger::info("updater", &msg);
                    }
                    Ok(UpdateCheckStatus::UpdateAvailable(info)) => {
                        let tag = info.tag_name.clone();
                        let msg = format!("發現新版本 {tag}（不可變正式版）");
                        let info_for_dialog = info.clone();
                        if let Ok(mut slot) = pending_cb.lock() {
                            *slot = Some(info);
                        }
                        w.set_update_available(true);
                        w.set_update_check_status(msg.into());
                        w.set_update_status_kind(2);
                        AppLogger::info("updater", format!("發現新版本 {tag}"));
                        if !w.get_confirm_visible() && confirm_cb.borrow().is_none() {
                            show_update_available_dialog(
                                &w,
                                &confirm_cb,
                                current_ver,
                                &info_for_dialog,
                            );
                        } else {
                            show_toast(
                                &w,
                                &format!("發現新版本 {}", info_for_dialog.tag_name),
                                "可稍後於「關於與設定」頁面點擊「立即更新」。",
                                ToastSeverity::Info,
                            );
                        }
                    }
                    Err(err) => {
                        let msg = format!("檢查失敗：{err}");
                        w.set_update_check_status(msg.clone().into());
                        w.set_update_status_kind(0);
                        AppLogger::warn("updater", &msg);
                        show_toast(&w, "檢查更新失敗", &err.to_string(), ToastSeverity::Warning);
                    }
                },
            );
        });
    }
    {
        let state_au = state.clone();
        let pending_au = pending_update.clone();
        let weak_au = window.as_weak();
        window.on_apply_update_requested(move || {
            let Some(w) = weak_au.upgrade() else {
                return;
            };
            let Some(info) = pending_au.lock().ok().and_then(|s| s.clone()) else {
                return;
            };
            let Ok(target_exe) = std::env::current_exe() else {
                show_toast(
                    &w,
                    "無法套用更新",
                    "無法取得目前執行檔路徑。",
                    ToastSeverity::Error,
                );
                return;
            };
            let staging_dir = state_au.borrow().user_data_dir().to_path_buf();
            let tag = info.tag_name.clone();
            let pending_cb = pending_au.clone();
            w.set_update_check_status(format!("正在下載並驗證 {tag}...").into());
            spawn_ui_task(
                &w,
                &format!("正在下載並驗證更新 {tag}..."),
                move || download_and_apply_update(&info, &target_exe, &staging_dir),
                move |w, res| match res {
                    Ok(()) => {
                        if let Ok(mut slot) = pending_cb.lock() {
                            *slot = None;
                        }
                        w.set_update_available(false);
                        let msg = format!("已套用更新 {tag}，請重新啟動程式。");
                        w.set_update_check_status(msg.clone().into());
                        AppLogger::info("updater", &msg);
                        show_toast(&w, "更新已完成", &msg, ToastSeverity::Success);
                    }
                    Err(err) => {
                        let msg = format!("套用更新失敗：{err}");
                        w.set_update_check_status(msg.clone().into());
                        AppLogger::warn("updater", &msg);
                        show_toast(&w, "套用更新失敗", &err.to_string(), ToastSeverity::Error);
                    }
                },
            );
        });
    }
    {
        let state_ab = state.clone();
        let weak_ab = window.as_weak();
        window.on_auto_backup_toggled(move |enabled| {
            if let Err(err) = state_ab.borrow_mut().set_auto_backup_before_start(enabled)
                && let Some(w) = weak_ab.upgrade()
            {
                show_toast(&w, "儲存設定失敗", &err.to_string(), ToastSeverity::Error);
            }
        });
    }
    {
        let state_br = state.clone();
        let weak_br = window.as_weak();
        window.on_backup_retention_applied(move |raw_text| {
            let Some(w) = weak_br.upgrade() else {
                return;
            };
            let Ok(parsed) = raw_text.trim().parse::<u32>() else {
                show_toast(
                    &w,
                    "數值格式錯誤",
                    "請輸入 1 到 100 之間的整數。",
                    ToastSeverity::Warning,
                );
                return;
            };
            match state_br.borrow_mut().set_backup_retention_count(parsed) {
                Ok(saved) => {
                    w.set_backup_retention_input(saved.to_string().into());
                }
                Err(err) => {
                    show_toast(
                        &w,
                        "Failed to save setting",
                        &err.to_string(),
                        ToastSeverity::Error,
                    );
                }
            }
        });
    }
    {
        let state_bd = state.clone();
        let weak_bd = window.as_weak();
        window.on_backup_retention_days_applied(move |raw_text| {
            let Some(w) = weak_bd.upgrade() else {
                return;
            };
            let Ok(parsed) = raw_text.trim().parse::<u32>() else {
                show_toast(
                    &w,
                    "Invalid number",
                    "Enter an integer between 0 and 3650 (0 = unlimited).",
                    ToastSeverity::Warning,
                );
                return;
            };
            match state_bd.borrow_mut().set_backup_retention_days(parsed) {
                Ok(saved) => {
                    w.set_backup_retention_days_input(saved.to_string().into());
                }
                Err(err) => {
                    show_toast(
                        &w,
                        "Failed to save setting",
                        &err.to_string(),
                        ToastSeverity::Error,
                    );
                }
            }
        });
    }
    {
        let state_lg = state.clone();
        let weak_lg = window.as_weak();
        window.on_language_selected(move |idx| {
            let Some(w) = weak_lg.upgrade() else {
                return;
            };
            let code = msm_app::i18n::UiLanguage::from_index(idx);
            let active = msm_app::i18n::UiLanguage::from_setting(code);
            if let Err(err) = state_lg.borrow_mut().set_language(code) {
                show_toast(
                    &w,
                    active.tr("儲存語言設定失敗", "Failed to save language"),
                    &err.to_string(),
                    ToastSeverity::Error,
                );
            } else {
                let msg = active.tr(
                    "語言設定已儲存，重新啟動後套用完整介面文字。",
                    "Language saved. Restart to apply full UI text.",
                );
                show_toast(
                    &w,
                    active.tr("語言已更新", "Language updated"),
                    msg,
                    ToastSeverity::Success,
                );
            }
        });
    }
}
