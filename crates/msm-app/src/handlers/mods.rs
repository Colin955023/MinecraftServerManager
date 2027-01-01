use crate::*;

thread_local! {
    static MODRINTH_SEARCH_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static MODS_UPDATE_CANDIDATES_CACHE: RefCell<(String, Vec<msm_app::mods_page::ModUpdateCandidate>)> =
        const { RefCell::new((String::new(), Vec::new())) };
    static MODS_FILTER_DEBOUNCE_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn target_content_kind(w: &MainWindow, root: &Path) -> msm_domain::ContentKind {
    let srv = w.get_mods_target_server().to_string();
    ServerRegistryStore::new(root)
        .find_by_str(&srv)
        .ok()
        .flatten()
        .map(|c| c.loader_type().content_kind())
        .unwrap_or(msm_domain::ContentKind::Mod)
}

fn target_content_term(
    w: &MainWindow,
    root: &Path,
    lang: msm_app::i18n::UiLanguage,
) -> &'static str {
    msm_app::i18n::content_term(target_content_kind(w, root), lang)
}

fn plural_content(
    kind: msm_domain::ContentKind,
    count: usize,
    lang: msm_app::i18n::UiLanguage,
) -> String {
    match kind {
        msm_domain::ContentKind::Mod => lang.plural(count, "個模組", "mod", "mods"),
        msm_domain::ContentKind::Plugin => lang.plural(count, "個外掛", "plugin", "plugins"),
    }
}

pub(crate) fn register(ctx: &super::AppContext<'_>) {
    register_local_mods_callbacks(ctx);
    register_install_queue_callbacks(ctx);
    register_modrinth_search_callbacks(ctx);
    register_modrinth_update_callbacks(ctx);
}

