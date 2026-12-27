//! 模組頁面清單與下載佇列 UI 同步函式。

use msm_core::ServerRegistryPort;

use crate::*;

type ModsScanUiCtx = (
    Rc<RefCell<AppShellState>>,
    Rc<RefCell<ModInstallQueue>>,
    Rc<RefCell<String>>,
);

thread_local! {
    static MODS_SCAN_UI_CTX: RefCell<Option<ModsScanUiCtx>> = const { RefCell::new(None) };
}

pub(crate) fn refresh_mods_ui(
    window: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    queue: &Rc<RefCell<ModInstallQueue>>,
    keyword: &Rc<RefCell<String>>,
    preferred_server: Option<&str>,
) {
    let status_idx = window.get_mods_status_filter_index();
    refresh_mods_ui_filtered(window, state, queue, keyword, status_idx, preferred_server);
}

pub(crate) fn refresh_mods_ui_filtered(
    window: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    queue: &Rc<RefCell<ModInstallQueue>>,
    keyword: &Rc<RefCell<String>>,
    status_filter: i32,
    preferred_server: Option<&str>,
) {
    refresh_mods_ui_filtered_inner(
        window,
        state,
        queue,
        keyword,
        status_filter,
        preferred_server,
        false,
    );
}

pub(crate) fn refresh_mods_ui_filtered_cached(
    window: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    queue: &Rc<RefCell<ModInstallQueue>>,
    keyword: &Rc<RefCell<String>>,
    status_filter: i32,
    preferred_server: Option<&str>,
) {
    refresh_mods_ui_filtered_inner(
        window,
        state,
        queue,
        keyword,
        status_filter,
        preferred_server,
        true,
    );
}

