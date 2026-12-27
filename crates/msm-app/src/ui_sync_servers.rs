//! 伺服器清單、備份清單與 server.properties UI 同步函式。

use msm_core::{JavaDetectorPort, ServerRegistryPort};

use crate::*;

pub(crate) fn refresh_server_list(
    window: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    preferred_selection: Option<&str>,
) -> Option<msm_app::server_pages::ServerSummaryRow> {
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
            let store = ServerRegistryStore::new(&root);
            let list = match list_servers_with_size_cache(&user_dir, &root, &cache.borrow()) {
                Ok(list) => list,
                Err(err) => {
                    show_toast(
                        window,
                        "讀取伺服器清單失敗",
                        &err.to_string(),
                        ToastSeverity::Error,
                    );
                    Vec::new()
                }
            };
            if let Some(warn_msg) = store.take_last_warning() {
                show_toast(
                    window,
                    "伺服器清單損毀警告",
                    &warn_msg,
                    ToastSeverity::Error,
                );
            }
            list
        })
    };
    let running_count = rows.iter().filter(|r| r.is_running).count();
    state
        .borrow_mut()
        .set_cached_counts(rows.len(), running_count);
    window.set_server_count(rows.len() as i32);
    window.set_running_count(running_count as i32);

    let ui_items: Vec<UiServerItem> = rows.iter().map(to_ui_server_item).collect();
    let existing_model = window.get_server_items();
    if existing_model.row_count() == ui_items.len() {
        for (i, item) in ui_items.into_iter().enumerate() {
            if existing_model.row_data(i).as_ref() != Some(&item) {
                existing_model.set_row_data(i, item);
            }
        }
    } else {
        window.set_server_items(to_model(ui_items));
    }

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
            let _reset = AtomicFlagGuard(&SERVER_SIZE_SCAN_IN_FLIGHT);
            let computed: Vec<(String, String)> = paths_to_measure
                .into_iter()
                .map(|(key, dir)| {
                    let label = msm_infra::servers::format_size_bytes(
                        msm_infra::servers::calculate_directory_size_bytes(&dir),
                    );
                    (key, label)
                })
                .collect();
            let _ = slint::invoke_from_event_loop(move || {
                SERVER_SIZE_CACHE.with(|cache| {
                    let mut map = cache.borrow_mut();
                    for (k, v) in &computed {
                        if map.len() >= 256
                            && !map.contains_key(k)
                            && let Some(evict) = map.keys().next().cloned()
                        {
                            map.remove(&evict);
                        }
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

    // 背景更新 Java 偵測快取與執行中孤兒名稱（避免在 UI 主執行緒呼叫 java.exe -version 或 find_orphans）
    if !root.as_os_str().is_empty()
        && !SERVER_RUNTIME_REFRESH_IN_FLIGHT.swap(true, std::sync::atomic::Ordering::AcqRel)
    {
        let user_bg = user_dir.clone();
        let root_bg = root.clone();
        let weak_rt = window.as_weak();
        std::thread::spawn(move || {
            let _reset = AtomicFlagGuard(&SERVER_RUNTIME_REFRESH_IN_FLIGHT);
            let cache_dir = user_bg.join("Cache").join("versions");
            let javas = msm_infra::JavaRuntimeDetector::with_system_defaults(cache_dir)
                .detect_all()
                .unwrap_or_default();
            let running_names: std::collections::BTreeSet<String> =
                msm_infra::RunningServerRegistry::with_win32(&user_bg)
                    .find_orphans()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|e| e.server_name.to_ascii_lowercase())
                    .collect();
            msm_app::server_pages::set_cached_running_names(running_names.clone());
            let configs = ServerRegistryStore::new(&root_bg)
                .get_all()
                .unwrap_or_default();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(w) = weak_rt.upgrade() else {
                    return;
                };
                let running_cnt = configs
                    .iter()
                    .filter(|c| running_names.contains(&c.name().as_str().to_ascii_lowercase()))
                    .count();
                w.set_running_count(running_cnt as i32);
                let current = w.get_server_items();
                for i in 0..current.row_count() {
                    if let Some(mut item) = current.row_data(i) {
                        let key = item.name.as_str().to_ascii_lowercase();
                        let now_running = running_names.contains(&key);
                        let mut changed = item.is_running != now_running;
                        if changed {
                            item.is_running = now_running;
                        }
                        if let Some(cfg) = configs
                            .iter()
                            .find(|c| c.name().as_str().eq_ignore_ascii_case(item.name.as_str()))
                        {
                            let req =
                                msm_app::server_pages::resolve_required_java_major_cached_only(
                                    &user_bg,
                                    cfg.minecraft_version().as_str(),
                                );
                            let custom_java = cfg.java_path().trim();
                            let (ready, label) = if !custom_java.is_empty() {
                                if Path::new(custom_java).is_file() {
                                    (
                                        true,
                                        req.map_or_else(
                                            || "已自訂 Java".to_owned(),
                                            |r| format!("Java {r}（已自訂）"),
                                        ),
                                    )
                                } else {
                                    (false, "自訂 Java 路徑不存在".to_owned())
                                }
                            } else if let Some(r) = req {
                                if javas.iter().any(|rt| {
                                    rt.major_version == r && Path::new(&rt.path).is_file()
                                }) {
                                    (true, format!("Java {r} 已就緒"))
                                } else {
                                    (false, format!("缺少 Java {r}"))
                                }
                            } else {
                                (true, "Java 需求未快取".to_owned())
                            };
                            if item.java_ready != ready || item.java_status_label.as_str() != label
                            {
                                item.java_ready = ready;
                                item.java_status_label = label.into();
                                changed = true;
                            }
                        }
                        if changed {
                            current.set_row_data(i, item);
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
        window.set_edit_eula_accepted(msm_infra::loaders::is_eula_accepted(Path::new(&row.path)));

        let props = match load_properties_text(Path::new(&row.path)) {
            Ok(text) => text,
            Err(err) => {
                show_toast(
                    window,
                    "讀取 server.properties 失敗",
                    &format!("{}：{err}", row.name),
                    ToastSeverity::Warning,
                );
                String::new()
            }
        };
        apply_visual_properties_to_ui(window, &props);
        window.set_properties_text(props.into());
        refresh_edit_jvm_preview(
            window,
            user_dir.clone(),
            row.name.clone(),
            row.minecraft_version.clone(),
            row.java_path.clone(),
            row.memory_max_mb,
        );
        let interval_hours = row.backup_interval_hours;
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
        Some(row.clone())
    } else {
        window.set_selected_server_name("".into());
        window.set_selected_server_path("".into());
        window.set_selected_server_status("".into());
        window.set_edit_eula_accepted(false);
        window.set_properties_text("".into());
        window.set_backup_files(to_empty_model::<SharedString>());
        window.set_backup_sizes(to_empty_model::<SharedString>());
        window.set_backup_created_times(to_empty_model::<SharedString>());
        window.set_selected_backup_file("".into());
        None
    }
}

fn refresh_edit_jvm_preview(
    window: &MainWindow,
    user_dir: PathBuf,
    server_name: String,
    mc_ver: String,
    java_path: String,
    mem_max: u32,
) {
    let edit_gen = EDIT_JVM_PREVIEW_GEN.with(|g| {
        let next = g.get().wrapping_add(1);
        g.set(next);
        next
    });
    if EDIT_JVM_PREVIEW_IN_FLIGHT.swap(true, std::sync::atomic::Ordering::AcqRel) {
        EDIT_JVM_PREVIEW_PENDING.store(true, std::sync::atomic::Ordering::Release);
        return;
    }
    EDIT_JVM_PREVIEW_PENDING.store(false, std::sync::atomic::Ordering::Release);
    let weak_edit_preview = window.as_weak();
    let weak_rerun = window.as_weak();
    let user_rerun = user_dir.clone();
    std::thread::spawn(move || {
        let _reset = AtomicFlagGuard(&EDIT_JVM_PREVIEW_IN_FLIGHT);
        let (_, edit_preview) =
            preview_java_and_recommended_jvm(&user_dir, &mc_ver, &java_path, mem_max, 0);
        let _ = slint::invoke_from_event_loop(move || {
            let _reset = _reset;
            if EDIT_JVM_PREVIEW_GEN.with(|g| g.get()) == edit_gen
                && let Some(w) = weak_edit_preview.upgrade()
                && w.get_selected_server_name().as_str() == server_name
            {
                w.set_edit_recommended_jvm_preview(edit_preview.into());
            }
            drop(_reset);
            if EDIT_JVM_PREVIEW_PENDING.swap(false, std::sync::atomic::Ordering::AcqRel)
                && let Some(w) = weak_rerun.upgrade()
            {
                let latest_name = w.get_selected_server_name().to_string();
                let latest_java = w.get_edit_java_path().to_string();
                let latest_mem = w.get_edit_memory_max().parse::<u32>().unwrap_or(0);
                let latest_mc = w
                    .get_server_items()
                    .iter()
                    .find(|i| i.name.as_str() == latest_name)
                    .map(|i| i.mc_version.to_string())
                    .unwrap_or_default();
                if !latest_name.is_empty() && !latest_mc.is_empty() {
                    refresh_edit_jvm_preview(
                        &w,
                        user_rerun,
                        latest_name,
                        latest_mc,
                        latest_java,
                        latest_mem,
                    );
                }
            }
        });
    });
}

pub(crate) fn refresh_backups_for(
    window: &MainWindow,
    root: &Path,
    user_dir: &Path,
    server_name: &str,
) {
    let weak = window.as_weak();
    let root_bg = root.to_path_buf();
    let user_bg = user_dir.to_path_buf();
    let server_bg = server_name.to_owned();
    if BACKUP_LIST_IN_FLIGHT.swap(true, std::sync::atomic::Ordering::AcqRel) {
        BACKUP_LIST_PENDING.store(true, std::sync::atomic::Ordering::Release);
        return;
    }
    BACKUP_LIST_PENDING.store(false, std::sync::atomic::Ordering::Release);
    let backup_gen = BACKUP_LIST_GEN.with(|g| {
        let next = g.get().wrapping_add(1);
        g.set(next);
        next
    });
    let weak_rerun = window.as_weak();
    let root_rerun = root.to_path_buf();
    let user_rerun = user_dir.to_path_buf();
    std::thread::spawn(move || {
        let entries_res =
            msm_app::server_pages::list_server_backup_entries(&root_bg, &user_bg, &server_bg);
        let _ = slint::invoke_from_event_loop(move || {
            let _reset = AtomicFlagGuard(&BACKUP_LIST_IN_FLIGHT);
            if BACKUP_LIST_GEN.with(|g| g.get()) == backup_gen
                && let Some(w) = weak.upgrade()
                && w.get_selected_server_name().as_str() == server_bg
            {
                let entries = match entries_res {
                    Ok(list) => list,
                    Err(err) => {
                        show_toast(
                            &w,
                            "讀取備份清單失敗",
                            &format!("{server_bg}：{err}"),
                            ToastSeverity::Warning,
                        );
                        Vec::new()
                    }
                };
                let files: Vec<String> = entries.iter().map(|e| e.file_name.clone()).collect();
                let sizes: Vec<String> = entries.iter().map(|e| e.size_text.clone()).collect();
                let created_times: Vec<String> =
                    entries.iter().map(|e| e.created_text.clone()).collect();
                let current = w.get_selected_backup_file().to_string();
                if current.is_empty() || !files.iter().any(|f| f == &current) {
                    w.set_selected_backup_file(files.first().cloned().unwrap_or_default().into());
                }
                w.set_backup_files(to_string_model(&files));
                w.set_backup_sizes(to_string_model(&sizes));
                w.set_backup_created_times(to_string_model(&created_times));
            }
            drop(_reset);
            if BACKUP_LIST_PENDING.swap(false, std::sync::atomic::Ordering::AcqRel)
                && let Some(w) = weak_rerun.upgrade()
            {
                let latest = w.get_selected_server_name().to_string();
                if !latest.is_empty() {
                    refresh_backups_for(&w, &root_rerun, &user_rerun, &latest);
                }
            }
        });
    });
}

pub(crate) fn apply_visual_properties_to_ui(window: &MainWindow, raw_text: &str) {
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

thread_local! {
    pub(crate) static ADVANCED_PROPS_CACHE: RefCell<Vec<AdvancedPropertyEntry>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn sync_advanced_properties_model(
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
        .map(|e| {
            let mut desc = e.description.clone();
            if e.control_kind == 1 && !desc.contains("true") && !desc.contains("false") {
                desc.push_str("（選項：true / false）");
            } else if e.control_kind == 2 && !e.options.is_empty() && !desc.contains("選項：") {
                desc.push_str(&format!("（選項：{}）", e.options.join(" / ")));
            }
            UiAdvancedPropertyItem {
                key: e.key.clone().into(),
                category: e.category.clone().into(),
                description: desc.into(),
                value: e.value.clone().into(),
                control_kind: e.control_kind,
                bool_value: e.bool_value,
                options: to_string_model(&e.options),
                option_index: e.option_index,
            }
        })
        .collect();
    window.set_manage_advanced_properties(to_model(rows));
}