fn register_local_mods_callbacks(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;
    let mods_queue = ctx.mods_queue;
    let mods_keyword = ctx.mods_keyword;
    let pending_confirm = ctx.pending_confirm;

    {
        let state_ms = state.clone();
        let q_ms = mods_queue.clone();
        let kw_ms = mods_keyword.clone();
        let weak_ms = window.as_weak();
        window.on_mods_select_server_requested(move |name| {
            if let Some(w) = weak_ms.upgrade() {
                refresh_mods_ui(&w, &state_ms, &q_ms, &kw_ms, Some(name.as_str()));
            }
        });
    }
    {
        let state_mr = state.clone();
        let q_mr = mods_queue.clone();
        let kw_mr = mods_keyword.clone();
        let weak_mr = window.as_weak();
        window.on_mods_refresh_requested(move || {
            if let Some(w) = weak_mr.upgrade() {
                refresh_mods_ui(&w, &state_mr, &q_mr, &kw_mr, None);
            }
        });
    }
    {
        let weak_md = window.as_weak();
        window.on_mods_open_dir_requested(move || {
            let Some(w) = weak_md.upgrade() else {
                return;
            };
            let dir = w.get_mods_content_dir().to_string();
            if dir.is_empty() {
                return;
            }
            open_dir_with_toast(&w, Path::new(&dir));
        });
    }
    {
        let state_mf = state.clone();
        let q_mf = mods_queue.clone();
        let kw_mf = mods_keyword.clone();
        let weak_mf = window.as_weak();
        window.on_mods_filter_changed(move |keyword| {
            *kw_mf.borrow_mut() = keyword.to_string();
            let debounce_gen = MODS_FILTER_DEBOUNCE_GEN.with(|cell| {
                let next = cell.get().wrapping_add(1);
                cell.set(next);
                next
            });
            let state_cb = state_mf.clone();
            let q_cb = q_mf.clone();
            let kw_cb = kw_mf.clone();
            let weak_cb = weak_mf.clone();
            Timer::single_shot(Duration::from_millis(100), move || {
                let cur = MODS_FILTER_DEBOUNCE_GEN.with(|cell| cell.get());
                if cur != debounce_gen {
                    return;
                }
                if let Some(w) = weak_cb.upgrade() {
                    let status_idx = w.get_mods_status_filter_index();
                    refresh_mods_ui_filtered_inner(
                        &w, &state_cb, &q_cb, &kw_cb, status_idx, None, true,
                    );
                }
            });
        });
    }
    {
        let state_mt = state.clone();
        let q_mt = mods_queue.clone();
        let kw_mt = mods_keyword.clone();
        let weak_mt = window.as_weak();
        window.on_mods_toggle_requested(move |file_name| {
            let Some(w) = weak_mt.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let dir = w.get_mods_content_dir().to_string();
            match toggle_server_mod(Path::new(&dir), file_name.as_str()) {
                Ok(_) => {
                    refresh_mods_ui(&w, &state_mt, &q_mt, &kw_mt, None);
                }
                Err(err) => {
                    let detail = msm_app::i18n::format_core_error(&err, lang);
                    show_toast(
                        &w,
                        lang.tr("切換狀態失敗", "Failed to toggle state"),
                        &detail,
                        ToastSeverity::Error,
                    );
                }
            }
        });
    }
    {
        let state_mdel = state.clone();
        let confirm_mdel = pending_confirm.clone();
        let weak_mdel = window.as_weak();
        window.on_mods_delete_selected_requested(move || {
            let Some(w) = weak_mdel.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let dir = w.get_mods_content_dir().to_string();
            if dir.is_empty() {
                return;
            }
            let srv = w.get_mods_target_server().to_string();
            let root = state_mdel.borrow().servers_root_path();
            let kind = target_content_kind(&w, &root);
            let term = msm_app::i18n::content_term(kind, lang);
            let selected_keys: Vec<String> =
                SELECTED_MOD_FILES.with(|slot| slot.borrow().1.iter().cloned().collect());
            if selected_keys.is_empty() {
                let (title, msg) = if lang.is_english() {
                    let lower = term.to_ascii_lowercase();
                    (
                        format!("No {lower} selected"),
                        format!("Select at least one {lower} to delete."),
                    )
                } else {
                    (
                        format!("未勾選{term}"),
                        format!("請先勾選至少一個要刪除的{term}。"),
                    )
                };
                show_toast(&w, &title, &msg, ToastSeverity::Warning);
                return;
            }
            let server_key = srv.to_ascii_lowercase();
            let mut original_names: HashMap<String, String> = HashMap::new();
            MODS_LIST_CACHE.with(|slot| {
                if let Some((k, _, all_mods)) = slot.borrow().as_ref()
                    && k == &server_key
                {
                    for m in all_mods {
                        original_names
                            .insert(m.file_name.to_ascii_lowercase(), m.file_name.clone());
                    }
                }
            });
            if original_names.is_empty() {
                let visible_model = w.get_mods_items();
                for i in 0..visible_model.row_count() {
                    if let Some(row) = visible_model.row_data(i) {
                        let name = row.file_name.to_string();
                        original_names.insert(name.to_ascii_lowercase(), name);
                    }
                }
            }
            let mut file_names: Vec<String> = selected_keys
                .into_iter()
                .map(|key| original_names.get(&key).cloned().unwrap_or(key))
                .collect();
            file_names.sort_unstable();
            let msg = if file_names.len() == 1 {
                if lang.is_english() {
                    format!(
                        "Permanently delete {} \"{}\"?",
                        term.to_ascii_lowercase(),
                        file_names[0]
                    )
                } else {
                    format!("確定要永久刪除{term}「{}」嗎？", file_names[0])
                }
            } else {
                let preview = file_names
                    .iter()
                    .take(5)
                    .map(|n| format!("• {n}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                let suffix = if file_names.len() > 5 {
                    if lang.is_english() {
                        format!("\n... and {} total", file_names.len())
                    } else {
                        format!("\n… 等 {} 項", file_names.len())
                    }
                } else {
                    String::new()
                };
                if lang.is_english() {
                    format!(
                        "Permanently delete {} selected?\n\n{preview}{suffix}",
                        plural_content(kind, file_names.len(), lang)
                    )
                } else {
                    format!(
                        "確定要永久刪除已勾選的 {} 個{term}嗎？\n\n{preview}{suffix}",
                        file_names.len()
                    )
                }
            };
            *confirm_mdel.borrow_mut() = Some(PendingConfirmAction::DeleteMods {
                dir: PathBuf::from(dir),
                file_names,
            });
            let title = if lang.is_english() {
                format!("Confirm Delete {term}")
            } else {
                format!("刪除{term}確認")
            };
            show_confirm(&w, &title, &msg, lang.tr("確認刪除", "Delete"), true);
        });
    }
    {
        let state_me = state.clone();
        let confirm_me = pending_confirm.clone();
        let weak_me = window.as_weak();
        window.on_mods_export_requested(move |fmt_idx| {
            let Some(w) = weak_me.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let srv = w.get_mods_target_server().to_string();
            let root = state_me.borrow().servers_root_path();
            let format = match ModListExportFormat::from_index(fmt_idx) {
                Ok(f) => f,
                Err(err) => {
                    let detail = msm_app::i18n::format_core_error(&err, lang);
                    show_toast(
                        &w,
                        lang.tr("匯出失敗", "Export failed"),
                        &detail,
                        ToastSeverity::Error,
                    );
                    return;
                }
            };
            let term = target_content_term(&w, &root, lang);
            let hwnd = window_hwnd(&w).unwrap_or(0);
            let default_name = format!("{srv}_mods.{}", format.extension());
            let dialog_title = if lang.is_english() {
                format!("Export {term} List")
            } else {
                format!("匯出{term}清單")
            };
            let Some(out_file) = pick_save_file(
                hwnd,
                &dialog_title,
                &default_name,
                &[format.dialog_filter_for_language(lang.is_english())],
            ) else {
                return;
            };
            let root_bg = root;
            let srv_bg = srv;
            let out_bg = out_file;
            let confirm_done = confirm_me.clone();
            let busy = if lang.is_english() {
                format!("Exporting {} list...", term.to_ascii_lowercase())
            } else {
                format!("正在匯出{term}清單...")
            };
            spawn_ui_task(
                &w,
                &busy,
                move || export_server_mods_to_file(&root_bg, &srv_bg, fmt_idx, &out_bg),
                move |w, res| {
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok(path) => {
                            AppLogger::info(
                                "mods",
                                format!("Exported list to: {}", path.display()),
                            );
                            if !w.get_confirm_visible() && confirm_done.borrow().is_none() {
                                let prompt = if lang.is_english() {
                                    format!(
                                        "List exported to:\n{}\n\nOpen the file now?",
                                        path.display()
                                    )
                                } else {
                                    format!(
                                        "已匯出清單至：\n{}\n\n是否立即開啟檔案？",
                                        path.display()
                                    )
                                };
                                *confirm_done.borrow_mut() =
                                    Some(PendingConfirmAction::OpenExportedFile { path });
                                show_confirm(
                                    &w,
                                    lang.tr("匯出完成", "Export complete"),
                                    &prompt,
                                    lang.tr("立即開啟", "Open Now"),
                                    false,
                                );
                            } else {
                                let msg = if lang.is_english() {
                                    format!("List exported to: {}", path.display())
                                } else {
                                    format!("已匯出清單至：{}", path.display())
                                };
                                show_toast(
                                    &w,
                                    lang.tr("匯出完成", "Export complete"),
                                    &msg,
                                    ToastSeverity::Success,
                                );
                            }
                        }
                        Err(err) => {
                            AppLogger::warn("mods", format!("Failed to export list: {err}"));
                            let detail = msm_app::i18n::format_core_error(&err, lang);
                            show_toast(
                                &w,
                                lang.tr("匯出失敗", "Export failed"),
                                &detail,
                                ToastSeverity::Error,
                            );
                        }
                    }
                },
            );
        });
    }
    {
        let state_sf = state.clone();
        let q_sf = mods_queue.clone();
        let kw_sf = mods_keyword.clone();
        let weak_sf = window.as_weak();
        window.on_mods_status_filter_changed(move |idx| {
            if let Some(w) = weak_sf.upgrade() {
                refresh_mods_ui_filtered(&w, &state_sf, &q_sf, &kw_sf, idx, None);
            }
        });
    }
    {
        let weak_msel = window.as_weak();
        window.on_mods_toggle_selected_requested(move |file_name, checked| {
            let Some(w) = weak_msel.upgrade() else {
                return;
            };
            let key = file_name.to_string().to_ascii_lowercase();
            let updated_count = SELECTED_MOD_FILES.with(|slot| {
                let mut guard = slot.borrow_mut();
                if checked {
                    guard.1.insert(key.clone());
                } else {
                    guard.1.remove(&key);
                }
                guard.1.len() as i32
            });
            MODS_ITEMS_MODEL.with(|m_slot| {
                let guard = m_slot.borrow();
                let Some(model) = guard.as_ref() else {
                    return;
                };
                for i in 0..model.row_count() {
                    if let Some(mut row) = model.row_data(i)
                        && row.file_name.eq_ignore_ascii_case(file_name.as_str())
                    {
                        row.selected = checked;
                        model.set_row_data(i, row);
                        break;
                    }
                }
            });
            w.set_mods_selected_count(updated_count);
        });
    }
    {
        let weak_mall = window.as_weak();
        window.on_mods_select_all_requested(move |select_all| {
            let Some(w) = weak_mall.upgrade() else {
                return;
            };
            let srv = w.get_mods_target_server().to_string();
            let updated_count = MODS_ITEMS_MODEL.with(|m_slot| {
                let guard = m_slot.borrow();
                let Some(model) = guard.as_ref() else {
                    return 0i32;
                };
                let mut selected_keys = std::collections::HashSet::new();
                let mut count = 0i32;
                for i in 0..model.row_count() {
                    if let Some(mut row) = model.row_data(i) {
                        if row.selected != select_all {
                            row.selected = select_all;
                            model.set_row_data(i, row.clone());
                        }
                        if select_all {
                            selected_keys.insert(row.file_name.to_string().to_ascii_lowercase());
                            count += 1;
                        }
                    }
                }
                SELECTED_MOD_FILES.with(|slot| {
                    let mut sel = slot.borrow_mut();
                    sel.0 = srv.to_ascii_lowercase();
                    sel.1 = selected_keys;
                });
                count
            });
            w.set_mods_selected_count(updated_count);
        });
    }
    {
        let state_bt = state.clone();
        let q_bt = mods_queue.clone();
        let kw_bt = mods_keyword.clone();
        let weak_bt = window.as_weak();
        window.on_mods_batch_toggle_requested(move |enable| {
            let Some(w) = weak_bt.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let content_dir = w.get_mods_content_dir().to_string();
            if content_dir.is_empty() {
                return;
            }
            let state_done = state_bt.clone();
            let q_done = q_bt.clone();
            let kw_done = kw_bt.clone();
            let busy = if enable {
                lang.tr("正在批次啟用項目...", "Enabling all items...")
            } else {
                lang.tr("正在批次停用項目...", "Disabling all items...")
            };
            spawn_ui_task(
                &w,
                busy,
                move || batch_set_mods_enabled(Path::new(&content_dir), enable),
                move |w, res| {
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok((changed, failed)) => {
                            refresh_mods_ui(&w, &state_done, &q_done, &kw_done, None);
                            if !failed.is_empty() {
                                let names: Vec<&str> =
                                    failed.iter().take(3).map(|(n, _)| n.as_str()).collect();
                                let sep = lang.list_sep();
                                let (title, msg) = if lang.is_english() {
                                    let verb = if enable { "Enabled" } else { "Disabled" };
                                    let t = if enable {
                                        "Batch enable partially failed"
                                    } else {
                                        "Batch disable partially failed"
                                    };
                                    (
                                        t,
                                        format!(
                                            "{verb} {}, but {} failed ({}). Check if files are in use.",
                                            lang.plural(changed, "項", "item", "items"),
                                            failed.len(),
                                            names.join(sep)
                                        ),
                                    )
                                } else {
                                    let action = if enable { "啟用" } else { "停用" };
                                    (
                                        if enable {
                                            "批次啟用部分失敗"
                                        } else {
                                            "批次停用部分失敗"
                                        },
                                        format!(
                                            "已{action} {changed} 項，但有 {} 項失敗（{}）。請確認檔案是否被佔用。",
                                            failed.len(),
                                            names.join(sep)
                                        ),
                                    )
                                };
                                show_toast(&w, title, &msg, ToastSeverity::Warning);
                            }
                        }
                        Err(err) => {
                            let detail = msm_app::i18n::format_core_error(&err, lang);
                            show_toast(
                                &w,
                                lang.tr("批次切換失敗", "Batch toggle failed"),
                                &detail,
                                ToastSeverity::Error,
                            );
                        }
                    }
                },
            );
        });
    }
    {
        let weak_rv = window.as_weak();
        window.on_mods_reveal_mod_requested(move |file_name| {
            let Some(w) = weak_rv.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let dir = w.get_mods_content_dir().to_string();
            let safe_name = match msm_infra::fs::SafeFileSystem::sanitize_single_file_name(
                file_name.as_str(),
            ) {
                Ok(name) => name,
                Err(err) => {
                    AppLogger::warn_with_detail("mods", "Rejected unsafe mod file name", &err);
                    let detail = msm_app::i18n::format_core_error(&err, lang);
                    show_toast(
                        &w,
                        lang.tr("開啟失敗", "Failed to open"),
                        &detail,
                        ToastSeverity::Warning,
                    );
                    return;
                }
            };
            let path = PathBuf::from(dir).join(safe_name);
            if let Err(err) = crate::ui_helpers::reveal_file_in_explorer(&path) {
                AppLogger::warn("mods", &err);
                show_toast(
                    &w,
                    lang.tr("開啟失敗", "Failed to open"),
                    &err,
                    ToastSeverity::Warning,
                );
            }
        });
    }
    {
        let weak_cp = window.as_weak();
        window.on_mods_copy_mod_info_requested(move |file_name| {
            let Some(w) = weak_cp.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let Some(row) = find_mod_row_by_file_name(file_name.as_str()) else {
                return;
            };
            let info = if lang.is_english() {
                format!(
                    "Name: {}\nVersion: {}\nID: {}\nAuthors: {}\nFile: {}\nLoader: {}\nSize: {}\nDescription: {}",
                    row.name,
                    row.version,
                    row.mod_id,
                    row.authors,
                    row.file_name,
                    row.loader_hint,
                    row.size_label,
                    row.description
                )
            } else {
                format!(
                    "名稱：{}\n版本：{}\nID：{}\n作者：{}\n檔名：{}\n載入器：{}\n大小：{}\n描述：{}",
                    row.name,
                    row.version,
                    row.mod_id,
                    row.authors,
                    row.file_name,
                    row.loader_hint,
                    row.size_label,
                    row.description
                )
            };
            if copy_text_to_clipboard(&info) {
                let is_plugins = w
                    .get_mods_content_dir()
                    .as_str()
                    .to_ascii_lowercase()
                    .ends_with("plugins");
                let msg = if lang.is_english() {
                    let kind = if is_plugins { "plugin" } else { "mod" };
                    format!("Copied {kind} details for \"{}\"", row.name)
                } else {
                    let term = if is_plugins { "外掛" } else { "模組" };
                    format!("已複製「{}」{term}資訊", row.name)
                };
                show_toast(&w, lang.tr("已複製", "Copied"), &msg, ToastSeverity::Info);
            } else {
                AppLogger::warn("mods", "Failed to write to system clipboard");
                show_toast(
                    &w,
                    lang.tr("複製失敗", "Copy failed"),
                    lang.tr("無法寫入系統剪貼簿", "Unable to write to system clipboard"),
                    ToastSeverity::Warning,
                );
            }
        });
    }
    {
        let state_op = state.clone();
        let weak_op = window.as_weak();
        window.on_mods_open_mod_page_requested(move |file_name| {
            let Some(w) = weak_op.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let Some(row) = find_mod_row_by_file_name(file_name.as_str()) else {
                return;
            };
            let srv = w.get_mods_target_server().to_string();
            let root = state_op.borrow().servers_root_path();
            let fname = file_name.to_string();
            let fallback_name = row.name.to_string();
            spawn_ui_task(
                &w,
                lang.tr(
                    "正在查詢 Modrinth 專案頁面...",
                    "Looking up Modrinth project page...",
                ),
                move || {
                    msm_app::mods_page::resolve_modrinth_project_url(
                        &root,
                        &srv,
                        &fname,
                        &fallback_name,
                    )
                },
                |w, (url, is_direct)| {
                    let lang = msm_app::i18n::active_language();
                    if !is_direct {
                        show_toast(
                            &w,
                            lang.tr("查無直接專案對應", "No exact project match"),
                            lang.tr(
                                "已改為開啟 Modrinth 搜尋頁面。",
                                "Opened the Modrinth search page instead.",
                            ),
                            ToastSeverity::Info,
                        );
                    }
                    w.invoke_open_url_requested(url.into());
                },
            );
        });
    }
}

