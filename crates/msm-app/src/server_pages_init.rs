//! 伺服器建立／匯入後初次啟動初始化驗證子系統。

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use msm_core::{CoreError, CoreResult, JavaDetectorPort, resolve_effective_min_memory_mb};
use msm_infra::java::JavaRuntimeDetector;
use msm_infra::loaders::{CreateServerResult, LoaderInstallerService, ServerIntegrityService};
use msm_infra::logging::AppLogger;
use msm_infra::{ServerRegistryStore, StartScriptWriter};

use crate::monitor_view::ServerMonitorSession;
use crate::server_pages::{
    CreateServerFormInput, cleanup_legacy_startup_scripts, create_server_online_with_progress,
    resolve_java_exe_for_mc,
};

/// 建立伺服器後初次啟動初始化驗證結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitialBootVerification {
    /// 是否偵測到伺服器成功就緒（Done (...)）並平順停止。
    pub verified_ready: bool,
    /// 是否因未同意 EULA 而正常略過初次啟動驗證（非失敗）。
    pub skipped: bool,
    /// 給使用者的摘要說明。
    pub summary: String,
}

/// 檢查本機是否已安裝符合指定主版本的有效 64 位元 Java 執行檔（精確比對主版本）。
pub fn has_exact_java_runtime(user_data_dir: &Path, required_major: u32) -> bool {
    let cache_dir = user_data_dir.join("Cache").join("versions");
    let detected = JavaRuntimeDetector::with_system_defaults(cache_dir)
        .detect_all()
        .unwrap_or_default();
    detected.iter().any(|rt| {
        rt.major_version == required_major && rt.is_64_bit && Path::new(&rt.path).is_file()
    })
}

/// 初始化啟動驗證期間推送給 UI 的事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitBootEvent {
    /// 已進入初次啟動驗證階段（UI 可自動切換至監控頁並鎖定操作）。
    Started {
        server_name: String,
        server_dir: PathBuf,
    },
    /// 階段提示訊息更新。
    Stage(String),
    /// 新收到的主控台輸出行（stdout / stderr）。
    ConsoleLines(Vec<String>),
    /// 驗證結束（已就緒並停止、逾時已終止或提前結束）。
    Finished {
        verified_ready: bool,
        summary: String,
    },
}

const INIT_LOG_TAIL_RING_CAP: usize = 60;
const INIT_LOG_TAIL_FORMAT_LINES: usize = 30;
const INIT_LOG_TAIL_MAX_BYTES: usize = 4096;

/// 將初始化失敗時的尾端主控台輸出整理為 UTF-8 安全的精簡診斷文字。
pub fn format_init_failure_tail(
    lines: &VecDeque<String>,
    max_lines: usize,
    max_bytes: usize,
) -> String {
    if lines.is_empty() || max_lines == 0 || max_bytes == 0 {
        return "（無主控台輸出）".to_owned();
    }
    let skip = lines.len().saturating_sub(max_lines);
    let mut joined = lines
        .iter()
        .skip(skip)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n");
    if joined.len() > max_bytes {
        let mut start = joined.len() - max_bytes;
        while start < joined.len() && !joined.is_char_boundary(start) {
            start += 1;
        }
        joined = format!("...(已截斷前段)\n{}", &joined[start..]);
    }
    joined
}

fn push_init_tail(tail: &mut VecDeque<String>, lines: &[String]) {
    for line in lines {
        if tail.len() >= INIT_LOG_TAIL_RING_CAP {
            tail.pop_front();
        }
        tail.push_back(line.clone());
    }
}

fn collect_session_output<E>(
    session: &mut ServerMonitorSession,
    user_data_dir: &Path,
    tail_lines: &mut VecDeque<String>,
    on_boot_event: &mut E,
) where
    E: FnMut(InitBootEvent),
{
    let delta = session.poll_process_detailed(user_data_dir);
    if !delta.raw_output_lines.is_empty() {
        push_init_tail(tail_lines, &delta.raw_output_lines);
        on_boot_event(InitBootEvent::ConsoleLines(delta.raw_output_lines));
    }
}