pub(crate) fn refresh_mods_ui_filtered_inner(
    window: &MainWindow,
    state: &Rc<RefCell<AppShellState>>,
    queue: &Rc<RefCell<ModInstallQueue>>,
    keyword: &Rc<RefCell<String>>,
    status_filter: i32,
    preferred_server: Option<&str>,
    use_cache: bool,
) {
    let (_, root) = {
        let borrowed = state.borrow();
        (
            borrowed.user_data_dir().clone(),
            borrowed.servers_root_path(),
        )
    };
    let mut servers = ServerRegistryStore::new(&root)
        .get_all()
        .unwrap_or_default();
    // 模組／外掛管理頁僅顯示模組伺服器（Fabric/Quilt/Forge/NeoForge 等）與外掛伺服器（PaperMC），排除原版 Vanilla。
    servers.retain(|s| s.loader_type() != msm_domain::LoaderKind::Vanilla);
    let names: Vec<SharedString> = servers.iter().map(|s| s.name().as_str().into()).collect();
    window.set_mods_available_servers(to_model(names));

    let target_name = preferred_server
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            let cur = window.get_mods_target_server().to_string();
            (!cur.is_empty()).then_some(cur)
        })
        .filter(|n| {
            servers
                .iter()
                .any(|s| s.name().as_str().eq_ignore_ascii_case(n))
        })
        .or_else(|| servers.first().map(|s| s.name().as_str().to_owned()));

    if let Some(name) = target_name {
        let kw = keyword.borrow().clone();
        let kw_lower = kw.trim().to_ascii_lowercase();
        let server_key_lookup = name.to_ascii_lowercase();
        let loaded = if use_cache {
            MODS_LIST_CACHE.with(|slot| {
                slot.borrow()
                    .as_ref()
                    .is_some_and(|(k, _, _)| k == &server_key_lookup)
            })
        } else {
            false
        };
        if !loaded {
            window.set_mods_target_server(name.clone().into());
            MODS_SCAN_UI_CTX.with(|slot| {
                *slot.borrow_mut() = Some((state.clone(), queue.clone(), keyword.clone()));
            });
            if MODS_SCAN_IN_FLIGHT.swap(true, std::sync::atomic::Ordering::AcqRel) {
                MODS_SCAN_PENDING.store(true, std::sync::atomic::Ordering::Release);
            } else {
                MODS_SCAN_PENDING.store(false, std::sync::atomic::Ordering::Release);
                let weak_scan = window.as_weak();
                let root_scan = root;
                let name_scan = name;
                std::thread::spawn(move || {
                    let _reset = AtomicFlagGuard(&MODS_SCAN_IN_FLIGHT);
                    let scan_res = scan_server_mods(&root_scan, &name_scan, "");
                    let _ = slint::invoke_from_event_loop(move || {
                        let rerun =
                            MODS_SCAN_PENDING.swap(false, std::sync::atomic::Ordering::AcqRel);
                        let Some(w) = weak_scan.upgrade() else {
                            return;
                        };
                        let still_target = w
                            .get_mods_target_server()
                            .as_str()
                            .eq_ignore_ascii_case(&name_scan);
                        if still_target {
                            match scan_res {
                                Ok(res) => {
                                    MODS_LIST_CACHE.with(|slot| {
                                        *slot.borrow_mut() =
                                            Some((res.0.name.to_ascii_lowercase(), res.0, res.1));
                                    });
                                }
                                Err(err) => {
                                    show_toast(
                                        &w,
                                        "掃描模組目錄失敗",
                                        &format!("{name_scan}：{err}"),
                                        ToastSeverity::Warning,
                                    );
                                }
                            }
                        }
                        let Some((state_scan, q_scan, kw_scan)) =
                            MODS_SCAN_UI_CTX.with(|slot| slot.borrow().clone())
                        else {
                            return;
                        };
                        if rerun || !still_target {
                            refresh_mods_ui_filtered(
                                &w,
                                &state_scan,
                                &q_scan,
                                &kw_scan,
                                w.get_mods_status_filter_index(),
                                None,
                            );
                        } else {
                            refresh_mods_ui_filtered_cached(
                                &w,
                                &state_scan,
                                &q_scan,
                                &kw_scan,
                                w.get_mods_status_filter_index(),
                                Some(&name_scan),
                            );
                        }
                    });
                });
            }
        }
        let ui_result = MODS_LIST_CACHE.with(|slot| {
            let guard = slot.borrow();
            let (k, target, all_mods) = guard.as_ref()?;
            if k != &server_key_lookup {
                return None;
            }
            let target_name = target.name.clone();
            let content_dir_str = target.content_dir.display().to_string();
            let server_key = target.name.to_ascii_lowercase();
            let all_existing_keys: std::collections::HashSet<String> = all_mods
                .iter()
                .map(|m| m.file_name.to_ascii_lowercase())
                .collect();
            let filtered_mods: Vec<_> = all_mods
                .iter()
                .filter(|m| {
                    kw_lower.is_empty()
                        || m.name.to_ascii_lowercase().contains(&kw_lower)
                        || m.id.to_ascii_lowercase().contains(&kw_lower)
                        || m.file_name.to_ascii_lowercase().contains(&kw_lower)
                })
                .collect();
            let (selected_snapshot, total_selected_count) = SELECTED_MOD_FILES.with(|sel_slot| {
                let mut sel_guard = sel_slot.borrow_mut();
                if sel_guard.0 != server_key {
                    sel_guard.0 = server_key.clone();
                    sel_guard.1.clear();
                } else {
                    sel_guard
                        .1
                        .retain(|item_k| all_existing_keys.contains(item_k));
                }
                (sel_guard.1.clone(), sel_guard.1.len() as i32)
            });
            let ui_mods: Vec<UiModItem> = filtered_mods
                .into_iter()
                .filter(|m| match status_filter {
                    1 => m.enabled,
                    2 => !m.enabled,
                    _ => true,
                })
                .map(|m| {
                    let is_sel = selected_snapshot.contains(&m.file_name.to_ascii_lowercase());
                    UiModItem {
                        file_name: m.file_name.clone().into(),
                        name: m.name.clone().into(),
                        mod_id: m.id.clone().into(),
                        version: m.version.clone().into(),
                        loader_hint: m.loader_hint.clone().into(),
                        size_label: msm_infra::servers::format_size_bytes(m.file_size).into(),
                        authors: m.authors.clone().into(),
                        description: m.description.clone().into(),
                        enabled: m.enabled,
                        selected: is_sel,
                    }
                })
                .collect();
            Some((target_name, content_dir_str, ui_mods, total_selected_count))
        });
        if let Some((target_name, content_dir_str, ui_mods, total_selected_count)) = ui_result {
            window.set_mods_target_server(target_name.into());
            window.set_mods_content_dir(content_dir_str.into());
            window.set_mods_selected_count(total_selected_count);
            let existing = MODS_ITEMS_MODEL.with(|slot| slot.borrow().clone());
            if let Some(model) = existing {
                if model.row_count() == ui_mods.len() {
                    for (i, item) in ui_mods.into_iter().enumerate() {
                        if model.row_data(i).as_ref() != Some(&item) {
                            model.set_row_data(i, item);
                        }
                    }
                } else {
                    model.set_vec(ui_mods);
                }
            } else {
                let model = Rc::new(VecModel::from(ui_mods));
                MODS_ITEMS_MODEL.with(|slot| *slot.borrow_mut() = Some(model.clone()));
                window.set_mods_items(ModelRc::from(model));
            }
        } else {
            window.set_mods_content_dir("".into());
            window.set_mods_selected_count(0);
            let existing = MODS_ITEMS_MODEL.with(|slot| slot.borrow().clone());
            if let Some(model) = existing {
                if model.row_count() > 0 {
                    model.set_vec(Vec::new());
                }
            } else {
                let empty_model = Rc::new(VecModel::from(Vec::<UiModItem>::new()));
                MODS_ITEMS_MODEL.with(|slot| *slot.borrow_mut() = Some(empty_model.clone()));
                window.set_mods_items(ModelRc::from(empty_model));
            }
        }
    } else {
        window.set_mods_target_server("".into());
        window.set_mods_content_dir("".into());
        window.set_mods_selected_count(0);
        let existing = MODS_ITEMS_MODEL.with(|slot| slot.borrow().clone());
        if let Some(model) = existing {
            if model.row_count() > 0 {
                model.set_vec(Vec::new());
            }
        } else {
            let empty_model = Rc::new(VecModel::from(Vec::<UiModItem>::new()));
            MODS_ITEMS_MODEL.with(|slot| *slot.borrow_mut() = Some(empty_model.clone()));
            window.set_mods_items(ModelRc::from(empty_model));
        }
    }

    let ui_queue: Vec<UiModQueueItem> = queue
        .borrow()
        .items()
        .iter()
        .map(|item| UiModQueueItem {
            id: item.id as i32,
            display_name: item.display_name.clone().into(),
            source: item.source_path.clone().into(),
            status_label: item.status.status_label().into(),
            status_code: item.status.status_code(),
            detail: item.detail.clone().into(),
        })
        .collect();
    window.set_mods_queue_items(to_model(ui_queue));
}