fn register_install_queue_callbacks(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;
    let mods_queue = ctx.mods_queue;
    let mods_keyword = ctx.mods_keyword;

    {
        let state_mq = state.clone();
        let q_enq = mods_queue.clone();
        let kw_enq = mods_keyword.clone();
        let weak_enq = window.as_weak();
        window.on_mods_enqueue_jar_requested(move |raw_path| {
            let Some(w) = weak_enq.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let trimmed = raw_path.trim();
            let enq_res = q_enq.borrow_mut().enqueue_local_jar(Path::new(trimmed));
            match enq_res {
                Ok(_) => {
                    w.set_mods_local_jar_input("".into());
                    refresh_mods_ui(&w, &state_mq, &q_enq, &kw_enq, None);
                    trigger_queue_compat_check(&w, &state_mq, &q_enq, &kw_enq);
                }
                Err(err) => {
                    let detail = msm_app::i18n::format_core_error(&err, lang);
                    show_toast(
                        &w,
                        lang.tr("加入佇列失敗", "Failed to add to queue"),
                        &detail,
                        ToastSeverity::Warning,
                    );
                }
            }
        });
    }
    {
        let state_run = state.clone();
        let q_run = mods_queue.clone();
        let kw_run = mods_keyword.clone();
        let weak_run = window.as_weak();
        window.on_mods_run_queue_requested(move || {
            let Some(w) = weak_run.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let srv = w.get_mods_target_server().to_string();
            if srv.trim().is_empty() {
                show_toast(
                    &w,
                    lang.tr("無法執行安裝佇列", "Cannot run install queue"),
                    lang.tr("請先選擇目標伺服器。", "Select a target server first."),
                    ToastSeverity::Warning,
                );
                return;
            }
            let Some(queue_reset) = BG_TASKS.mods_queue.try_acquire() else {
                show_toast(
                    &w,
                    lang.tr("佇列執行中", "Queue already running"),
                    lang.tr(
                        "已有安裝佇列正在執行，請稍候完成後再試。",
                        "An install queue is already running. Please wait until it finishes.",
                    ),
                    ToastSeverity::Warning,
                );
                return;
            };
            let root = state_run.borrow().servers_root_path();
            let pending = q_run.borrow().snapshot_full_pending_items();
            let state_done = state_run.clone();
            let q_done = q_run.clone();
            let kw_done = kw_run.clone();
            let queue_term = target_content_term(&w, &root, lang);
            let srv_label = srv.clone();
            let weak_prog = w.as_weak();
            let busy = if lang.is_english() {
                format!(
                    "Running {} install queue for \"{srv_label}\"...",
                    queue_term.to_ascii_lowercase()
                )
            } else {
                format!("正在為「{srv_label}」執行{queue_term}安裝佇列...")
            };
            spawn_ui_task(
                &w,
                &busy,
                move || {
                    let res = msm_app::mods_page::process_mixed_queue_snapshot(
                        &root,
                        &srv,
                        &pending,
                        |done, total, item_name| {
                            let pct = (done.saturating_mul(100))
                                .checked_div(total)
                                .map_or(0, |v| v.min(100) as i32);
                            let cur_lang = msm_app::i18n::active_language();
                            let msg = if cur_lang.is_english() {
                                format!("Processed {done} / {total}: {item_name}")
                            } else {
                                format!("已處理 {done} / {total}：{item_name}")
                            };
                            let w_cb = weak_prog.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(win) = w_cb.upgrade() {
                                    win.set_busy_progress(pct);
                                    win.set_busy_message(msg.into());
                                }
                            });
                        },
                    );
                    (res, queue_reset)
                },
                move |w, (res, _queue_reset)| {
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok((count, outcomes)) => {
                            q_done.borrow_mut().apply_item_outcomes(&outcomes);
                            refresh_mods_ui(&w, &state_done, &q_done, &kw_done, None);
                            let failed = outcomes
                                .iter()
                                .filter(|(_, st, _)| {
                                    *st == msm_app::mods_page::QueueItemStatus::Failed
                                })
                                .count();
                            if failed > 0 {
                                AppLogger::warn(
                                    "mods",
                                    format!(
                                        "Queue install completed with failures: installed={count}, failed={failed}"
                                    ),
                                );
                                let msg = if lang.is_english() {
                                    format!(
                                        "Installed {count}, failed {failed}. Check the error details below."
                                    )
                                } else {
                                    format!(
                                        "成功安裝 {count} 個，失敗 {failed} 個；請檢視下方失敗項目的錯誤訊息。"
                                    )
                                };
                                show_toast(
                                    &w,
                                    if count == 0 {
                                        lang.tr("佇列安裝失敗", "Queue install failed")
                                    } else {
                                        lang.tr("佇列部分安裝失敗", "Queue partially failed")
                                    },
                                    &msg,
                                    if count == 0 {
                                        ToastSeverity::Error
                                    } else {
                                        ToastSeverity::Warning
                                    },
                                );
                            } else {
                                w.set_mods_compatibility_warnings(to_empty_model::<SharedString>());
                                let kind = target_content_kind(
                                    &w,
                                    &state_done.borrow().servers_root_path(),
                                );
                                AppLogger::info(
                                    "mods",
                                    format!("Queue install completed: {count} item(s)"),
                                );
                                let msg = if lang.is_english() {
                                    format!("Installed {}", plural_content(kind, count, lang))
                                } else {
                                    let term = msm_app::i18n::content_term(kind, lang);
                                    format!("成功安裝 {count} 個{term}")
                                };
                                show_toast(
                                    &w,
                                    lang.tr("佇列執行完成", "Queue install complete"),
                                    &msg,
                                    ToastSeverity::Success,
                                );
                            }
                            trigger_queue_compat_check(&w, &state_done, &q_done, &kw_done);
                        }
                        Err(err) => {
                            AppLogger::warn_with_detail("mods", "Queue install failed", &err);
                            let detail = msm_app::i18n::format_core_error(&err, lang);
                            show_toast(
                                &w,
                                lang.tr("佇列執行失敗", "Queue install failed"),
                                &detail,
                                ToastSeverity::Error,
                            );
                        }
                    }
                },
            );
        });
    }
    {
        let state_clr = state.clone();
        let q_clr = mods_queue.clone();
        let kw_clr = mods_keyword.clone();
        let weak_clr = window.as_weak();
        window.on_mods_clear_queue_requested(move || {
            q_clr.borrow_mut().clear_finished();
            if let Some(w) = weak_clr.upgrade() {
                refresh_mods_ui(&w, &state_clr, &q_clr, &kw_clr, None);
            }
        });
    }
    {
        let state_rm = state.clone();
        let q_rm = mods_queue.clone();
        let kw_rm = mods_keyword.clone();
        let weak_rm = window.as_weak();
        window.on_mods_remove_queue_item_requested(move |id| {
            q_rm.borrow_mut().remove_item(id.max(0) as u64);
            if let Some(w) = weak_rm.upgrade() {
                refresh_mods_ui(&w, &state_rm, &q_rm, &kw_rm, None);
            }
        });
    }
    {
        let state_mq = state.clone();
        let q_mq = mods_queue.clone();
        let kw_mq = mods_keyword.clone();
        let weak_mq = window.as_weak();
        window.on_mods_enqueue_modrinth_requested(move |project_id, version_id, title| {
            let Some(w) = weak_mq.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let enq_res = q_mq.borrow_mut().enqueue_modrinth_project(
                project_id.as_str(),
                version_id.as_str(),
                title.as_str(),
            );
            match enq_res {
                Ok((_, replaced)) => {
                    refresh_mods_ui(&w, &state_mq, &q_mq, &kw_mq, None);
                    trigger_queue_compat_check(&w, &state_mq, &q_mq, &kw_mq);
                    let msg = if replaced {
                        if lang.is_english() {
                            format!("Replaced \"{title}\" in the queue with the selected version")
                        } else {
                            format!("已將佇列中的「{title}」替換為所選版本")
                        }
                    } else if lang.is_english() {
                        format!("Added \"{title}\" to the install queue")
                    } else {
                        format!("已將「{title}」加入安裝佇列")
                    };
                    show_toast(
                        &w,
                        lang.tr("安裝佇列已更新", "Install queue updated"),
                        &msg,
                        ToastSeverity::Info,
                    );
                }
                Err(err) => {
                    AppLogger::warn_with_detail("mods", "Failed to enqueue Modrinth project", &err);
                    let detail = msm_app::i18n::format_core_error(&err, lang);
                    show_toast(
                        &w,
                        lang.tr("加入佇列失敗", "Failed to add to queue"),
                        &detail,
                        ToastSeverity::Warning,
                    );
                }
            }
        });
    }
    {
        let state_imp = state.clone();
        let q_imp = mods_queue.clone();
        let kw_imp = mods_keyword.clone();
        let weak_imp = window.as_weak();
        window.on_mods_import_mod_list_requested(move || {
            let Some(w) = weak_imp.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let srv = w.get_mods_target_server().to_string();
            if srv.trim().is_empty() {
                show_toast(
                    &w,
                    lang.tr("無法匯入清單", "Cannot import list"),
                    lang.tr("請先選擇目標伺服器。", "Select a target server first."),
                    ToastSeverity::Warning,
                );
                return;
            }
            let hwnd = window_hwnd(&w).unwrap_or(0);
            let filters = if lang.is_english() {
                &[("Mod List (*.json;*.txt)", "*.json;*.txt")]
            } else {
                &[("模組清單 (*.json;*.txt)", "*.json;*.txt")]
            };
            let Some(list_path) = msm_win32::dialogs::pick_open_file(
                hwnd,
                lang.tr(
                    "選擇要反查加入佇列的模組清單",
                    "Select mod list to match and enqueue",
                ),
                filters,
            ) else {
                return;
            };
            let root = state_imp.borrow().servers_root_path();
            let state_done = state_imp.clone();
            let q_done = q_imp.clone();
            let kw_done = kw_imp.clone();
            spawn_ui_task(
                &w,
                lang.tr(
                    "正在依清單搜尋相容的 Modrinth 專案...",
                    "Matching compatible Modrinth projects from list...",
                ),
                move || msm_app::mods_page::lookup_mod_list_matches(&root, &srv, &list_path),
                move |w, res| {
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok((matched, unmatched)) => {
                            let mut added = 0usize;
                            {
                                let mut q = q_done.borrow_mut();
                                for (pid, vid, title) in matched {
                                    if q.enqueue_modrinth_project(&pid, &vid, &title).is_ok() {
                                        added += 1;
                                    }
                                }
                            }
                            refresh_mods_ui(&w, &state_done, &q_done, &kw_done, None);
                            if added > 0 {
                                trigger_queue_compat_check(&w, &state_done, &q_done, &kw_done);
                            }
                            let sep = lang.list_sep();
                            let msg = if unmatched.is_empty() {
                                if lang.is_english() {
                                    format!(
                                        "Matched and added {} to the install queue.",
                                        lang.plural(added, "個專案", "project", "projects")
                                    )
                                } else {
                                    format!("已找到並加入 {added} 個專案至安裝佇列。")
                                }
                            } else {
                                let preview = unmatched
                                    .iter()
                                    .take(5)
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join(sep);
                                if lang.is_english() {
                                    format!(
                                        "Added {}; {} unmatched: {preview}",
                                        lang.plural(added, "個專案", "project", "projects"),
                                        unmatched.len()
                                    )
                                } else {
                                    format!(
                                        "已加入 {added} 個專案；{} 項未找到匹配：{preview}",
                                        unmatched.len()
                                    )
                                }
                            };
                            show_toast(
                                &w,
                                lang.tr("清單反查完成", "List lookup complete"),
                                &msg,
                                if unmatched.is_empty() {
                                    ToastSeverity::Success
                                } else {
                                    ToastSeverity::Info
                                },
                            );
                        }
                        Err(err) => {
                            AppLogger::warn_with_detail("mods", "Mod list import failed", &err);
                            let detail = msm_app::i18n::format_core_error(&err, lang);
                            show_toast(
                                &w,
                                lang.tr("匯入清單失敗", "Failed to import list"),
                                &detail,
                                ToastSeverity::Warning,
                            );
                        }
                    }
                },
            );
        });
    }
}

