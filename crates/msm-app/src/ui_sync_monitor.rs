use crate::*;

thread_local! {
    static MONITOR_META_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static MONITOR_META_UI_REF: RefCell<Option<Rc<RefCell<Option<ServerMonitorSession>>>>> =
        const { RefCell::new(None) };
}

pub(crate) fn sync_monitor_ui(
    window: &MainWindow,
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
    reload_disk_metadata: bool,
) {
    sync_monitor_ui_delta(window, monitor, reload_disk_metadata, None);
}

pub(crate) fn sync_monitor_ui_delta(
    window: &MainWindow,
    monitor: &Rc<RefCell<Option<ServerMonitorSession>>>,
    reload_disk_metadata: bool,
    delta: Option<&MonitorPollDelta>,
) {
    let full_sync = delta.is_none();
    let state_changed = full_sync || delta.is_some_and(|d| d.state_changed);
    let stats_changed = full_sync || state_changed || delta.is_some_and(|d| d.stats_changed);
    let players_changed = full_sync
        || reload_disk_metadata
        || state_changed
        || delta.is_some_and(|d| d.players_changed);
    let console_changed = full_sync || state_changed || delta.is_some_and(|d| d.console_changed);

    let snapshot = {
        let borrowed = monitor.borrow();
        let Some(session) = borrowed.as_ref() else {
            drop(borrowed);
            window.set_monitor_server_name("".into());
            window.set_monitor_is_running(false);
            window.set_monitor_is_ready(false);
            window.set_monitor_memory_label("0 MB".into());
            window.set_monitor_cpu_label("0.0%".into());
            window.set_monitor_uptime_label("00:00:00".into());
            window.set_monitor_online_count(0);
            let empty_model = Rc::new(VecModel::<UiConsoleRow>::default());
            MONITOR_CONSOLE_MODEL.with(|slot| *slot.borrow_mut() = Some(empty_model.clone()));
            window.set_monitor_console_rows(ModelRc::from(empty_model));
            return;
        };
        let state_snap = (full_sync || state_changed).then(|| {
            (
                session.server_name().to_owned(),
                session.is_running(),
                session.is_ready(),
            )
        });
        let stats_snap = stats_changed.then(|| {
            (
                format!("{} MB", session.memory_mb()),
                session.cpu_percent_label(),
                session.uptime_label(),
            )
        });
        let players_snap = players_changed.then(|| session.online_players());
        let need_full_rows = console_changed
            && !(delta.is_some_and(|d| {
                !d.full_console_rebuild
                    && (!d.appended_rows.is_empty() || d.removed_head_count > 0)
                    && d.appended_rows.len() <= 256
                    && d.removed_head_count <= 8
            }) && delta.is_some_and(|d| {
                MONITOR_CONSOLE_MODEL.with(|slot| {
                    slot.borrow().as_ref().is_some_and(|existing| {
                        let after_remove =
                            existing.row_count().saturating_sub(d.removed_head_count);
                        after_remove + d.appended_rows.len()
                            <= msm_app::console_log::DEFAULT_HIGH_WATERMARK
                            && d.removed_head_count <= existing.row_count()
                    })
                })
            }));
        let full_rows_snap = need_full_rows.then(|| session.displayed_rows());
        let server_dir =
            (players_changed || reload_disk_metadata).then(|| session.server_dir().to_path_buf());
        (
            state_snap,
            stats_snap,
            players_snap,
            full_rows_snap,
            server_dir,
        )
    };
    let (state_snap, stats_snap, players_snap, full_rows_snap, server_dir_opt) = snapshot;

    if let Some((srv_name, running, ready)) = state_snap {
        window.set_monitor_server_name(srv_name.into());
        window.set_monitor_is_running(running);
        window.set_monitor_is_ready(ready);
    }
    if let Some((mem_label, cpu_label, uptime_label)) = stats_snap {
        window.set_monitor_memory_label(mem_label.into());
        window.set_monitor_cpu_label(cpu_label.into());
        window.set_monitor_uptime_label(uptime_label.into());
    }

    if let (Some(players), Some(dir)) = (players_snap, server_dir_opt.as_deref()) {
        window.set_monitor_online_count(players.len() as i32);
        let roster = build_player_roster(dir, &players);
        let roster_models: Vec<UiMonitorPlayerRow> = roster
            .into_iter()
            .map(|p| UiMonitorPlayerRow {
                name: p.name.into(),
                is_online: p.is_online,
                is_op: p.is_op,
                is_banned: p.is_banned,
            })
            .collect();
        window.set_monitor_player_roster(to_model(roster_models));
    }

    if console_changed {
        let bumped;
        if let Some(full_rows) = full_rows_snap {
            let rows: Vec<UiConsoleRow> = full_rows
                .into_iter()
                .map(|(tag, text, severity)| UiConsoleRow {
                    tag: tag.into(),
                    text: text.into(),
                    severity,
                })
                .collect();
            let row_count = rows.len();
            let model = MONITOR_CONSOLE_MODEL.with(|slot| {
                if let Some(existing) = slot.borrow().clone() {
                    existing.set_vec(rows);
                    existing
                } else {
                    let created = Rc::new(VecModel::from(rows));
                    *slot.borrow_mut() = Some(created.clone());
                    window.set_monitor_console_rows(ModelRc::from(created.clone()));
                    created
                }
            });
            let _ = model;
            bumped = row_count > 0;
        } else if let Some(d) = delta
            && let Some(existing) = MONITOR_CONSOLE_MODEL.with(|slot| slot.borrow().clone())
        {
            if d.removed_head_count >= 32 {
                let keep_from = d.removed_head_count.min(existing.row_count());
                let mut rows: Vec<UiConsoleRow> =
                    Vec::with_capacity((existing.row_count() - keep_from) + d.appended_rows.len());
                for idx in keep_from..existing.row_count() {
                    if let Some(row) = existing.row_data(idx) {
                        rows.push(row);
                    }
                }
                for (tag, text, severity) in &d.appended_rows {
                    rows.push(UiConsoleRow {
                        tag: tag.clone().into(),
                        text: text.clone().into(),
                        severity: *severity,
                    });
                }
                existing.set_vec(rows);
            } else {
                for _ in 0..d.removed_head_count {
                    if existing.row_count() > 0 {
                        existing.remove(0);
                    }
                }
                for (tag, text, severity) in &d.appended_rows {
                    existing.push(UiConsoleRow {
                        tag: tag.clone().into(),
                        text: text.clone().into(),
                        severity: *severity,
                    });
                }
            }
            bumped = !d.appended_rows.is_empty() || d.removed_head_count > 0;
        } else {
            bumped = false;
        }
        if bumped {
            let next_tick = window.get_monitor_console_scroll_tick().wrapping_add(1);
            window.set_monitor_console_scroll_tick(next_tick);
        }
    }

    if reload_disk_metadata && let Some(dir) = server_dir_opt {
        MONITOR_META_UI_REF.with(|slot| *slot.borrow_mut() = Some(monitor.clone()));
        if let Some(meta_reset) = BG_TASKS.monitor_meta.try_start_or_pend() {
            let meta_gen = MONITOR_META_GEN.with(|g| {
                let next = g.get().wrapping_add(1);
                g.set(next);
                next
            });
            let current_crash = window.get_monitor_selected_crash_file().to_string();
            let weak_meta = window.as_weak();
            std::thread::spawn(move || {
                let _reset = meta_reset;
                let summary = load_player_lists_summary(&dir);
                let reports = list_crash_reports(&dir);
                let crash_update = if let Some(first) = reports.first() {
                    if current_crash.is_empty()
                        || !reports.iter().any(|r| r.file_name == current_crash)
                    {
                        let res = read_crash_report(&dir, &first.file_name)
                            .map(msm_app::monitor_view::truncate_crash_report_preview);
                        Some(Some((first.file_name.clone(), res)))
                    } else {
                        None
                    }
                } else {
                    Some(None)
                };
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(w) = weak_meta.upgrade() else {
                        return;
                    };
                    if MONITOR_META_GEN.with(|g| g.get()) == meta_gen {
                        w.set_monitor_op_names(to_string_model(&summary.op_names));
                        w.set_monitor_whitelist_names(to_string_model(&summary.whitelist_names));
                        w.set_monitor_banned_names(to_string_model(&summary.banned_names));
                        w.set_monitor_banned_ips(to_string_model(&summary.banned_ips));

                        let ui_reports: Vec<UiCrashReportRow> = reports
                            .iter()
                            .map(|r| UiCrashReportRow {
                                file_name: r.file_name.clone().into(),
                                size_label: r.size_label.clone().into(),
                            })
                            .collect();
                        w.set_monitor_crash_reports(to_model(ui_reports));
                        match crash_update {
                            Some(Some((file_name, Ok(text)))) => {
                                w.set_monitor_selected_crash_file(file_name.into());
                                w.set_monitor_crash_report_content(text.into());
                            }
                            Some(Some((file_name, Err(err)))) => {
                                show_toast(
                                    &w,
                                    msm_app::i18n::tr_active(
                                        "讀取崩潰報告失敗",
                                        "Failed to Read Crash Report",
                                    ),
                                    &format!("{file_name}: {err}"),
                                    ToastSeverity::Warning,
                                );
                                w.set_monitor_selected_crash_file(file_name.into());
                                w.set_monitor_crash_report_content("".into());
                            }
                            Some(None) => {
                                w.set_monitor_selected_crash_file("".into());
                                w.set_monitor_crash_report_content("".into());
                            }
                            None => {}
                        }
                    }
                    if _reset.finish_and_take_pending()
                        && let Some(monitor_rerun) =
                            MONITOR_META_UI_REF.with(|slot| slot.borrow().clone())
                    {
                        sync_monitor_ui(&w, &monitor_rerun, true);
                    }
                });
            });
        }
    }
}