fn poll_until_ready_or_exit<E>(
    session: &mut ServerMonitorSession,
    user_data_dir: &Path,
    timeout: Duration,
    tail_lines: &mut VecDeque<String>,
    on_boot_event: &mut E,
) -> bool
where
    E: FnMut(InitBootEvent),
{
    let boot_deadline = Instant::now() + timeout;
    while Instant::now() < boot_deadline {
        collect_session_output(session, user_data_dir, tail_lines, on_boot_event);
        if session.is_ready() {
            return true;
        }
        if !session.is_running() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    false
}

fn force_kill_and_collect_tail<E>(
    session: &mut ServerMonitorSession,
    user_data_dir: &Path,
    tail_lines: &mut VecDeque<String>,
    on_boot_event: &mut E,
) -> CoreResult<()>
where
    E: FnMut(InitBootEvent),
{
    collect_session_output(session, user_data_dir, tail_lines, on_boot_event);
    let kill_res = session.force_kill(user_data_dir);
    collect_session_output(session, user_data_dir, tail_lines, on_boot_event);
    kill_res
}

/// 匯入伺服器同意 EULA 後補跑初始化並透過 `on_boot_event` 即時串流初次啟動主控台輸出。
pub fn finalize_imported_server_init_with_events<F, E>(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
    server_dir: &Path,
    on_progress: F,
    mut on_boot_event: E,
) -> CoreResult<InitialBootVerification>
where
    F: Fn(i32, &str) + Send + Sync,
    E: FnMut(InitBootEvent) + Send + Sync,
{
    let store = ServerRegistryStore::new(servers_root);
    let cfg = store
        .find_by_str(server_name)?
        .ok_or_else(|| CoreError::validation(format!("找不到伺服器：{server_name}")))?;
    let loader = cfg.loader_type();
    if loader.descriptor().supports_creation
        && !ServerIntegrityService::inspect(server_dir, loader).is_valid
    {
        on_progress(15, "正在驗證 Java 並補裝載入器核心結構...");
        let (java_exe, java_major) = resolve_java_exe_for_mc(
            user_data_dir,
            cfg.minecraft_version().as_str(),
            cfg.java_path(),
        )?;
        let launch_target = LoaderInstallerService::install_loader_with_progress(
            server_dir,
            loader,
            cfg.minecraft_version().as_str(),
            cfg.loader_version(),
            &java_exe,
            |inst_pct, inst_msg| {
                let mapped = 15 + ((inst_pct.clamp(0, 100) * 60) / 100);
                on_progress(mapped, inst_msg);
            },
        )?;
        let eff_min = resolve_effective_min_memory_mb(cfg.memory_min_mb(), cfg.memory_max_mb());
        let java_exe_text = java_exe.to_string_lossy();
        if loader.descriptor().uses_user_jvm_args_file
            && let Err(err) = StartScriptWriter::write_user_jvm_args(
                server_dir,
                cfg.memory_max_mb(),
                cfg.memory_min_mb(),
                cfg.jvm_args(),
                loader,
                Some(java_major),
            )
        {
            AppLogger::warn_with_detail(
                "import",
                "匯入補裝核心後寫入 user_jvm_args.txt 失敗",
                &err,
            );
        }
        StartScriptWriter::write_start_bat(
            server_dir,
            &msm_infra::config::StartScriptParams {
                launch_target: &launch_target,
                memory_max_mb: cfg.memory_max_mb(),
                memory_min_mb: eff_min,
                java_path: &java_exe_text,
                jvm_args: cfg.jvm_args(),
                loader,
                java_major: Some(java_major),
            },
        )?;
        cleanup_legacy_startup_scripts(
            server_dir,
            &launch_target,
            eff_min,
            cfg.memory_max_mb(),
            cfg.jvm_args(),
            "import",
        );
    }

    on_progress(80, "正在執行初次啟動驗證...");
    verify_server_initial_boot_with_events(
        servers_root,
        user_data_dir,
        server_name,
        server_dir,
        |msg| {
            on_progress(92, msg);
        },
        &mut on_boot_event,
    )
}

static ACTIVE_INIT_VERIFICATIONS: AtomicUsize = AtomicUsize::new(0);

/// 回報目前是否正在執行伺服器初次啟動初始化驗證（防止關窗強殺留下半套檔案）。
pub fn has_active_init_verification() -> bool {
    ACTIVE_INIT_VERIFICATIONS.load(Ordering::Acquire) > 0
}

struct InitVerificationGuard;

impl InitVerificationGuard {
    fn acquire() -> Self {
        ACTIVE_INIT_VERIFICATIONS.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for InitVerificationGuard {
    fn drop(&mut self) {
        ACTIVE_INIT_VERIFICATIONS.fetch_sub(1, Ordering::AcqRel);
    }
}

/// 執行伺服器初次啟動初始化驗證，即時推送主控台輸出事件並於失敗／逾時記錄尾端診斷輸出。
pub fn verify_server_initial_boot_with_events<F, E>(
    servers_root: &Path,
    user_data_dir: &Path,
    server_name: &str,
    server_dir: &Path,
    mut on_stage: F,
    mut on_boot_event: E,
) -> CoreResult<InitialBootVerification>
where
    F: FnMut(&str) + Send + Sync,
    E: FnMut(InitBootEvent) + Send + Sync,
{
    let _init_guard = InitVerificationGuard::acquire();
    let stage_msg = "正在檢查通訊埠並初次啟動伺服器以初始化檔案...";
    on_stage(stage_msg);
    ServerMonitorSession::check_port_available(server_dir)?;
    on_boot_event(InitBootEvent::Started {
        server_name: server_name.to_owned(),
        server_dir: server_dir.to_path_buf(),
    });
    on_boot_event(InitBootEvent::Stage(stage_msg.to_owned()));

    let mut session = ServerMonitorSession::new(server_name.to_owned(), server_dir.to_path_buf());
    if let Err(err) = session.start_server(servers_root, user_data_dir) {
        AppLogger::warn_with_detail(
            "init",
            format!("初始化啟動伺服器失敗（{server_name}）"),
            &err,
        );
        on_boot_event(InitBootEvent::Finished {
            verified_ready: false,
            summary: format!("啟動失敗：{err}"),
        });
        return Err(err);
    }

    let mut tail_lines: VecDeque<String> = VecDeque::with_capacity(INIT_LOG_TAIL_RING_CAP);
    let ready_detected = poll_until_ready_or_exit(
        &mut session,
        user_data_dir,
        Duration::from_secs(180),
        &mut tail_lines,
        &mut on_boot_event,
    );

    if ready_detected {
        let stop_msg = "伺服器已就緒，正在平順停止以完成初始化...";
        on_stage(stop_msg);
        on_boot_event(InitBootEvent::Stage(stop_msg.to_owned()));
        if let Err(err) = session.stop_server() {
            AppLogger::warn_with_detail(
                "init",
                format!("初始化驗證送出 stop 指令失敗（{server_name}）"),
                &err,
            );
        }
        let stop_deadline = Instant::now() + Duration::from_secs(30);
        while session.is_running() && Instant::now() < stop_deadline {
            collect_session_output(
                &mut session,
                user_data_dir,
                &mut tail_lines,
                &mut on_boot_event,
            );
            std::thread::sleep(Duration::from_millis(150));
        }
        if session.is_running()
            && let Err(err) = force_kill_and_collect_tail(
                &mut session,
                user_data_dir,
                &mut tail_lines,
                &mut on_boot_event,
            )
        {
            let tail = format_init_failure_tail(
                &tail_lines,
                INIT_LOG_TAIL_FORMAT_LINES,
                INIT_LOG_TAIL_MAX_BYTES,
            );
            AppLogger::error_with_detail(
                "init",
                format!("初始化驗證就緒後強制終止伺服器失敗（{server_name}）｜最後輸出：\n{tail}"),
                &err,
            );
        }
        if session.is_running() {
            let tail = format_init_failure_tail(
                &tail_lines,
                INIT_LOG_TAIL_FORMAT_LINES,
                INIT_LOG_TAIL_MAX_BYTES,
            );
            AppLogger::error(
                "init",
                format!(
                    "初始化驗證後仍有伺服器行程無法終止（{server_name}），請至監控頁或工作管理員手動確認｜最後輸出：\n{tail}"
                ),
            );
            let summary =
                "伺服器已就緒，但初始化結束後未能確認停止行程，請檢查監控視窗或手動結束 Java 行程"
                    .to_owned();
            on_boot_event(InitBootEvent::Finished {
                verified_ready: false,
                summary: summary.clone(),
            });
            return Ok(InitialBootVerification {
                verified_ready: false,
                skipped: false,
                summary,
            });
        }
        let summary = "已完成初次啟動初始化並驗證伺服器可正常啟動".to_owned();
        on_boot_event(InitBootEvent::Finished {
            verified_ready: true,
            summary: summary.clone(),
        });
        return Ok(InitialBootVerification {
            verified_ready: true,
            skipped: false,
            summary,
        });
    }

    if session.is_running() {
        let kill_res = force_kill_and_collect_tail(
            &mut session,
            user_data_dir,
            &mut tail_lines,
            &mut on_boot_event,
        );
        let tail = format_init_failure_tail(
            &tail_lines,
            INIT_LOG_TAIL_FORMAT_LINES,
            INIT_LOG_TAIL_MAX_BYTES,
        );
        let summary = match kill_res {
            Ok(()) => {
                AppLogger::warn(
                    "init",
                    format!(
                        "初始化啟動逾時（{server_name}，超過 180 秒尚未就緒，已強制終止）｜最後輸出：\n{tail}"
                    ),
                );
                "初次啟動初始化逾時（超過 180 秒尚未就緒），請於監控視窗檢查日誌".to_owned()
            }
            Err(err) => {
                AppLogger::error_with_detail(
                    "init",
                    format!(
                        "初次啟動逾時後強制停止伺服器失敗（{server_name}）｜最後輸出：\n{tail}"
                    ),
                    &err,
                );
                "初次啟動初始化逾時（超過 180 秒尚未就緒），且無法確認停止行程，請手動結束 Java 行程"
                    .to_owned()
            }
        };
        on_boot_event(InitBootEvent::Finished {
            verified_ready: false,
            summary: summary.clone(),
        });
        return Ok(InitialBootVerification {
            verified_ready: false,
            skipped: false,
            summary,
        });
    }

    let tail = format_init_failure_tail(
        &tail_lines,
        INIT_LOG_TAIL_FORMAT_LINES,
        INIT_LOG_TAIL_MAX_BYTES,
    );
    AppLogger::warn(
        "init",
        format!("初始化啟動提前結束（{server_name}，已保留伺服器檔案供檢查）｜最後輸出：\n{tail}"),
    );
    let summary =
        "伺服器結構已建立，但初次啟動提前結束；請檢視監控主控台或 logs/latest.log 錯誤訊息"
            .to_owned();
    on_boot_event(InitBootEvent::Finished {
        verified_ready: false,
        summary: summary.clone(),
    });
    Ok(InitialBootVerification {
        verified_ready: false,
        skipped: false,
        summary,
    })
}

/// 完整線上建立伺服器並執行初次啟動初始化驗證，即時推送主控台輸出事件。
pub fn create_server_online_and_verify_with_events<F, E>(
    servers_root: &Path,
    user_data_dir: &Path,
    input: &CreateServerFormInput,
    mut on_stage: F,
    mut on_boot_event: E,
) -> CoreResult<(CreateServerResult, InitialBootVerification)>
where
    F: FnMut(&str) + Send + Sync,
    E: FnMut(InitBootEvent) + Send + Sync,
{
    let accept_eula = input.accept_eula;
    on_stage("步驟 1/3：正在驗證 Java 並下載安裝載入器核心...");
    let on_stage_ref = std::sync::Mutex::new(&mut on_stage);
    let created =
        create_server_online_with_progress(servers_root, user_data_dir, input, |pct, msg| {
            if let Ok(mut guard) = on_stage_ref.lock() {
                guard(&format!("步驟 1/3（{pct}%）：{msg}"));
            }
        })?;

    if !accept_eula {
        return Ok((
            created,
            InitialBootVerification {
                verified_ready: false,
                skipped: true,
                summary: "尚未勾選同意 EULA，已略過初次啟動初始化驗證".to_owned(),
            },
        ));
    }

    on_stage("步驟 2/3：正在初次啟動伺服器以初始化檔案並確認可正常啟動...");
    let report = verify_server_initial_boot_with_events(
        servers_root,
        user_data_dir,
        created.config.name().as_str(),
        &created.server_dir,
        |stage| {
            if stage.starts_with("伺服器已就緒") {
                on_stage(&format!("步驟 3/3：{stage}"));
            } else {
                on_stage(&format!("步驟 2/3：{stage}"));
            }
        },
        &mut on_boot_event,
    )?;
    Ok((created, report))
}