fn register_modrinth_search_callbacks(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;
    let mods_queue = ctx.mods_queue;
    let mods_keyword = ctx.mods_keyword;

    {
        let state_msearch = state.clone();
        let weak_msearch = window.as_weak();
        window.on_mods_modrinth_search_requested(move |query| {
            let Some(w) = weak_msearch.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let srv = w.get_mods_target_server().to_string();
            let root = state_msearch.borrow().servers_root_path();
            let q_owned = query.to_string();
            w.set_mods_modrinth_sort_index(0);
            w.set_mods_modrinth_page(0);
            let req_gen = MODRINTH_SEARCH_GEN.with(|g| {
                let next = g.get().wrapping_add(1);
                g.set(next);
                next
            });
            spawn_ui_task(
                &w,
                lang.tr(
                    "正在搜尋 Modrinth 專案...",
                    "Searching Modrinth projects...",
                ),
                move || search_modrinth_paged(&root, &srv, &q_owned, 0, 0),
                move |w, res| {
                    if MODRINTH_SEARCH_GEN.with(|g| g.get()) != req_gen {
                        return;
                    }
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok(hits) => {
                            w.set_mods_modrinth_hits(to_ui_modrinth_hits(hits));
                        }
                        Err(err) => {
                            AppLogger::warn("modrinth", format!("Modrinth search failed: {err}"));
                            let detail = msm_app::i18n::format_core_error(&err, lang);
                            show_toast(
                                &w,
                                lang.tr("搜尋失敗", "Search failed"),
                                &detail,
                                ToastSeverity::Warning,
                            );
                        }
                    }
                },
            );
        });
    }
    {
        let state_minst = state.clone();
        let q_minst = mods_queue.clone();
        let kw_minst = mods_keyword.clone();
        let weak_minst = window.as_weak();
        window.on_mods_modrinth_install_requested(move |project_id, title| {
            let Some(w) = weak_minst.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let srv = w.get_mods_target_server().to_string();
            let root = state_minst.borrow().servers_root_path();
            let pid = project_id.to_string();
            let label = title.to_string();
            let channel = match w.get_mods_picker_channel_index() {
                1 => "release",
                2 => "beta",
                3 => "alpha",
                _ => "all",
            };
            let state_done = state_minst.clone();
            let q_done = q_minst.clone();
            let kw_done = kw_minst.clone();
            let weak_prog = w.as_weak();
            w.set_busy_progress(0);
            let busy = if lang.is_english() {
                format!("Downloading and installing {label}...")
            } else {
                format!("正在下載並安裝 {label}...")
            };
            spawn_ui_task(
                &w,
                &busy,
                move || {
                    install_modrinth_version_with_progress(
                        &root,
                        &srv,
                        &pid,
                        "",
                        channel,
                        |done, total, msg| {
                            let pct =
                                (done.min(total) * 100).checked_div(total).unwrap_or(100) as i32;
                            let text = msg.to_owned();
                            let w_cb = weak_prog.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(win) = w_cb.upgrade() {
                                    win.set_busy_progress(pct);
                                    win.set_busy_message(text.into());
                                }
                            });
                        },
                    )
                },
                move |w, res| {
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok((path, dep_count, failed_deps)) => {
                            refresh_mods_ui(&w, &state_done, &q_done, &kw_done, None);
                            if failed_deps.is_empty() {
                                w.set_mods_compatibility_warnings(to_empty_model::<SharedString>());
                            }
                            trigger_queue_compat_check(&w, &state_done, &q_done, &kw_done);
                            let file_label = path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            if failed_deps.is_empty() {
                                let msg = if dep_count > 0 {
                                    if lang.is_english() {
                                        format!(
                                            "{file_label} (with {} auto-installed)",
                                            lang.plural(
                                                dep_count,
                                                "項必裝相依",
                                                "required dependency",
                                                "required dependencies"
                                            )
                                        )
                                    } else {
                                        format!("{file_label}（並自動安裝 {dep_count} 項必裝相依）")
                                    }
                                } else {
                                    file_label
                                };
                                show_toast(
                                    &w,
                                    lang.tr("已安裝完成", "Installation complete"),
                                    &msg,
                                    ToastSeverity::Success,
                                );
                            } else {
                                AppLogger::warn(
                                    "modrinth",
                                    format!(
                                        "Installed {file_label} with failed dependencies: {}",
                                        failed_deps.join(", ")
                                    ),
                                );
                                let sep = lang.list_sep();
                                let msg = if lang.is_english() {
                                    format!(
                                        "{file_label} (some dependencies failed: {})",
                                        failed_deps.join(sep)
                                    )
                                } else {
                                    format!(
                                        "{file_label}（部分相依安裝失敗：{}）",
                                        failed_deps.join(sep)
                                    )
                                };
                                show_toast(
                                    &w,
                                    lang.tr(
                                        "安裝完成但相依有警告",
                                        "Installed with dependency warnings",
                                    ),
                                    &msg,
                                    ToastSeverity::Warning,
                                );
                            }
                        }
                        Err(err) => {
                            AppLogger::warn(
                                "modrinth",
                                format!("Failed to install Modrinth project: {err}"),
                            );
                            let detail = msm_app::i18n::format_core_error(&err, lang);
                            show_toast(
                                &w,
                                lang.tr("安裝失敗", "Installation failed"),
                                &detail,
                                ToastSeverity::Error,
                            );
                        }
                    }
                },
            );
        });
    }

    {
        let state_msp = state.clone();
        let weak_msp = window.as_weak();
        window.on_mods_modrinth_search_paged_requested(move |query, sort_idx, page| {
            let Some(w) = weak_msp.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let srv = w.get_mods_target_server().to_string();
            let root = state_msp.borrow().servers_root_path();
            let q_owned = query.to_string();
            let safe_page = page.max(0) as usize;
            let offset = safe_page.saturating_mul(20);
            w.set_mods_modrinth_sort_index(sort_idx);
            w.set_mods_modrinth_page(safe_page as i32);
            let req_gen = MODRINTH_SEARCH_GEN.with(|g| {
                let next = g.get().wrapping_add(1);
                g.set(next);
                next
            });
            spawn_ui_task(
                &w,
                lang.tr(
                    "正在搜尋 Modrinth 專案...",
                    "Searching Modrinth projects...",
                ),
                move || search_modrinth_paged(&root, &srv, &q_owned, sort_idx, offset),
                move |w, res| {
                    if MODRINTH_SEARCH_GEN.with(|g| g.get()) != req_gen {
                        return;
                    }
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok(hits) => {
                            w.set_mods_modrinth_hits(to_ui_modrinth_hits(hits));
                        }
                        Err(err) => {
                            AppLogger::warn("modrinth", format!("Modrinth search failed: {err}"));
                            let detail = msm_app::i18n::format_core_error(&err, lang);
                            show_toast(
                                &w,
                                lang.tr("搜尋失敗", "Search failed"),
                                &detail,
                                ToastSeverity::Warning,
                            );
                        }
                    }
                },
            );
        });
    }
    {
        let state_mpv = state.clone();
        let weak_mpv = window.as_weak();
        window.on_mods_modrinth_pick_versions_requested(move |project_id, title| {
            let Some(w) = weak_mpv.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let srv = w.get_mods_target_server().to_string();
            let root = state_mpv.borrow().servers_root_path();
            let pid = project_id.to_string();
            let title_str = title.to_string();
            let ch_idx = w.get_mods_picker_channel_index();
            let channel = match ch_idx {
                1 => "release",
                2 => "beta",
                3 => "alpha",
                _ => "all",
            };
            let busy = if lang.is_english() {
                format!("Loading compatible versions for {title_str}...")
            } else {
                format!("正在載入 {title_str} 相容版本...")
            };
            spawn_ui_task(
                &w,
                &busy,
                move || {
                    list_modrinth_project_versions_with_deps(&root, &srv, &pid, channel)
                        .map(|v| (pid, title_str, v))
                },
                |w, res| {
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok((pid, title_str, versions)) => {
                            let ui_vers: Vec<UiModrinthVersion> = versions
                                .into_iter()
                                .map(|item| {
                                    let v = item.version;
                                    UiModrinthVersion {
                                        version_id: v.id.into(),
                                        version_number: v.version_number.into(),
                                        name: v.name.into(),
                                        loaders_label: v.loaders.join(" / ").into(),
                                        dep_summary: item.dependency_summary.into(),
                                        has_conflict: item.has_conflict,
                                    }
                                })
                                .collect();
                            w.set_mods_picker_project_id(pid.into());
                            w.set_mods_picker_project_title(title_str.into());
                            w.set_mods_picker_versions(to_model(ui_vers));
                        }
                        Err(err) => {
                            let detail = msm_app::i18n::format_core_error(&err, lang);
                            show_toast(
                                &w,
                                lang.tr("載入版本失敗", "Failed to load versions"),
                                &detail,
                                ToastSeverity::Warning,
                            );
                        }
                    }
                },
            );
        });
    }
    {
        let state_miv = state.clone();
        let q_miv = mods_queue.clone();
        let kw_miv = mods_keyword.clone();
        let weak_miv = window.as_weak();
        window.on_mods_modrinth_install_version_requested(move |project_id, version_id, label| {
            let Some(w) = weak_miv.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let srv = w.get_mods_target_server().to_string();
            let root = state_miv.borrow().servers_root_path();
            let pid = project_id.to_string();
            let vid = version_id.to_string();
            let lbl = label.to_string();
            let state_done = state_miv.clone();
            let q_done = q_miv.clone();
            let kw_done = kw_miv.clone();
            let weak_prog = w.as_weak();
            w.set_busy_progress(0);
            let busy = if lang.is_english() {
                format!("Installing {lbl} and required dependencies...")
            } else {
                format!("正在安裝 {lbl} 與必要前置相依性...")
            };
            spawn_ui_task(
                &w,
                &busy,
                move || {
                    install_modrinth_version_with_progress(
                        &root,
                        &srv,
                        &pid,
                        &vid,
                        "all",
                        |done, total, msg| {
                            let pct =
                                (done.min(total) * 100).checked_div(total).unwrap_or(100) as i32;
                            let text = msg.to_owned();
                            let w_cb = weak_prog.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(win) = w_cb.upgrade() {
                                    win.set_busy_progress(pct);
                                    win.set_busy_message(text.into());
                                }
                            });
                        },
                    )
                },
                move |w, res| {
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok((_main_path, dep_count, failed_deps)) => {
                            w.set_mods_picker_project_id("".into());
                            w.set_mods_picker_project_title("".into());
                            w.set_mods_picker_versions(to_empty_model::<UiModrinthVersion>());
                            refresh_mods_ui(&w, &state_done, &q_done, &kw_done, None);
                            let total_files = 1 + dep_count;
                            if failed_deps.is_empty() {
                                w.set_mods_compatibility_warnings(to_empty_model::<SharedString>());
                                let msg = if lang.is_english() {
                                    format!(
                                        "Installed {} (including {})",
                                        lang.plural(total_files, "個檔案", "file", "files"),
                                        lang.plural(
                                            dep_count,
                                            "個必要相依性",
                                            "required dependency",
                                            "required dependencies"
                                        )
                                    )
                                } else {
                                    format!(
                                        "共安裝 {total_files} 個檔案（含 {dep_count} 個必要相依性）"
                                    )
                                };
                                show_toast(
                                    &w,
                                    lang.tr("已安裝完成", "Installation complete"),
                                    &msg,
                                    ToastSeverity::Success,
                                );
                            } else {
                                let sep = if lang.is_english() { "; " } else { "；" };
                                let msg = if lang.is_english() {
                                    format!(
                                        "Installed {}, but {} failed: {}",
                                        lang.plural(total_files, "個檔案", "file", "files"),
                                        lang.plural(
                                            failed_deps.len(),
                                            "個必要相依",
                                            "required dependency",
                                            "required dependencies"
                                        ),
                                        failed_deps.join(sep)
                                    )
                                } else {
                                    format!(
                                        "已安裝 {total_files} 個檔案，但 {} 個必要相依失敗：{}",
                                        failed_deps.len(),
                                        failed_deps.join(sep)
                                    )
                                };
                                show_toast(
                                    &w,
                                    lang.tr(
                                        "主檔已安裝（部分相依失敗）",
                                        "Main file installed (some dependencies failed)",
                                    ),
                                    &msg,
                                    ToastSeverity::Warning,
                                );
                            }
                            trigger_queue_compat_check(&w, &state_done, &q_done, &kw_done);
                        }
                        Err(err) => {
                            let detail = msm_app::i18n::format_core_error(&err, lang);
                            show_toast(
                                &w,
                                lang.tr("安裝失敗", "Installation failed"),
                                &detail,
                                ToastSeverity::Error,
                            );
                        }
                    }
                },
            );
        });
    }
    {
        let weak_cp = window.as_weak();
        window.on_mods_modrinth_close_picker_requested(move || {
            if let Some(w) = weak_cp.upgrade() {
                w.set_mods_picker_project_id("".into());
                w.set_mods_picker_project_title("".into());
                w.set_mods_picker_versions(to_empty_model::<UiModrinthVersion>());
            }
        });
    }
    {
        let state_ch = state.clone();
        let weak_ch = window.as_weak();
        window.on_mods_modrinth_picker_channel_changed(move |ch_idx| {
            let Some(w) = weak_ch.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            w.set_mods_picker_channel_index(ch_idx);
            let pid = w.get_mods_picker_project_id().to_string();
            if pid.is_empty() {
                return;
            }
            let title_str = w.get_mods_picker_project_title().to_string();
            let srv = w.get_mods_target_server().to_string();
            let root = state_ch.borrow().servers_root_path();
            let channel = match ch_idx {
                1 => "release",
                2 => "beta",
                3 => "alpha",
                _ => "all",
            };
            let busy = if lang.is_english() {
                format!("Filtering compatible versions for {title_str}...")
            } else {
                format!("正在重新篩選 {title_str} 相容版本...")
            };
            spawn_ui_task(
                &w,
                &busy,
                move || {
                    list_modrinth_project_versions_with_deps(&root, &srv, &pid, channel)
                        .map(|v| (pid, title_str, v))
                },
                |w, res| {
                    let lang = msm_app::i18n::active_language();
                    match res {
                        Ok((pid, title_str, versions)) => {
                            let ui_vers: Vec<UiModrinthVersion> = versions
                                .into_iter()
                                .map(|item| {
                                    let v = item.version;
                                    UiModrinthVersion {
                                        version_id: v.id.into(),
                                        version_number: v.version_number.into(),
                                        name: v.name.into(),
                                        loaders_label: v.loaders.join(" / ").into(),
                                        dep_summary: item.dependency_summary.into(),
                                        has_conflict: item.has_conflict,
                                    }
                                })
                                .collect();
                            w.set_mods_picker_project_id(pid.into());
                            w.set_mods_picker_project_title(title_str.into());
                            w.set_mods_picker_versions(to_model(ui_vers));
                        }
                        Err(err) => {
                            let detail = msm_app::i18n::format_core_error(&err, lang);
                            show_toast(
                                &w,
                                lang.tr("篩選版本失敗", "Failed to filter versions"),
                                &detail,
                                ToastSeverity::Warning,
                            );
                        }
                    }
                },
            );
        });
    }
}

