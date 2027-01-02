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
    let monitor = ctx.monitor;
    let mods_queue = ctx.mods_queue;
    let mods_keyword = ctx.mods_keyword;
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
            let lang = msm_app::i18n::active_language();
            let busy = if lang.is_english() {
                format!("Installing Java {major_u32} via winget...")
            } else {
                format!("正在透過 winget 安裝 Java {major_u32}...")
            };
            let state_done = state_jl.clone();
            spawn_ui_task(
                &w,
                &busy,
                move || install_java_major_with_vendor(major_u32, vendor),
                move |w, res| {
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok(pkg) => {
                            spawn_java_scan(&w, &state_done, true);
                            refresh_server_list(&w, &state_done, None);
                            AppLogger::info("java", format!("Installed Java package: {pkg}"));
                            show_toast(
                                &w,
                                lang.tr("Java 安裝完成", "Java Installed"),
                                &if lang.is_english() {
                                    format!("Installed {pkg}")
                                } else {
                                    format!("已安裝 {pkg}")
                                },
                                ToastSeverity::Success,
                            );
                        }
                        Err(err) => {
                            AppLogger::warn_with_detail("java", "Java installation failed", &err);
                            show_toast(
                                &w,
                                lang.tr("Java 安裝失敗", "Java Installation Failed"),
                                &msm_app::i18n::format_core_error(&err, lang),
                                ToastSeverity::Error,
                            );
                        }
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
            let lang = msm_app::i18n::active_language();
            spawn_ui_task(
                &w,
                lang.tr(
                    "正在透過 winget list 檢查 Java 更新...",
                    "Checking Java updates via winget list...",
                ),
                move || {
                    let mut rows = detect_java_runtimes(&cache_dir)?;
                    let (updates, failed_pkgs) = check_java_updates_winget(&mut rows);
                    Ok::<_, msm_core::CoreError>((rows, updates, failed_pkgs))
                },
                move |w, res| {
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok((rows, updates, failed_pkgs)) => {
                            apply_java_rows_to_ui(&w, rows);
                            let (msg, is_ok) = if !failed_pkgs.is_empty() {
                                let failed_text = failed_pkgs.join(lang.list_sep());
                                let text = if updates > 0 {
                                    if lang.is_english() {
                                        format!(
                                            "Check complete: {} update(s) available, but some queries failed ({failed_text}).",
                                            updates
                                        )
                                    } else {
                                        format!(
                                            "檢查完成：有 {updates} 個 Java 可更新，但部分套件查詢失敗（{failed_text}）。"
                                        )
                                    }
                                } else if lang.is_english() {
                                    format!(
                                        "Failed to query updates for some Java packages ({failed_text}). Check winget or network connectivity."
                                    )
                                } else {
                                    format!(
                                        "部分 Java 套件更新查詢失敗（{failed_text}），請確認 winget 狀態或網路。"
                                    )
                                };
                                show_toast(
                                    &w,
                                    lang.tr(
                                        "部分 Java 更新檢查失敗",
                                        "Partial Java Update Check Failure",
                                    ),
                                    &text,
                                    ToastSeverity::Warning,
                                );
                                (text, false)
                            } else if updates > 0 {
                                (
                                    if lang.is_english() {
                                        format!(
                                            "Check complete: {} available via winget.",
                                            lang.plural(updates, "個 Java 可更新", "Java update", "Java updates")
                                        )
                                    } else {
                                        format!("檢查完成：有 {updates} 個 Java 可透過 winget 更新。")
                                    },
                                    false,
                                )
                            } else {
                                (
                                    lang.tr(
                                        "檢查完成：所有已偵測 Java 皆已是最新版本。",
                                        "Check complete: all detected Java runtimes are up to date.",
                                    )
                                    .to_owned(),
                                    true,
                                )
                            };
                            w.set_java_status_text(msg.into());
                            w.set_java_status_is_ok(is_ok);
                        }
                        Err(err) => {
                            w.set_java_status_is_ok(false);
                            AppLogger::warn("java", format!("winget update check failed: {err}"));
                            show_toast(
                                &w,
                                lang.tr("檢查更新失敗", "Update Check Failed"),
                                &msm_app::i18n::format_core_error(&err, lang),
                                ToastSeverity::Warning,
                            );
                        }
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
            let lang = msm_app::i18n::active_language();
            let pkg = pkg_id.to_string();
            let prompt = if lang.is_english() {
                format!("Uninstall {pkg} via winget?")
            } else {
                format!("確定要透過 winget 解除安裝 {pkg} 嗎？")
            };
            *confirm_jun.borrow_mut() =
                Some(PendingConfirmAction::UninstallJavaPackage { package_id: pkg });
            show_confirm(
                &w,
                lang.tr("解除安裝 Java", "Uninstall Java"),
                &prompt,
                lang.tr("解除安裝", "Uninstall"),
                true,
            );
        });
    }
    {
        let state_ju = state.clone();
        let weak_ju = window.as_weak();
        window.on_java_upgrade_requested(move |pkg_id| {
            let Some(w) = weak_ju.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let pkg = pkg_id.to_string();
            let busy = if lang.is_english() {
                format!("Updating {pkg}...")
            } else {
                format!("正在檢查並更新 {pkg}...")
            };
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
                move |w, res| {
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok(pkg) => {
                            spawn_java_scan(&w, &state_done, true);
                            AppLogger::info("java", format!("Completed update check for {pkg}"));
                            show_toast(
                                &w,
                                lang.tr("Java 更新完成", "Java Updated"),
                                &if lang.is_english() {
                                    format!("Finished updating {pkg}.")
                                } else {
                                    format!("已完成 {pkg} 的更新作業。")
                                },
                                ToastSeverity::Success,
                            );
                        }
                        Err(err) => {
                            AppLogger::warn("java", format!("Java update failed: {err}"));
                            show_toast(
                                &w,
                                lang.tr("Java 更新失敗", "Java Update Failed"),
                                &msm_app::i18n::format_core_error(&err, lang),
                                ToastSeverity::Error,
                            );
                        }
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
                let lang = msm_app::i18n::active_language();
                *confirm_ac.borrow_mut() = Some(PendingConfirmAction::ResetAccentColor);
                show_confirm(
                    &w,
                    lang.tr("還原預設強調色確認", "Reset Accent Color"),
                    lang.tr(
                        "確定要將強調色重設為預設經典藍（#0078D4）嗎？",
                        "Reset the accent color back to Classic Blue (#0078D4)?",
                    ),
                    lang.tr("確認還原", "Reset"),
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
                let lang = msm_app::i18n::active_language();
                show_toast(
                    &w,
                    lang.tr("儲存設定失敗", "Failed to Save Setting"),
                    &msm_app::i18n::format_core_error(&err, lang),
                    ToastSeverity::Error,
                );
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
            let lang = msm_app::i18n::active_language();
            let current_ver = env!("CARGO_PKG_VERSION");
            let user_data_dir = state_cu.borrow().user_data_dir().clone();
            let pending_cb = pending_cu.clone();
            let confirm_cb = confirm_cu.clone();
            w.set_update_check_status(
                lang.tr("正在檢查更新...", "Checking for updates...").into(),
            );
            w.set_update_status_kind(0);
            spawn_ui_task(
                &w,
                lang.tr("正在檢查最新版本...", "Checking latest release..."),
                move || {
                    let _update_reset = update_reset;
                    fetch_latest_release_status(current_ver, &user_data_dir)
                },
                move |w, res| {
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok(UpdateCheckStatus::UpToDate) => {
                            if let Ok(mut slot) = pending_cb.lock() {
                                *slot = None;
                            }
                            w.set_update_available(false);
                            let msg = if lang.is_english() {
                                format!("Already up to date (v{current_ver})")
                            } else {
                                format!("目前已是最新版本（v{current_ver}）")
                            };
                            w.set_update_check_status(msg.into());
                            w.set_update_status_kind(1);
                            AppLogger::info("updater", format!("Already up to date (v{current_ver})"));
                        }
                        Ok(UpdateCheckStatus::UpdateAvailable(info)) => {
                            let tag = info.tag_name.clone();
                            let msg = if lang.is_english() {
                                format!("New release available: {tag} (immutable)")
                            } else {
                                format!("發現新版本 {tag}（不可變正式版）")
                            };
                            let info_for_dialog = info.clone();
                            if let Ok(mut slot) = pending_cb.lock() {
                                *slot = Some(info);
                            }
                            w.set_update_available(true);
                            w.set_update_check_status(msg.into());
                            w.set_update_status_kind(2);
                            AppLogger::info("updater", format!("New release found: {tag}"));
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
                                    &if lang.is_english() {
                                        format!("New Version {}", info_for_dialog.tag_name)
                                    } else {
                                        format!("發現新版本 {}", info_for_dialog.tag_name)
                                    },
                                    lang.tr(
                                        "可稍後於「關於與設定」頁面點擊「立即更新」。",
                                        "You can click Download & Update later in About & Settings.",
                                    ),
                                    ToastSeverity::Info,
                                );
                            }
                        }
                        Err(err) => {
                            let msg = if lang.is_english() {
                                format!("Check failed: {err}")
                            } else {
                                format!("檢查失敗：{err}")
                            };
                            w.set_update_check_status(msg.into());
                            w.set_update_status_kind(0);
                            AppLogger::warn("updater", format!("Update check failed: {err}"));
                            show_toast(
                                &w,
                                lang.tr("檢查更新失敗", "Update Check Failed"),
                                &msm_app::i18n::format_core_error(&err, lang),
                                ToastSeverity::Warning,
                            );
                        }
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
            let lang = msm_app::i18n::active_language();
            let Ok(target_exe) = std::env::current_exe() else {
                show_toast(
                    &w,
                    lang.tr("無法套用更新", "Cannot Apply Update"),
                    lang.tr(
                        "無法取得目前執行檔路徑。",
                        "Failed to resolve current executable path.",
                    ),
                    ToastSeverity::Error,
                );
                return;
            };
            let staging_dir = state_au.borrow().user_data_dir().to_path_buf();
            let tag = info.tag_name.clone();
            let pending_cb = pending_au.clone();
            let status_busy = if lang.is_english() {
                format!("Downloading and verifying {tag}...")
            } else {
                format!("正在下載並驗證 {tag}...")
            };
            w.set_update_check_status(status_busy.clone().into());
            spawn_ui_task(
                &w,
                &status_busy,
                move || download_and_apply_update(&info, &target_exe, &staging_dir),
                move |w, res| {
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok(()) => {
                            if let Ok(mut slot) = pending_cb.lock() {
                                *slot = None;
                            }
                            w.set_update_available(false);
                            let msg = if lang.is_english() {
                                format!("Update {tag} applied. Please restart the app.")
                            } else {
                                format!("已套用更新 {tag}，請重新啟動程式。")
                            };
                            w.set_update_check_status(msg.clone().into());
                            AppLogger::info("updater", format!("Update {tag} applied"));
                            show_toast(
                                &w,
                                lang.tr("更新已完成", "Update Applied"),
                                &msg,
                                ToastSeverity::Success,
                            );
                        }
                        Err(err) => {
                            let msg = if lang.is_english() {
                                format!("Failed to apply update: {err}")
                            } else {
                                format!("套用更新失敗：{err}")
                            };
                            w.set_update_check_status(msg.into());
                            AppLogger::warn("updater", format!("Failed to apply update: {err}"));
                            show_toast(
                                &w,
                                lang.tr("套用更新失敗", "Update Failed"),
                                &msm_app::i18n::format_core_error(&err, lang),
                                ToastSeverity::Error,
                            );
                        }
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
                let lang = msm_app::i18n::active_language();
                show_toast(
                    &w,
                    lang.tr("儲存設定失敗", "Failed to Save Setting"),
                    &msm_app::i18n::format_core_error(&err, lang),
                    ToastSeverity::Error,
                );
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
            let lang = msm_app::i18n::active_language();
            let Ok(parsed) = raw_text.trim().parse::<u32>() else {
                show_toast(
                    &w,
                    lang.tr("數值格式錯誤", "Invalid Number"),
                    lang.tr(
                        "請輸入 1 到 100 之間的整數。",
                        "Enter an integer between 1 and 100.",
                    ),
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
                        lang.tr("儲存設定失敗", "Failed to Save Setting"),
                        &msm_app::i18n::format_core_error(&err, lang),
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
            let lang = msm_app::i18n::active_language();
            let Ok(parsed) = raw_text.trim().parse::<u32>() else {
                show_toast(
                    &w,
                    lang.tr("數值格式錯誤", "Invalid Number"),
                    lang.tr(
                        "請輸入 0 到 3650 之間的整數（0 代表不限天數）。",
                        "Enter an integer between 0 and 3650 (0 = unlimited).",
                    ),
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
                        lang.tr("儲存設定失敗", "Failed to Save Setting"),
                        &msm_app::i18n::format_core_error(&err, lang),
                        ToastSeverity::Error,
                    );
                }
            }
        });
    }
    {
        let state_lg = state.clone();
        let monitor_lg = monitor.clone();
        let mods_q_lg = mods_queue.clone();
        let mods_kw_lg = mods_keyword.clone();
        let pending_upd_lg = pending_update.clone();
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
                    active.tr("儲存語言設定失敗", "Failed to Save Language"),
                    &msm_app::i18n::format_core_error(&err, active),
                    ToastSeverity::Error,
                );
            } else {
                msm_app::i18n::set_active_language(active);
                crate::ui_strings::apply_strings(&w, active);
                w.set_language_index(idx);
                let is_software = w.get_renderer_label().as_str().contains("Software");
                w.set_renderer_label(
                    if is_software {
                        active.tr("Software Renderer（備援）", "Software Renderer (Fallback)")
                    } else {
                        active.tr("FemtoVG（硬體優先）", "FemtoVG (Hardware Preferred)")
                    }
                    .into(),
                );
                let current_ver = env!("CARGO_PKG_VERSION");
                let update_status_msg = match w.get_update_status_kind() {
                    1 => {
                        if active.is_english() {
                            format!("Already up to date (v{current_ver})")
                        } else {
                            format!("目前已是最新版本（v{current_ver}）")
                        }
                    }
                    2 => {
                        if let Some(info) = pending_upd_lg.lock().ok().and_then(|s| s.clone()) {
                            if active.is_english() {
                                format!("New release available: {} (immutable)", info.tag_name)
                            } else {
                                format!("發現新版本 {}（不可變正式版）", info.tag_name)
                            }
                        } else {
                            active.tr("尚未檢查", "Not checked yet").to_owned()
                        }
                    }
                    _ => active.tr("尚未檢查", "Not checked yet").to_owned(),
                };
                w.set_update_check_status(update_status_msg.into());
                let existing_java = w.get_java_items();
                let java_count = existing_java.row_count();
                if java_count > 0 {
                    let mut updated_java = Vec::with_capacity(java_count);
                    for i in 0..java_count {
                        if let Some(mut item) = existing_java.row_data(i) {
                            let is_64 = item.arch_label.as_str().contains("64");
                            item.arch_label = if is_64 {
                                active.tr("64 位元", "64-bit")
                            } else {
                                active.tr("32 位元", "32-bit")
                            }
                            .into();
                            if item.vendor.as_str() == "未知發行商"
                                || item.vendor.as_str() == "Unknown Vendor"
                            {
                                item.vendor = active.tr("未知發行商", "Unknown Vendor").into();
                            }
                            updated_java.push(item);
                        }
                    }
                    w.set_java_items(to_model(updated_java));
                    w.set_java_status_text(
                        if active.is_english() {
                            format!(
                                "Scan complete: detected {}.",
                                active.plural(
                                    java_count,
                                    "個 Java 環境",
                                    "Java runtime",
                                    "Java runtimes",
                                )
                            )
                        } else {
                            format!("已完成掃描，共偵測到 {java_count} 個 Java 環境。")
                        }
                        .into(),
                    );
                } else {
                    w.set_java_status_text("".into());
                }
                w.set_mods_compatibility_warnings(to_empty_model::<SharedString>());
                w.set_mods_update_items(to_empty_model::<UiModUpdateItem>());
                w.set_mods_picker_project_id("".into());
                w.set_mods_picker_project_title("".into());
                w.set_mods_picker_versions(to_empty_model::<UiModrinthVersion>());
                w.set_mods_queue_compat_summary("".into());
                w.set_mods_queue_has_conflict(false);
                let user_dir = state_lg.borrow().user_data_dir().clone();
                refresh_create_jvm_preview(&w, &user_dir);
                refresh_server_list(&w, &state_lg, None);
                refresh_mods_ui(&w, &state_lg, &mods_q_lg, &mods_kw_lg, None);
                sync_monitor_ui(&w, &monitor_lg, false);
                let active_dir = monitor_lg
                    .borrow()
                    .as_ref()
                    .map(|s| s.server_dir().to_path_buf());
                if let Some(dir) = active_dir {
                    trigger_monitor_network_probe(&w, &dir);
                }
                show_toast(
                    &w,
                    active.tr("語言已更新", "Language Updated"),
                    active.tr(
                        "已即時套用繁體中文介面。",
                        "Switched UI language to English.",
                    ),
                    ToastSeverity::Success,
                );
            }
        });
    }
}