thread_local! {
    static MONITOR_NETWORK_CANDIDATES: RefCell<Vec<msm_infra::NetworkCandidateInfo>> = const { RefCell::new(Vec::new()) };
    static MONITOR_NETWORK_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static MONITOR_NETWORK_TARGET_DIR: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static MONITOR_NETWORK_PREFERRED_ID: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub(crate) fn apply_network_candidate_selection(window: &MainWindow, index: i32) {
    let candidate = MONITOR_NETWORK_CANDIDATES.with(|slot| {
        let list = slot.borrow();
        let idx = usize::try_from(index).ok()?;
        list.get(idx).cloned()
    });
    let Some(c) = candidate else {
        return;
    };
    MONITOR_NETWORK_PREFERRED_ID.with(|slot| {
        *slot.borrow_mut() = Some(c.id.clone());
    });
    window.set_monitor_network_candidate_index(index);
    window.set_monitor_network_source_label(c.label.into());
    window.set_monitor_network_adapter_detail(c.adapter_detail.into());
    window.set_monitor_network_wifi_name(c.network_name.into());
    window.set_monitor_network_ip_raw(c.ip_address.into());
    window.set_monitor_network_ip_masked(c.masked_ip.into());
    window.set_monitor_network_is_vpn(c.is_vpn);
    window.set_monitor_network_port_open(c.port_open);
    window.set_monitor_network_port_status(c.port_status_label.into());
}

pub(crate) fn trigger_monitor_network_probe(window: &MainWindow, server_dir: &Path) {
    let (configured_ip, port) = read_server_bind_endpoint(server_dir);
    let filter = NetworkFilterMode::from_index(window.get_monitor_network_filter_index());
    let probe_gen = MONITOR_NETWORK_GEN.with(|cell| {
        let next = cell.get().wrapping_add(1);
        cell.set(next);
        next
    });
    let server_changed = MONITOR_NETWORK_TARGET_DIR.with(|slot| {
        let prev = slot.borrow().clone();
        let changed = prev.as_deref() != Some(server_dir);
        *slot.borrow_mut() = Some(server_dir.to_path_buf());
        changed
    });
    if server_changed {
        MONITOR_NETWORK_PREFERRED_ID.with(|slot| {
            *slot.borrow_mut() = None;
        });
    }
    MONITOR_NETWORK_CANDIDATES.with(|slot| slot.borrow_mut().clear());
    let lang = msm_app::i18n::active_language();
    window.set_monitor_network_source_label(if configured_ip.is_some() {
        lang.tr("指定 server-ip", "Configured server-ip").into()
    } else {
        lang.tr("探測中...", "Probing...").into()
    });
    window.set_monitor_network_adapter_detail("".into());
    window.set_monitor_network_wifi_name("".into());
    window.set_monitor_network_ip_raw("".into());
    window.set_monitor_network_ip_masked("•••.•••.•••.•••".into());
    window.set_monitor_network_candidate_labels(ModelRc::new(VecModel::default()));
    window.set_monitor_network_candidate_index(0);
    window.set_monitor_network_is_bound_ip(configured_ip.is_some());
    window.set_monitor_network_port(i32::from(port));
    window.set_monitor_network_port_status(
        lang.tr(
            "正在檢查通訊埠與連線位址...",
            "Checking port and network addresses...",
        )
        .into(),
    );

    let Some(probe_reset) = BG_TASKS.network_probe.try_start_or_pend() else {
        return;
    };
    let weak = window.as_weak();
    let is_english = lang.is_english();
    std::thread::spawn(move || {
        let _reset = probe_reset;
        let status = NetworkProbeService::probe_with_options_blocking_for_language(
            configured_ip.as_deref(),
            port,
            filter,
            is_english,
        );
        let should_retry = _reset.finish_and_take_pending();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let is_latest = MONITOR_NETWORK_GEN.with(|cell| cell.get() == probe_gen);
            if is_latest {
                let preferred_id = MONITOR_NETWORK_PREFERRED_ID.with(|slot| slot.borrow().clone());
                let selected_idx = preferred_id
                    .as_deref()
                    .and_then(|pid| status.candidates.iter().position(|c| c.id == pid))
                    .or_else(|| {
                        status
                            .candidates
                            .iter()
                            .position(|c| c.id == status.selected_candidate_id)
                    })
                    .unwrap_or(0);
                let active = status.candidates.get(selected_idx).cloned();
                if let Some(c) = active.as_ref()
                    && c.id != status.selected_candidate_id
                {
                    msm_infra::AppLogger::info(
                        "network",
                        format!(
                            "Network probe preserved manual selection: {} ({}:{})",
                            c.label, c.masked_ip, status.port
                        ),
                    );
                }
                let candidate_labels: Vec<SharedString> = status
                    .candidates
                    .iter()
                    .map(|c| {
                        if is_english {
                            let state = if c.port_open { "Open" } else { "Closed" };
                            SharedString::from(format!("{} ({state})", c.label))
                        } else {
                            let state = if c.port_open {
                                "已開埠"
                            } else {
                                "未開埠"
                            };
                            SharedString::from(format!("{}（{state}）", c.label))
                        }
                    })
                    .collect();
                MONITOR_NETWORK_CANDIDATES.with(|slot| {
                    *slot.borrow_mut() = status.candidates;
                });
                w.set_monitor_network_candidate_labels(ModelRc::new(VecModel::from(
                    candidate_labels,
                )));
                w.set_monitor_network_candidate_index(i32::try_from(selected_idx).unwrap_or(0));
                if let Some(c) = active {
                    w.set_monitor_network_source_label(c.label.into());
                    w.set_monitor_network_adapter_detail(c.adapter_detail.into());
                    w.set_monitor_network_wifi_name(c.network_name.into());
                    w.set_monitor_network_ip_raw(c.ip_address.into());
                    w.set_monitor_network_ip_masked(c.masked_ip.into());
                    w.set_monitor_network_is_vpn(c.is_vpn);
                    w.set_monitor_network_port_open(c.port_open);
                    w.set_monitor_network_port_status(c.port_status_label.into());
                } else {
                    w.set_monitor_network_source_label(status.source_label.into());
                    w.set_monitor_network_adapter_detail(status.adapter_detail.into());
                    w.set_monitor_network_wifi_name(status.network_name.into());
                    w.set_monitor_network_ip_raw(status.ip_address.into());
                    w.set_monitor_network_ip_masked(status.masked_ip.into());
                    w.set_monitor_network_is_vpn(status.is_vpn);
                    w.set_monitor_network_port_open(status.external_port_open);
                    w.set_monitor_network_port_status(status.port_status_label.into());
                }
                w.set_monitor_network_port(i32::from(status.port));
                w.set_monitor_network_is_bound_ip(status.is_bound_ip);
                w.set_monitor_network_local_open(status.local_port_open);
            }
            if should_retry
                && let Some(latest_dir) =
                    MONITOR_NETWORK_TARGET_DIR.with(|slot| slot.borrow().clone())
            {
                trigger_monitor_network_probe(&w, &latest_dir);
            }
        });
    });
}