fn register_modrinth_update_callbacks(ctx: &super::AppContext<'_>) {
    let window = ctx.window;
    let state = ctx.state;
    let mods_queue = ctx.mods_queue;
    let mods_keyword = ctx.mods_keyword;

    {
        let state_mcu = state.clone();
        let weak_mcu = window.as_weak();
        window.on_mods_check_updates_requested(move || {
            let Some(w) = weak_mcu.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            let srv = w.get_mods_target_server().to_string();
            let root = state_mcu.borrow().servers_root_path();
            let kind = target_content_kind(&w, &root);
            let term = msm_app::i18n::content_term(kind, lang);
            let selected_files: Vec<String> = SELECTED_MOD_FILES
                .with(|slot| slot.borrow().1.iter().cloned().collect());
            if selected_files.is_empty() {
                let (title, msg) = if lang.is_english() {
                    let lower = term.to_ascii_lowercase();
                    (
                        format!("No {lower} selected"),
                        format!("Select at least one {lower} to check for updates."),
                    )
                } else {
                    (
                        format!("未勾選{term}"),
                        format!("請先勾選至少一個要檢查更新的{term}。"),
                    )
                };
                show_toast(&w, &title, &msg, ToastSeverity::Warning);
                return;
            }
            let channel = match w.get_mods_picker_channel_index() {
                1 => "release",
                2 => "beta",
                3 => "alpha",
                _ => "all",
            };
            AppLogger::info(
                "mods",
                format!(
                    "Checking Modrinth updates: server={srv}, selected={}, channel={channel}",
                    selected_files.len()
                ),
            );
            let srv_req = srv.clone();
            let busy = if lang.is_english() {
                format!(
                    "Checking Modrinth updates for {} selected...",
                    plural_content(kind, selected_files.len(), lang)
                )
            } else {
                format!(
                    "正在透過 Modrinth 檢查已勾選的 {} 個{term}更新...",
                    selected_files.len()
                )
            };
            spawn_ui_task(
                &w,
                &busy,
                move || check_modrinth_updates_for_selection(&root, &srv, &selected_files, channel),
                move |w, res| {
                    let lang = msm_app::i18n::active_language();
                    let term = msm_app::i18n::content_term(kind, lang);
                    match res {
                        Ok(outcome) => {
                            let count = outcome.updates.len();
                            let warn_count = outcome.compatibility_warnings.len();
                            let current_srv = w.get_mods_target_server().to_string();
                            MODS_UPDATE_CANDIDATES_CACHE.with(|slot| {
                                *slot.borrow_mut() = (srv_req.clone(), outcome.updates.clone());
                            });
                            if !current_srv.eq_ignore_ascii_case(&srv_req) {
                                let msg = if lang.is_english() {
                                    format!(
                                        "{term} update check for \"{srv_req}\" completed (currently viewing \"{current_srv}\"). Switch back to review."
                                    )
                                } else {
                                    format!(
                                        "「{srv_req}」的{term}更新檢查已完成（目前檢視「{current_srv}」），請切回查看。"
                                    )
                                };
                                show_toast(
                                    &w,
                                    lang.tr("更新檢查已完成", "Update check complete"),
                                    &msg,
                                    ToastSeverity::Info,
                                );
                                return;
                            }
                            let ui_updates: Vec<UiModUpdateItem> = outcome
                                .updates
                                .into_iter()
                                .map(|u| UiModUpdateItem {
                                    local_file_name: u.local_file_name.into(),
                                    mod_name: u.mod_name.into(),
                                    current_version: u.current_version.into(),
                                    latest_version: u.latest_version.into(),
                                    selected: true,
                                    dep_summary: u.dep_summary.into(),
                                    has_conflict: !u.conflicts.is_empty(),
                                    is_major_upgrade: u.is_major_upgrade,
                                })
                                .collect();
                            let ui_warns: Vec<SharedString> = outcome
                                .compatibility_warnings
                                .into_iter()
                                .map(SharedString::from)
                                .collect();
                            w.set_mods_update_items(to_model(ui_updates));
                            w.set_mods_compatibility_warnings(to_model(ui_warns));
                            if count > 0 {
                                w.set_mods_update_modal_open(true);
                            }
                            if count == 0 {
                                let msg = if lang.is_english() {
                                    format!(
                                        "Checked {} ({} matched on Modrinth); all are up to date.",
                                        plural_content(kind, outcome.checked_count, lang),
                                        outcome.matched_modrinth_count
                                    )
                                } else {
                                    format!(
                                        "已檢查 {} 個勾選{term}（Modrinth 辨識 {} 個），皆為最新版本。",
                                        outcome.checked_count, outcome.matched_modrinth_count
                                    )
                                };
                                show_toast(
                                    &w,
                                    lang.tr("檢查完成", "Check complete"),
                                    &msg,
                                    ToastSeverity::Info,
                                );
                            } else if warn_count > 0 {
                                let (title, msg) = if lang.is_english() {
                                    (
                                        format!("{term} updates & dependency notices"),
                                        format!(
                                            "{} can be updated, with {} compatibility/dependency notice(s) across local files.",
                                            plural_content(kind, count, lang),
                                            warn_count
                                        ),
                                    )
                                } else {
                                    (
                                        format!("發現{term}更新與相依提醒"),
                                        format!(
                                            "共有 {count} 個{term}可更新，並偵測到 {warn_count} 項相容性／相依性提醒（已比對全部本地{term}）。"
                                        ),
                                    )
                                };
                                show_toast(&w, &title, &msg, ToastSeverity::Warning);
                            } else {
                                let (title, msg) = if lang.is_english() {
                                    (
                                        format!("{term} updates available"),
                                        format!(
                                            "Checked {}; {} can be updated.",
                                            plural_content(kind, outcome.checked_count, lang),
                                            count
                                        ),
                                    )
                                } else {
                                    (
                                        format!("發現{term}更新"),
                                        format!(
                                            "已檢查 {} 個勾選{term}，共有 {count} 個可更新。",
                                            outcome.checked_count
                                        ),
                                    )
                                };
                                show_toast(&w, &title, &msg, ToastSeverity::Info);
                            }
                        }
                        Err(err) => {
                            let detail = msm_app::i18n::format_core_error(&err, lang);
                            show_toast(
                                &w,
                                lang.tr("檢查更新失敗", "Update check failed"),
                                &detail,
                                ToastSeverity::Warning,
                            );
                        }
                    }
                },
            );
        });
    }

    {
        let weak_tu = window.as_weak();
        window.on_mods_toggle_update_selected_requested(move |file_name, checked| {
            let Some(w) = weak_tu.upgrade() else {
                return;
            };
            let model = w.get_mods_update_items();
            for i in 0..model.row_count() {
                if let Some(mut u) = model.row_data(i)
                    && u.local_file_name
                        .as_str()
                        .eq_ignore_ascii_case(file_name.as_str())
                {
                    if u.selected != checked {
                        u.selected = checked;
                        model.set_row_data(i, u);
                    }
                    break;
                }
            }
        });
    }
    {
        let weak_sa = window.as_weak();
        window.on_mods_select_all_updates_requested(move |checked| {
            let Some(w) = weak_sa.upgrade() else {
                return;
            };
            let model = w.get_mods_update_items();
            for i in 0..model.row_count() {
                if let Some(mut u) = model.row_data(i)
                    && u.selected != checked
                {
                    u.selected = checked;
                    model.set_row_data(i, u);
                }
            }
        });
    }
    {
        let weak_cm = window.as_weak();
        window.on_mods_close_update_modal_requested(move || {
            if let Some(w) = weak_cm.upgrade() {
                w.set_mods_update_modal_open(false);
            }
        });
    }
    {
        let state_au = state.clone();
        let q_au = mods_queue.clone();
        let kw_au = mods_keyword.clone();
        let weak_au = window.as_weak();
        window.on_mods_apply_selected_updates_requested(move || {
            let Some(w) = weak_au.upgrade() else {
                return;
            };
            let lang = msm_app::i18n::active_language();
            if !w.get_mods_update_modal_open() {
                w.set_mods_update_modal_open(true);
                return;
            }
            let srv = w.get_mods_target_server().to_string();
            let root = state_au.borrow().servers_root_path();
            let selected_keys: std::collections::HashSet<String> = w
                .get_mods_update_items()
                .iter()
                .filter(|u| u.selected)
                .map(|u| u.local_file_name.to_string().to_ascii_lowercase())
                .collect();
            let kind = target_content_kind(&w, &root);
            let term = msm_app::i18n::content_term(kind, lang);
            if selected_keys.is_empty() {
                let msg = if lang.is_english() {
                    format!(
                        "Select at least one {} to update.",
                        term.to_ascii_lowercase()
                    )
                } else {
                    format!("請先勾選至少一個要更新的{term}。")
                };
                show_toast(
                    &w,
                    lang.tr("尚未勾選", "Nothing selected"),
                    &msg,
                    ToastSeverity::Warning,
                );
                return;
            }
            let batch: Vec<msm_app::mods_page::ModUpdateCandidate> = MODS_UPDATE_CANDIDATES_CACHE
                .with(|slot| {
                    let guard = slot.borrow();
                    if guard.0.eq_ignore_ascii_case(&srv) {
                        guard
                            .1
                            .iter()
                            .filter(|c| {
                                selected_keys.contains(&c.local_file_name.to_ascii_lowercase())
                            })
                            .cloned()
                            .collect()
                    } else {
                        Vec::new()
                    }
                });
            if batch.is_empty() {
                show_toast(
                    &w,
                    lang.tr("更新清單已過期", "Update list expired"),
                    lang.tr("請重新執行檢查更新。", "Please run Check Updates again."),
                    ToastSeverity::Warning,
                );
                return;
            }
            let state_done = state_au.clone();
            let q_done = q_au.clone();
            let kw_done = kw_au.clone();
            let weak_prog = w.as_weak();
            w.set_busy_progress(0);
            let busy = if lang.is_english() {
                format!(
                    "Updating {} (0/{})...",
                    plural_content(kind, batch.len(), lang),
                    batch.len()
                )
            } else {
                format!("正在批次更新 {} 個{term} (0/{})...", batch.len(), batch.len())
            };
            spawn_ui_task(
                &w,
                &busy,
                move || {
                    msm_app::mods_page::apply_modrinth_updates_batch_with_progress(
                        &root,
                        &srv,
                        &batch,
                        |done, total, label| {
                            let pct = (done.min(total) * 100)
                                .checked_div(total)
                                .unwrap_or(100) as i32;
                            let msg = label.to_owned();
                            let w_cb = weak_prog.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(win) = w_cb.upgrade() {
                                    win.set_busy_progress(pct);
                                    win.set_busy_message(msg.into());
                                }
                            });
                        },
                    )
                },
                move |w, res| {
                    let lang = msm_app::i18n::active_language();
                    let term = msm_app::i18n::content_term(kind, lang);
                    match res {
                        Ok(outcome) => {
                            let done_keys: std::collections::HashSet<String> =
                                outcome.updated_files.iter().cloned().collect();
                            let updated = done_keys.len();
                            let deps = outcome.installed_deps;
                            let failed_count = outcome.failed_items.len();
                            let failed_deps_count = outcome.failed_deps.len();
                            let remaining: Vec<UiModUpdateItem> = w
                                .get_mods_update_items()
                                .iter()
                                .filter(|u| {
                                    !done_keys.contains(
                                        &u.local_file_name.to_string().to_ascii_lowercase(),
                                    )
                                })
                                .collect();
                            let still_has = !remaining.is_empty();
                            w.set_mods_update_items(to_model(remaining));
                            if !still_has {
                                w.set_mods_update_modal_open(false);
                            }
                            refresh_mods_ui(&w, &state_done, &q_done, &kw_done, None);
                            if failed_count > 0 || failed_deps_count > 0 {
                                AppLogger::warn(
                                    "mods",
                                    format!(
                                        "Batch update partially failed: updated={updated}, deps={deps}, failed_items={failed_count}, failed_deps={failed_deps_count}"
                                    ),
                                );
                                let msg = if lang.is_english() {
                                    let upd_lbl = plural_content(kind, updated, lang);
                                    let dep_lbl = lang.plural(
                                        deps,
                                        "個依賴",
                                        "dependency",
                                        "dependencies",
                                    );
                                    if failed_count > 0 && failed_deps_count > 0 {
                                        format!(
                                            "Updated {upd_lbl} (added {dep_lbl}), but {failed_count} update(s) and {failed_deps_count} required dependency install(s) failed. Check the logs and retry."
                                        )
                                    } else if failed_count > 0 {
                                        format!(
                                            "Updated {upd_lbl} (added {dep_lbl}), but {failed_count} update(s) failed. Keep the list open to retry."
                                        )
                                    } else {
                                        format!(
                                            "Updated {upd_lbl} (added {dep_lbl}), but {failed_deps_count} required dependency install(s) failed. Check the logs and install manually."
                                        )
                                    }
                                } else if failed_count > 0 && failed_deps_count > 0 {
                                    format!(
                                        "已更新 {updated} 個{term}（補裝 {deps} 個依賴），但有 {failed_count} 個更新失敗、{failed_deps_count} 個必裝依賴補裝失敗，請檢視日誌後重試。"
                                    )
                                } else if failed_count > 0 {
                                    format!(
                                        "已更新 {updated} 個{term}（補裝 {deps} 個依賴），但有 {failed_count} 個更新失敗，請保留清單重試。"
                                    )
                                } else {
                                    format!(
                                        "已更新 {updated} 個{term}（補裝 {deps} 個依賴），但有 {failed_deps_count} 個必裝依賴補裝失敗，請檢視日誌後手動安裝。"
                                    )
                                };
                                show_toast(
                                    &w,
                                    lang.tr("批次更新部分失敗", "Batch update partially failed"),
                                    &msg,
                                    ToastSeverity::Warning,
                                );
                            } else {
                                if !still_has {
                                    w.set_mods_compatibility_warnings(
                                        to_empty_model::<SharedString>(),
                                    );
                                }
                                AppLogger::info(
                                    "mods",
                                    format!(
                                        "Batch update complete: updated={updated}, auto_deps={deps}"
                                    ),
                                );
                                let msg = if lang.is_english() {
                                    let upd_lbl = plural_content(kind, updated, lang);
                                    if deps > 0 {
                                        format!(
                                            "Updated {upd_lbl} and auto-installed {}.",
                                            lang.plural(
                                                deps,
                                                "個必裝依賴",
                                                "required dependency",
                                                "required dependencies"
                                            )
                                        )
                                    } else {
                                        format!("Successfully updated {upd_lbl}.")
                                    }
                                } else if deps > 0 {
                                    format!(
                                        "已更新 {updated} 個{term}，並自動補裝 {deps} 個必裝依賴。"
                                    )
                                } else {
                                    format!("已成功更新 {updated} 個{term}。")
                                };
                                show_toast(
                                    &w,
                                    lang.tr("批次更新完成", "Batch update complete"),
                                    &msg,
                                    ToastSeverity::Success,
                                );
                            }
                        }
                        Err(err) => {
                            AppLogger::error_with_detail("mods", "Batch mod update failed", &err);
                            let detail = msm_app::i18n::format_core_error(&err, lang);
                            show_toast(
                                &w,
                                lang.tr("批次更新失敗", "Batch update failed"),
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

fn find_mod_row_by_file_name(file_name: &str) -> Option<UiModItem> {
    MODS_ITEMS_MODEL.with(|m_slot| {
        let guard = m_slot.borrow();
        let model = guard.as_ref()?;
        (0..model.row_count())
            .filter_map(|i| model.row_data(i))
            .find(|r| r.file_name.as_str().eq_ignore_ascii_case(file_name))
    })
}

static QUEUE_COMPAT_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[derive(Clone)]
struct QueueCompatUiContext {
    weak: slint::Weak<MainWindow>,
    state: Rc<RefCell<AppShellState>>,
    mods_queue: Rc<RefCell<ModInstallQueue>>,
    mods_keyword: Rc<RefCell<String>>,
}

thread_local! {
    static QUEUE_COMPAT_UI_CTX: RefCell<Option<QueueCompatUiContext>> = const { RefCell::new(None) };
}

fn apply_queue_compat_result(
    my_gen: u64,
    expected_server: &str,
    res: msm_core::CoreResult<msm_app::mods_page::QueueCompatibilityReport>,
) {
    if QUEUE_COMPAT_GEN.load(std::sync::atomic::Ordering::Acquire) != my_gen {
        return;
    }
    let ctx = QUEUE_COMPAT_UI_CTX.with(|slot| {
        slot.borrow().as_ref().map(|c| {
            (
                c.weak.clone(),
                c.state.clone(),
                c.mods_queue.clone(),
                c.mods_keyword.clone(),
            )
        })
    });
    let Some((weak_ui, state_ui, queue_ui, kw_ui)) = ctx else {
        return;
    };
    let lang = msm_app::i18n::active_language();
    match res {
        Ok(report) => {
            let Some(win) = weak_ui.upgrade() else {
                return;
            };
            if !win
                .get_mods_target_server()
                .as_str()
                .eq_ignore_ascii_case(expected_server)
            {
                return;
            }
            let has_conflict = !report.conflicts.is_empty();
            let missing_deps = report.missing_required;
            let conflicts = report.conflicts;
            let checked_count = report.checked_count;
            let mut auto_added: Vec<String> = Vec::new();
            if !missing_deps.is_empty() {
                let mut q = queue_ui.borrow_mut();
                for (orig_id, title) in &missing_deps {
                    match q.enqueue_modrinth_project(orig_id, "", title) {
                        Ok((_, false)) => auto_added.push(title.clone()),
                        Ok((_, true)) => {}
                        Err(err) => {
                            AppLogger::warn_with_detail(
                                "mods",
                                format!("Failed to auto-enqueue dependency: {title}"),
                                &err,
                            );
                        }
                    }
                }
                drop(q);
                if !auto_added.is_empty() {
                    refresh_mods_ui(&win, &state_ui, &queue_ui, &kw_ui, None);
                }
            }
            let sep = lang.list_sep();
            let mut parts = Vec::new();
            if !auto_added.is_empty() {
                if lang.is_english() {
                    parts.push(format!(
                        "Auto-added required dependencies to queue: {}",
                        auto_added.join(sep)
                    ));
                } else {
                    parts.push(format!(
                        "已自動將必裝依賴加入佇列：{}",
                        auto_added.join(sep)
                    ));
                }
            } else if !missing_deps.is_empty() {
                let names: Vec<String> = missing_deps.iter().map(|(_, t)| t.clone()).collect();
                if lang.is_english() {
                    parts.push(format!(
                        "Required dependencies already queued: {}",
                        names.join(sep)
                    ));
                } else {
                    parts.push(format!("必裝依賴已在佇列中：{}", names.join(sep)));
                }
            }
            if has_conflict {
                if lang.is_english() {
                    parts.push(format!("⚠ Conflicts detected: {}", conflicts.join("; ")));
                } else {
                    parts.push(format!("⚠ 偵測到衝突：{}", conflicts.join("；")));
                }
            }
            let summary = if parts.is_empty() {
                if lang.is_english() {
                    format!(
                        "Queue compatibility check passed ({} checked)",
                        lang.plural(checked_count, "項", "item", "items")
                    )
                } else {
                    format!("佇列相容性檢查通過（已比對 {checked_count} 項）")
                }
            } else {
                parts.join(if lang.is_english() { " | " } else { " ｜ " })
            };
            win.set_mods_queue_compat_summary(summary.into());
            win.set_mods_queue_has_conflict(has_conflict);
        }
        Err(err) => {
            AppLogger::warn_with_detail("mods", "Install queue compatibility check failed", &err);
            let Some(win) = weak_ui.upgrade() else {
                return;
            };
            let detail = msm_app::i18n::format_core_error(&err, lang);
            let summary = if lang.is_english() {
                format!("⚠ Queue compatibility check failed: {detail}")
            } else {
                format!("⚠ 佇列相容性檢查失敗：{detail}")
            };
            win.set_mods_queue_compat_summary(summary.into());
            win.set_mods_queue_has_conflict(true);
            show_toast(
                &win,
                lang.tr("佇列相容性檢查失敗", "Queue compatibility check failed"),
                &detail,
                ToastSeverity::Warning,
            );
        }
    }
}

fn trigger_queue_compat_check(
    w: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    mods_queue: &Rc<RefCell<ModInstallQueue>>,
    mods_keyword: &Rc<RefCell<String>>,
) {
    let srv = w.get_mods_target_server().to_string();
    if srv.is_empty() {
        return;
    }
    let root = state.borrow().servers_root_path();
    let pending = mods_queue.borrow().snapshot_full_pending_items();
    let my_gen = QUEUE_COMPAT_GEN
        .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
        .wrapping_add(1);
    if pending.is_empty() {
        w.set_mods_queue_compat_summary("".into());
        w.set_mods_queue_has_conflict(false);
        return;
    }
    QUEUE_COMPAT_UI_CTX.with(|slot| {
        *slot.borrow_mut() = Some(QueueCompatUiContext {
            weak: w.as_weak(),
            state: state.clone(),
            mods_queue: mods_queue.clone(),
            mods_keyword: mods_keyword.clone(),
        });
    });
    Timer::single_shot(Duration::from_millis(150), move || {
        if QUEUE_COMPAT_GEN.load(std::sync::atomic::Ordering::Acquire) != my_gen {
            return;
        }
        let root_bg = root.clone();
        let srv_bg = srv.clone();
        let pending_bg = pending.clone();
        let Some(compat_reset) = BG_TASKS.queue_compat.try_start_or_pend() else {
            return;
        };
        std::thread::spawn(move || {
            let _reset = compat_reset;
            let res = if QUEUE_COMPAT_GEN.load(std::sync::atomic::Ordering::Acquire) != my_gen {
                None
            } else {
                Some(msm_app::mods_page::analyze_queue_compatibility_cancellable(
                    &root_bg,
                    &srv_bg,
                    &pending_bg,
                    &|| QUEUE_COMPAT_GEN.load(std::sync::atomic::Ordering::Acquire) != my_gen,
                ))
            };
            let _ = slint::invoke_from_event_loop(move || {
                let _reset = _reset;
                if let Some(result) = res {
                    apply_queue_compat_result(my_gen, &srv_bg, result);
                }
                if _reset.finish_and_take_pending() {
                    QUEUE_COMPAT_UI_CTX.with(|slot| {
                        if let Some(ctx) = slot.borrow().clone()
                            && let Some(w) = ctx.weak.upgrade()
                        {
                            trigger_queue_compat_check(
                                &w,
                                &ctx.state,
                                &ctx.mods_queue,
                                &ctx.mods_keyword,
                            );
                        }
                    });
                }
            });
        });
    });
}

fn to_ui_modrinth_hits(hits: Vec<msm_infra::mods::ModrinthProjectHit>) -> ModelRc<UiModrinthHit> {
    let rows: Vec<UiModrinthHit> = hits
        .into_iter()
        .map(|h| UiModrinthHit {
            project_id: h.project_id.into(),
            title: h.title.into(),
            author: h.author.into(),
            downloads_label: h.downloads.to_string().into(),
            description: h.description.into(),
        })
        .collect();
    to_model(rows)
}
