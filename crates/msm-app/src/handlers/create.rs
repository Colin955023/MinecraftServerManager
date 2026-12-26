//! 建立與匯入伺服器頁面回呼。

use crate::*;

pub(crate) fn register(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;
    let pending_confirm = ctx.pending_confirm;
    // 建立伺服器：單獨重新比對並更新目前載入器與 MC 版本的建置清單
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

    // 外部 HTTPS 超連結開啟（例如 Minecraft EULA 官方頁面）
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
                if let Err(err) = Command::new("rundll32")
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

    // 建立伺服器：僅強制重整 Minecraft 版本清單（不覆蓋載入器版本快取與筆數通知）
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
            // 優先同步讀取記憶體／磁碟快取（毫秒級秒切，不需等待網路）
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

    // 建立伺服器：自動偵測 Java 與即時更新推薦 JVM 參數預覽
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

    // 建立伺服器提交（背景下載並安裝 5 大載入器核心＋Mojang 官方 Java 檢查）
    {
        let state_create = state.clone();
        let weak_create = window.as_weak();
        window.on_create_server_submitted(move || {
            let Some(w) = weak_create.upgrade() else {
                return;
            };
            let (root, user_dir, _sound_on) = {
                let borrowed = state_create.borrow();
                (
                    borrowed.servers_root_path(),
                    borrowed.user_data_dir().clone(),
                    borrowed.sound_effects_enabled(),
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
            let mem_max_mb = match mem_max.trim().parse::<u32>() {
                Ok(v) if v > 0 => v,
                _ => {
                    show_toast(
                        &w,
                        "表單驗證失敗",
                        "最大記憶體必須為大於 0 的正整數（單位 MB）。",
                        ToastSeverity::Warning,
                    );
                    return;
                }
            };
            let mem_min_raw = w.get_create_memory_min().to_string();
            let mem_min_opt = if mem_min_raw.trim().is_empty() {
                None
            } else {
                match mem_min_raw.trim().parse::<u32>() {
                    Ok(v) if v > 0 => Some(v),
                    _ => {
                        show_toast(
                            &w,
                            "表單驗證失敗",
                            "最小記憶體必須為大於 0 的正整數（單位 MB）。",
                            ToastSeverity::Warning,
                        );
                        return;
                    }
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
            let combined_jvm = match combine_recommended_and_custom_jvm_args(
                &user_dir,
                &mc_ver_str,
                &java_path_str,
                mem_max_mb,
                loader_kind,
                w.get_create_use_recommended_jvm(),
                w.get_create_jvm_args().as_str(),
            ) {
                Ok(v) => v,
                Err(err) => {
                    show_toast(&w, "JVM 參數無效", &err.to_string(), ToastSeverity::Error);
                    return;
                }
            };
            let input = CreateServerFormInput {
                name: w.get_create_name().to_string(),
                minecraft_version: mc_ver_str,
                loader_index: loader_idx,
                loader_version: msm_infra::loaders::strip_loader_version_label(
                    w.get_create_loader_version().as_str(),
                )
                .to_owned(),
                memory_max_mb_text: mem_max,
                memory_min_mb_text: w.get_create_memory_min().to_string(),
                jvm_args_text: combined_jvm,
                java_path: java_path_str,
                backup_path: String::new(),
                accept_eula: w.get_create_accept_eula(),
            };
            let state_done = state_create.clone();
            let weak_stage = w.as_weak();
            let stage_target = std::sync::Arc::new(std::sync::atomic::AtomicI32::new(48));
            let stage_done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let anim_timer = Rc::new(Timer::default());
            w.set_busy_message("步驟 1/3：正在驗證 Java 並下載安裝載入器核心...".into());
            w.set_busy_progress(5);
            {
                let weak_anim = w.as_weak();
                let target_anim = stage_target.clone();
                let done_anim = stage_done.clone();
                let timer_stop = anim_timer.clone();
                let ticks = std::cell::Cell::new(0u32);
                anim_timer.start(TimerMode::Repeated, Duration::from_millis(80), move || {
                    let count = ticks.get().saturating_add(1);
                    ticks.set(count);
                    if count >= 3750 || done_anim.load(std::sync::atomic::Ordering::Acquire) {
                        timer_stop.stop();
                        return;
                    }
                    if let Some(win) = weak_anim.upgrade() {
                        let cur = win.get_busy_progress();
                        let tgt = target_anim.load(std::sync::atomic::Ordering::Acquire);
                        if cur >= 0 && cur < tgt {
                            let step = ((tgt - cur) / 8).max(1);
                            win.set_busy_progress((cur + step).min(tgt));
                        }
                    } else {
                        timer_stop.stop();
                    }
                });
            }
            let target_cb = stage_target;
            let done_cb = stage_done;
            let anim_hold = anim_timer;
            spawn_ui_task(
                &w,
                "步驟 1/3：正在驗證 Java 並下載安裝載入器核心...",
                move || {
                    create_server_online_and_verify(&root, &user_dir, &input, |stage| {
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
                    })
                },
                move |w, res| {
                    done_cb.store(true, std::sync::atomic::Ordering::Release);
                    anim_hold.stop();
                    match res {
                        Ok((created, init_report)) => {
                            let created_name = created.config.name().as_str().to_owned();
                            w.set_create_name("".into());
                            w.set_create_loader_version("".into());
                            w.set_create_jvm_args("".into());
                            w.set_active_page(NavPage::Manage.as_index());
                            state_done.borrow_mut().set_active_page(NavPage::Manage);
                            refresh_server_list(&w, &state_done, Some(&created_name));
                            let sev = if init_report.verified_ready {
                                ToastSeverity::Success
                            } else {
                                ToastSeverity::Warning
                            };
                            AppLogger::info(
                                "create",
                                format!("建立伺服器 {created_name}：{}", init_report.summary),
                            );
                            show_toast(
                                &w,
                                "已建立伺服器",
                                &format!("{created_name}：{}", init_report.summary),
                                sev,
                            );
                        }
                        Err(err) => {
                            AppLogger::warn_with_detail("create", "建立伺服器失敗", &err);
                            show_toast(
                                &w,
                                "建立伺服器失敗",
                                &err.to_string(),
                                ToastSeverity::Error,
                            );
                        }
                    }
                },
            );
        });
    }

    // 匯入伺服器提交
    {
        let state_import = state.clone();
        let confirm_import = pending_confirm.clone();
        let weak_import = window.as_weak();
        window.on_import_server_submitted(move || {
            let Some(w) = weak_import.upgrade() else {
                return;
            };
            let (root, user_dir, _sound_on) = {
                let borrowed = state_import.borrow();
                (
                    borrowed.servers_root_path(),
                    borrowed.user_data_dir().clone(),
                    borrowed.sound_effects_enabled(),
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
            if transfer_mode == ImportTransferMode::Move {
                let hwnd = window_hwnd(&w).unwrap_or(0);
                let confirm_msg = format!(
                    "您選擇了「遷移模式」，匯入完成並驗證後將刪除原始來源：\n{}\n\n確定要繼續嗎？",
                    raw_source.trim()
                );
                if !confirm_yes_no(hwnd, "確認遷移匯入", &confirm_msg) {
                    return;
                }
            }
            AppLogger::info(
                "import",
                format!(
                    "開始匯入伺服器：kind={src_kind:?}, mode={transfer_mode:?}, name={resolved_name}"
                ),
            );
            let input = ImportServerFormInput {
                source_kind: src_kind,
                source_path: raw_source,
                name: resolved_name,
                minecraft_version: w.get_import_mc_version().to_string(),
                loader_override_index: w.get_import_loader_override_index(),
                transfer_mode,
            };
            let state_done = state_import.clone();
            let confirm_done = confirm_import.clone();
            let weak_imp_prog = w.as_weak();
            w.set_busy_progress(5);
            spawn_ui_task(
                &w,
                "正在準備匯入伺服器...",
                move || {
                    import_server_online_with_progress(
                        &root,
                        &user_dir,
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
                    )
                },
                move |w, res| match res {
                    Ok(outcome) => {
                        w.set_import_source_path("".into());
                        w.set_import_server_name("".into());
                        w.set_active_page(NavPage::Manage.as_index());
                        state_done.borrow_mut().set_active_page(NavPage::Manage);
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
                                outcome.server_name,
                                outcome.loader_display,
                                outcome.minecraft_version
                            )
                        };
                        if let Some(note) = &outcome.transfer_note {
                            detail.push('；');
                            detail.push_str(note);
                        }
                        AppLogger::info("import", &detail);
                        show_toast(&w, "匯入完成", &detail, ToastSeverity::Success);

                        // 匯入後檢查 eula.txt：若不存在或未同意，詢問使用者是否同意並寫入 eula=true，同意後補跑初始化
                        let mut ran_eula_init = false;
                        if !msm_infra::loaders::is_eula_accepted(&outcome.server_dir) {
                            let hwnd = window_hwnd(&w).unwrap_or(0);
                            let eula_prompt = format!(
                                "匯入的伺服器「{}」尚未建立或同意 Minecraft EULA（eula.txt）。\n\n是否同意 Minecraft EULA 並寫入 eula=true，並立即執行初始化與結構檢查？",
                                outcome.server_name
                            );
                            if confirm_yes_no(hwnd, "確認 Minecraft EULA", &eula_prompt) {
                                let eula_path =
                                    outcome.server_dir.join(msm_domain::ServerDefaults::EULA_FILE);
                                if let Err(err) = msm_infra::SafeFileSystem::write_atomic(
                                    &eula_path,
                                    b"eula=true\r\n",
                                ) {
                                    AppLogger::warn_with_detail(
                                        "import",
                                        "寫入 eula.txt 失敗",
                                        &err,
                                    );
                                    show_toast(
                                        &w,
                                        "寫入 EULA 失敗",
                                        &err.to_string(),
                                        ToastSeverity::Warning,
                                    );
                                } else {
                                    ran_eula_init = true;
                                    let (init_root, init_user_dir) = {
                                        let b = state_done.borrow();
                                        (b.servers_root_path(), b.user_data_dir().clone())
                                    };
                                    let init_name = outcome.server_name.clone();
                                    let init_dir = outcome.server_dir.clone();
                                    let state_init = state_done.clone();
                                    let weak_prog = w.as_weak();
                                    w.set_busy_progress(10);
                                    spawn_ui_task(
                                        &w,
                                        "正在補跑伺服器初始化與啟動驗證...",
                                        move || {
                                            msm_app::server_pages::finalize_imported_server_init(
                                                &init_root,
                                                &init_user_dir,
                                                &init_name,
                                                &init_dir,
                                                |pct, msg| {
                                                    let msg_owned = msg.to_owned();
                                                    let weak_cb = weak_prog.clone();
                                                    let _ = slint::invoke_from_event_loop(
                                                        move || {
                                                            if let Some(win) = weak_cb.upgrade() {
                                                                win.set_busy_progress(pct);
                                                                win.set_busy_message(
                                                                    msg_owned.into(),
                                                                );
                                                            }
                                                        },
                                                    );
                                                },
                                            )
                                        },
                                        move |win, init_res| {
                                            win.set_busy_progress(-1);
                                            refresh_server_list(&win, &state_init, None);
                                            match init_res {
                                                Ok(report) if report.verified_ready => {
                                                    AppLogger::info("import", &report.summary);
                                                    show_toast(
                                                        &win,
                                                        "初始化驗證完成",
                                                        &report.summary,
                                                        ToastSeverity::Success,
                                                    );
                                                }
                                                Ok(report) => {
                                                    AppLogger::warn("import", &report.summary);
                                                    show_toast(
                                                        &win,
                                                        "初始化驗證提醒",
                                                        &report.summary,
                                                        ToastSeverity::Warning,
                                                    );
                                                }
                                                Err(err) => {
                                                    AppLogger::warn_with_detail(
                                                        "import",
                                                        "補跑初始化失敗",
                                                        &err,
                                                    );
                                                    show_toast(
                                                        &win,
                                                        "初始化驗證失敗",
                                                        &err.to_string(),
                                                        ToastSeverity::Warning,
                                                    );
                                                }
                                            }
                                        },
                                    );
                                }
                            }
                        }

                        // 匯入後同時檢查所需 Java 是否存在（精確比對主版本）及記憶體是否超過系統總記憶體
                        let (srv_root, u_dir) = {
                            let b = state_done.borrow();
                            (b.servers_root_path(), b.user_data_dir().clone())
                        };
                        let imported_cfg = ServerRegistryStore::new(&srv_root)
                            .find_by_str(&outcome.server_name)
                            .ok()
                            .flatten();
                        let required_java =
                            msm_app::server_pages::resolve_required_java_major_cached_only(
                                &u_dir,
                                &outcome.minecraft_version,
                            );
                        let missing_java = required_java
                            .filter(|&req| !msm_app::server_pages::has_exact_java_runtime(&u_dir, req));
                        let sys_total_mb =
                            msm_win32::process_safety::query_system_total_memory_mb();
                        let mem_exceeded = imported_cfg
                            .as_ref()
                            .is_some_and(|c| sys_total_mb > 0 && u64::from(c.memory_max_mb()) > sys_total_mb);

                        if mem_exceeded && let Some(cfg) = imported_cfg {
                            let hwnd = window_hwnd(&w).unwrap_or(0);
                            let suggested = msm_app::server_pages::suggested_max_memory_mb(sys_total_mb);
                            let prompt = format!(
                                "匯入的伺服器「{}」最大記憶體設定為 {} MB，已超過系統實體總記憶體（{} MB）。\n\n是否要立即開啟管理頁面調整（建議 {} MB，過大的最小記憶體將同步縮減，待你確認後儲存）？",
                                outcome.server_name,
                                cfg.memory_max_mb(),
                                sys_total_mb,
                                suggested
                            );
                            if confirm_yes_no(hwnd, "記憶體設定超過系統總量", &prompt) {
                                w.set_active_page(NavPage::Manage.as_index());
                                state_done.borrow_mut().set_active_page(NavPage::Manage);
                                refresh_server_list(&w, &state_done, Some(&outcome.server_name));
                                w.set_edit_memory_max(suggested.to_string().into());
                                let cur_min_mb = cfg
                                    .memory_min_mb()
                                    .or_else(|| {
                                        w.get_edit_memory_min().trim().parse::<u32>().ok()
                                    });
                                if let Some(min_mb) = cur_min_mb
                                    && min_mb > suggested
                                {
                                    w.set_edit_memory_min(suggested.to_string().into());
                                }
                            }
                        }
                        if let Some(required_major) = missing_java && !ran_eula_init {
                            *confirm_done.borrow_mut() = Some(
                                PendingConfirmAction::OpenJavaPageForInstall { required_major },
                            );
                            show_confirm(
                                &w,
                                &format!("缺少 Java {required_major}"),
                                &format!(
                                    "匯入的伺服器「{}」（MC {}）需要 Java {required_major}，目前本機未安裝。是否前往「Java 管理」頁面安裝？",
                                    outcome.server_name, outcome.minecraft_version
                                ),
                                "前往 Java 管理",
                                false,
                            );
                        } else if let Some(required_major) = missing_java {
                            show_toast(
                                &w,
                                &format!("缺少 Java {required_major}"),
                                &format!(
                                    "匯入的伺服器「{}」（MC {}）需要 Java {required_major}，請至「Java 管理」安裝。",
                                    outcome.server_name, outcome.minecraft_version
                                ),
                                ToastSeverity::Warning,
                            );
                        }
                    }
                    Err(err) => {
                        AppLogger::warn("import", format!("匯入伺服器失敗：{err}"));
                        show_toast(&w, "匯入伺服器失敗", &err.to_string(), ToastSeverity::Error);
                    }
                },
            );
        });
    }
}
