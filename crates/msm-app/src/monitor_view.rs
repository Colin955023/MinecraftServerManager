use msm_infra::logging::AppLogger;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

use msm_core::{
    CoreError, CoreResult, JvmOptionPolicy, ManagedProcessPort, ProcessInspectorPort,
    ProcessLaunchSpec, RunningServerRegistryPort,
};
use msm_domain::ServerDefaults;
use msm_infra::loaders::detect_launch_target;
use msm_infra::servers::{ServerPlayerConfigStore, is_server_ready_line};
use msm_infra::{
    ManagedProcess, ProcessRunner, RunningServerRegistry, SafeFileSystem, SafeScriptValidator,
    ServerRegistryStore, Win32ProcessInspector,
};

use crate::console_log::{ConsoleLogBuffer, DEFAULT_HIGH_WATERMARK, LevelFilter, LogLevel};

const MAX_COMMAND_HISTORY: usize = 100;
const MAX_LOG_READ_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Default)]
pub struct CommandHistory {
    items: Vec<String>,
    cursor: Option<usize>,
}

impl CommandHistory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, command: &str) {
        let trimmed = command.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.items.last().is_none_or(|last| last != trimmed) {
            if self.items.len() >= MAX_COMMAND_HISTORY {
                self.items.remove(0);
            }
            self.items.push(trimmed.to_owned());
        }
        self.cursor = None;
    }

    pub fn move_prev(&mut self) -> Option<&str> {
        if self.items.is_empty() {
            return None;
        }
        let next_idx = match self.cursor {
            None => self.items.len() - 1,
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.cursor = Some(next_idx);
        self.items.get(next_idx).map(String::as_str)
    }

    pub fn move_next(&mut self) -> Option<&str> {
        let cur = self.cursor?;
        if cur + 1 >= self.items.len() {
            self.cursor = None;
            return Some("");
        }
        let next_idx = cur + 1;
        self.cursor = Some(next_idx);
        self.items.get(next_idx).map(String::as_str)
    }
}

#[derive(Debug, Default)]
pub struct OnlinePlayerTracker {
    players: BTreeSet<String>,
    dirty: bool,
}

impl OnlinePlayerTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe_clean_line(&mut self, line: &str) {
        if let Some(name) = extract_player_name(line, " joined the game") {
            if self.players.insert(name) {
                self.dirty = true;
            }
        } else if let Some(name) = extract_player_name(line, " left the game")
            && self.players.remove(&name)
        {
            self.dirty = true;
        }
    }

    pub fn clear(&mut self) {
        if !self.players.is_empty() {
            self.players.clear();
            self.dirty = true;
        }
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::replace(&mut self.dirty, false)
    }

    pub fn list(&self) -> Vec<String> {
        self.players.iter().cloned().collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerListsSummary {
    pub op_names: Vec<String>,
    pub whitelist_names: Vec<String>,
    pub banned_names: Vec<String>,
    pub banned_ips: Vec<String>,
}

pub fn load_player_lists_summary(server_dir: &Path) -> PlayerListsSummary {
    let bundle = load_player_bundle_cached(server_dir);
    PlayerListsSummary {
        op_names: bundle.operators.iter().map(|e| e.name.clone()).collect(),
        whitelist_names: bundle.whitelist.iter().map(|e| e.name.clone()).collect(),
        banned_names: bundle
            .banned_players
            .iter()
            .map(|e| e.name.clone())
            .collect(),
        banned_ips: bundle.banned_ips.iter().map(|e| e.ip.clone()).collect(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerListKind {
    Ops,
    Whitelist,
    Banned,
    BannedIps,
}

pub fn add_player_to_list(
    server_dir: &Path,
    kind: PlayerListKind,
    player_name: &str,
) -> CoreResult<()> {
    let name = player_name.trim();
    if name.is_empty() {
        return Err(CoreError::validation(crate::i18n::tr_active(
            "玩家名稱不可為空",
            "Player name cannot be empty",
        )));
    }
    let mut bundle = ServerPlayerConfigStore::load_bundle(server_dir)?;
    let uuid = bundle
        .user_cache
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(name))
        .map(|e| e.uuid.clone())
        .unwrap_or_default();
    match kind {
        PlayerListKind::Ops => {
            if !bundle
                .operators
                .iter()
                .any(|e| e.name.eq_ignore_ascii_case(name))
            {
                bundle
                    .operators
                    .push(msm_infra::servers::ServerOperatorEntry {
                        uuid,
                        name: name.to_owned(),
                        level: 4,
                        bypasses_player_limit: false,
                    });
            }
        }
        PlayerListKind::Whitelist => {
            if !bundle
                .whitelist
                .iter()
                .any(|e| e.name.eq_ignore_ascii_case(name))
            {
                bundle
                    .whitelist
                    .push(msm_infra::servers::ServerWhitelistEntry {
                        uuid,
                        name: name.to_owned(),
                    });
            }
        }
        PlayerListKind::Banned => {
            if !bundle
                .banned_players
                .iter()
                .any(|e| e.name.eq_ignore_ascii_case(name))
            {
                bundle
                    .banned_players
                    .push(msm_infra::servers::ServerBannedPlayerEntry {
                        uuid,
                        name: name.to_owned(),
                        created: String::new(),
                        source: "MinecraftServerManager".to_owned(),
                        expires: "forever".to_owned(),
                        reason: "Banned by operator".to_owned(),
                    });
            }
        }
        PlayerListKind::BannedIps => {
            if !bundle
                .banned_ips
                .iter()
                .any(|e| e.ip.eq_ignore_ascii_case(name))
            {
                bundle
                    .banned_ips
                    .push(msm_infra::servers::ServerBannedIpEntry {
                        ip: name.to_owned(),
                        created: String::new(),
                        source: "MinecraftServerManager".to_owned(),
                        expires: "forever".to_owned(),
                        reason: "Banned by operator".to_owned(),
                    });
            }
        }
    }
    ServerPlayerConfigStore::save_bundle(server_dir, &bundle)
}

pub fn remove_player_from_list(
    server_dir: &Path,
    kind: PlayerListKind,
    player_name: &str,
) -> CoreResult<()> {
    let name = player_name.trim();
    let mut bundle = ServerPlayerConfigStore::load_bundle(server_dir)?;
    match kind {
        PlayerListKind::Ops => bundle
            .operators
            .retain(|e| !e.name.eq_ignore_ascii_case(name)),
        PlayerListKind::Whitelist => bundle
            .whitelist
            .retain(|e| !e.name.eq_ignore_ascii_case(name)),
        PlayerListKind::Banned => bundle
            .banned_players
            .retain(|e| !e.name.eq_ignore_ascii_case(name)),
        PlayerListKind::BannedIps => bundle
            .banned_ips
            .retain(|e| !e.ip.eq_ignore_ascii_case(name)),
    }
    ServerPlayerConfigStore::save_bundle(server_dir, &bundle)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashReportItem {
    pub file_name: String,
    pub size_label: String,
}

pub fn list_crash_reports(server_dir: &Path) -> Vec<CrashReportItem> {
    let dir = server_dir.join(ServerDefaults::CRASH_REPORTS_DIR);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };

    let mut items = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !name.to_ascii_lowercase().ends_with(".txt") {
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let modified = meta.modified().ok();
        let size_label = msm_infra::servers::format_size_bytes(meta.len());
        items.push((
            modified,
            CrashReportItem {
                file_name: name.to_owned(),
                size_label,
            },
        ));
    }

    items.sort_unstable_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.file_name.cmp(&a.1.file_name))
    });
    items.into_iter().map(|(_, item)| item).collect()
}

pub fn truncate_crash_report_preview(content: String) -> String {
    const MAX_PREVIEW_BYTES: usize = 128 * 1024;
    if content.len() <= MAX_PREVIEW_BYTES {
        return content;
    }
    let mut end = MAX_PREVIEW_BYTES;
    while end > 0 && !content.is_char_boundary(end) {
        end -= 1;
    }
    if crate::i18n::is_english_active() {
        format!(
            "{}\n\n--- [Truncated: crash report exceeds 128 KB ({} bytes total). Click 'Open File' or open the crash-reports folder to view the full report] ---",
            &content[..end],
            content.len()
        )
    } else {
        format!(
            "{}\n\n--- [已截斷：崩潰報告超過 128 KB，完整內容共 {} 位元組，請點選「開啟檔案」或至 crash-reports 目錄檢視] ---",
            &content[..end],
            content.len()
        )
    }
}

pub fn read_crash_report(server_dir: &Path, file_name: &str) -> CoreResult<String> {
    let safe_name = SafeFileSystem::sanitize_single_file_name(file_name).map_err(|_| {
        CoreError::validation(crate::i18n::tr_active(
            "崩潰報告檔名無效或包含非法路徑",
            "Invalid crash report file name or path",
        ))
    })?;

    let path = server_dir
        .join(ServerDefaults::CRASH_REPORTS_DIR)
        .join(safe_name);
    let bytes = SafeFileSystem::read_bytes_bounded(&path, MAX_LOG_READ_BYTES)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn delete_crash_report(server_dir: &Path, file_name: &str) -> CoreResult<()> {
    let safe_name = SafeFileSystem::sanitize_single_file_name(file_name).map_err(|_| {
        CoreError::validation(crate::i18n::tr_active(
            "崩潰報告檔名無效或包含非法路徑",
            "Invalid crash report file name or path",
        ))
    })?;
    let target = server_dir
        .join(ServerDefaults::CRASH_REPORTS_DIR)
        .join(&safe_name);
    if !target.is_file() {
        let msg = if crate::i18n::is_english_active() {
            format!("Crash report not found: {safe_name}")
        } else {
            format!("找不到崩潰報告：{safe_name}")
        };
        return Err(CoreError::validation(msg));
    }
    SafeFileSystem::remove_file_checked(&target).map_err(|e| {
        let msg = if crate::i18n::is_english_active() {
            format!("Failed to delete crash report: {e}")
        } else {
            format!("刪除崩潰報告失敗：{e}")
        };
        CoreError::io(msg)
    })
}

static LOGICAL_CPU_CORES: OnceLock<f64> = OnceLock::new();

fn cached_logical_cpu_cores() -> f64 {
    *LOGICAL_CPU_CORES.get_or_init(|| {
        std::thread::available_parallelism()
            .map(|n| n.get() as f64)
            .unwrap_or(1.0)
            .max(1.0)
    })
}

#[derive(Debug, Clone, Default)]
pub struct MonitorPollDelta {
    pub stats_changed: bool,
    pub console_changed: bool,
    pub players_changed: bool,
    pub state_changed: bool,
    pub appended_rows: Vec<(String, String, i32)>,
    pub removed_head_count: usize,
    pub full_console_rebuild: bool,
    pub raw_output_lines: Vec<String>,
}

impl MonitorPollDelta {
    #[must_use]
    pub fn any_changed(&self) -> bool {
        self.stats_changed || self.console_changed || self.players_changed || self.state_changed
    }
}

pub struct PreparedServerLaunch {
    pub server_dir: PathBuf,
    pub java_display: String,
    pub spec: ProcessLaunchSpec,
}

pub struct ServerMonitorSession {
    server_name: String,
    server_dir: PathBuf,
    log_buffer: ConsoleLogBuffer,
    history: CommandHistory,
    players: OnlinePlayerTracker,
    is_ready: bool,
    process: Option<ManagedProcess>,
    memory_mb: u64,
    cpu_percent_tenths: u32,
    last_cpu_sample: Option<(u64, Instant)>,
    last_stats_tick: Option<Instant>,
    last_stats_error_logged: bool,
    started_at: Option<Instant>,
    pending_warnings: Vec<String>,
}

impl ServerMonitorSession {
    pub fn new(server_name: String, server_dir: PathBuf) -> Self {
        Self {
            server_name,
            server_dir,
            log_buffer: ConsoleLogBuffer::new(DEFAULT_HIGH_WATERMARK),
            history: CommandHistory::new(),
            players: OnlinePlayerTracker::new(),
            is_ready: false,
            process: None,
            memory_mb: 0,
            cpu_percent_tenths: 0,
            last_cpu_sample: None,
            last_stats_tick: None,
            last_stats_error_logged: false,
            started_at: None,
            pending_warnings: Vec::new(),
        }
    }

    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_warnings)
    }

    pub fn server_name(&self) -> &str {
        &self.server_name
    }

    pub fn server_dir(&self) -> &Path {
        &self.server_dir
    }

    pub fn is_running(&self) -> bool {
        self.process.is_some()
    }

    pub fn is_ready(&self) -> bool {
        self.is_ready
    }

    pub fn memory_mb(&self) -> u64 {
        self.memory_mb
    }

    pub fn uptime_label(&self) -> String {
        let Some(started) = self.started_at else {
            return "00:00:00".to_owned();
        };
        let secs = started.elapsed().as_secs();
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        let s = secs % 60;
        format!("{h:02}:{m:02}:{s:02}")
    }

    pub fn cpu_percent_label(&self) -> String {
        format!(
            "{}.{}%",
            self.cpu_percent_tenths / 10,
            self.cpu_percent_tenths % 10
        )
    }

    pub fn online_players(&self) -> Vec<String> {
        self.players.list()
    }

    pub fn history_prev(&mut self) -> Option<&str> {
        self.history.move_prev()
    }

    pub fn history_next(&mut self) -> Option<&str> {
        self.history.move_next()
    }

    pub fn set_filter(&mut self, level_index: i32, keyword: &str) {
        let filter = match level_index {
            1 => LevelFilter::Info,
            2 => LevelFilter::Warn,
            3 => LevelFilter::Error,
            _ => LevelFilter::All,
        };
        self.log_buffer.set_filter(filter, keyword);
    }

    pub fn clear_logs(&mut self) {
        self.log_buffer.clear();
    }

    pub fn export_console_text(&self) -> String {
        let entries = self.log_buffer.displayed_entries();
        let mut out = String::with_capacity(entries.len().saturating_mul(64));
        for (idx, entry) in entries.iter().enumerate() {
            if idx > 0 {
                out.push_str("\r\n");
            }
            out.push_str(entry.level.tag());
            out.push(' ');
            out.push_str(&entry.text);
        }
        out
    }

    pub fn displayed_rows(&self) -> Vec<(String, String, i32)> {
        self.log_buffer
            .displayed_entries()
            .iter()
            .map(|entry| {
                let severity = match entry.level {
                    LogLevel::Info => 0,
                    LogLevel::Warn => 1,
                    LogLevel::Error => 2,
                    LogLevel::System => 3,
                };
                (
                    entry.level.tag().to_owned(),
                    entry.text.to_string(),
                    severity,
                )
            })
            .collect()
    }

    pub fn read_latest_log_lines(server_dir: &Path) -> CoreResult<Vec<String>> {
        let log_path = server_dir
            .join(ServerDefaults::LOGS_DIR)
            .join(ServerDefaults::LATEST_LOG_FILE);
        if !log_path.is_file() {
            return Ok(Vec::new());
        }
        let bytes = SafeFileSystem::read_bytes_bounded(&log_path, MAX_LOG_READ_BYTES)?;
        let content = String::from_utf8_lossy(&bytes);
        Ok(content.lines().map(str::to_owned).collect())
    }

    pub fn push_display_lines(&mut self, lines: &[String]) {
        self.log_buffer.push_batch(lines);
    }

    pub fn ingest_lines(&mut self, raw_lines: &[String]) {
        for raw in raw_lines {
            if is_server_ready_line(raw) {
                self.is_ready = true;
            }
            self.players.observe_clean_line(raw);
        }
        self.log_buffer.push_batch(raw_lines);
    }

    pub fn prepare_start_server(
        servers_root: &Path,
        user_data_dir: &Path,
        server_name: &str,
    ) -> CoreResult<PreparedServerLaunch> {
        let is_en = crate::i18n::is_english_active();
        let cfg = ServerRegistryStore::new(servers_root)
            .find_by_str(server_name)?
            .ok_or_else(|| {
                CoreError::validation(if is_en {
                    format!("Server not found: {server_name}")
                } else {
                    format!("找不到伺服器：{server_name}")
                })
            })?;
        let server_dir = PathBuf::from(cfg.path());
        if !server_dir.is_dir() {
            return Err(CoreError::validation(if is_en {
                format!("Server directory not found: {}", server_dir.display())
            } else {
                format!("找不到伺服器目錄：{}", server_dir.display())
            }));
        }

        let launch_target =
            detect_launch_target(&server_dir, cfg.loader_type()).ok_or_else(|| {
                CoreError::validation(if is_en {
                    "Core launch file not found (e.g., server.jar or win_args.txt)"
                } else {
                    "找不到核心啟動檔（例如 server.jar 或 win_args.txt）"
                })
            })?;
        SafeScriptValidator::validate_jvm_args(cfg.jvm_args())?;
        SafeScriptValidator::validate_launch_target(&server_dir, &launch_target)?;

        let (java_exe, java_major) = if cfg.has_custom_java() {
            let java_cmd = cfg.java_path();
            SafeScriptValidator::validate_java_command(java_cmd)?;
            let major = crate::server_pages::resolve_required_java_major_cached_only(
                user_data_dir,
                cfg.minecraft_version().as_str(),
            );
            (PathBuf::from(java_cmd), major)
        } else {
            let (resolved, major) = crate::server_pages::resolve_java_exe_for_mc(
                user_data_dir,
                cfg.minecraft_version().as_str(),
                "",
            )?;
            (resolved, Some(major))
        };
        let java_display = java_exe.display().to_string();

        let managed_script = server_dir.join(ServerDefaults::START_SERVER_BAT_FILE);
        if managed_script.is_file()
            && let Ok(bytes) = SafeFileSystem::read_bytes_bounded(&managed_script, 256 * 1024)
            && let Ok(raw) = String::from_utf8(bytes)
            && SafeScriptValidator::is_managed_start_script(&raw)
        {
            if cfg.loader_type().descriptor().uses_user_jvm_args_file
                && let Err(err) = msm_infra::config::StartScriptWriter::write_user_jvm_args(
                    &server_dir,
                    cfg.memory_max_mb(),
                    cfg.memory_min_mb(),
                    cfg.jvm_args(),
                    cfg.loader_type(),
                    java_major,
                )
            {
                msm_infra::AppLogger::error_with_detail(
                    "monitor",
                    "Failed to refresh user_jvm_args.txt before launch; continuing startup",
                    &err,
                );
            }
            if let Err(err) = msm_infra::config::StartScriptWriter::write_start_bat(
                &server_dir,
                &msm_infra::config::StartScriptParams {
                    launch_target: &launch_target,
                    memory_max_mb: cfg.memory_max_mb(),
                    memory_min_mb: cfg.effective_min_memory_mb(),
                    java_path: &java_display,
                    jvm_args: cfg.jvm_args(),
                    loader: cfg.loader_type(),
                    java_major,
                },
            ) {
                msm_infra::AppLogger::error_with_detail(
                    "monitor",
                    "Failed to refresh managed start_server.bat before launch; continuing startup",
                    &err,
                );
            }
        }

        let mut args = Vec::new();
        if !JvmOptionPolicy::has_gc_option(cfg.jvm_args()) {
            args.extend(JvmOptionPolicy::recommend_gc_args(
                cfg.memory_max_mb(),
                java_major,
                cfg.loader_type(),
                Some(cfg.jvm_args()),
            ));
        }
        args.extend(cfg.jvm_args().iter().cloned());
        JvmOptionPolicy::add_utf8_encoding_args(&mut args, cfg.jvm_args());
        args.push(format!("-Xms{}M", cfg.effective_min_memory_mb()));
        args.push(format!("-Xmx{}M", cfg.memory_max_mb()));

        if launch_target.starts_with('@') {
            args.push(launch_target);
        } else {
            args.push("-jar".to_owned());
            args.push(launch_target);
        }
        args.push(if cfg.loader_type().descriptor().uses_double_dash_nogui {
            "--nogui".to_owned()
        } else {
            "nogui".to_owned()
        });

        let env_overrides = JvmOptionPolicy::create_server_process_env_overrides(
            std::env::vars().map(|(k, _)| k),
            None,
        );
        let spec = ProcessLaunchSpec {
            program: java_exe,
            args,
            working_dir: server_dir.clone(),
            env_overrides,
            no_window: true,
        };
        Ok(PreparedServerLaunch {
            server_dir,
            java_display,
            spec,
        })
    }

    pub fn spawn_prepared_server(
        &mut self,
        prepared: PreparedServerLaunch,
        user_data_dir: &Path,
    ) -> CoreResult<u32> {
        let is_en = crate::i18n::is_english_active();
        if self.process.is_some() {
            return Err(CoreError::process(crate::i18n::tr_active(
                "伺服器已在執行中",
                "Server is already running",
            )));
        }
        let managed = ProcessRunner::new().spawn_managed(&prepared.spec)?;
        let pid = managed.pid();
        self.server_dir = prepared.server_dir;
        self.process = Some(managed);
        self.is_ready = false;
        self.players.clear();
        self.memory_mb = 0;
        self.cpu_percent_tenths = 0;
        self.last_cpu_sample = None;
        self.last_stats_tick = None;
        self.started_at = Some(Instant::now());

        let running = RunningServerRegistry::with_win32(user_data_dir);
        if let Err(err) = running.record(&self.server_name, pid) {
            let msg = if is_en {
                format!("Failed to write running-server registry: {err}")
            } else {
                format!("寫入執行中登記表失敗：{err}")
            };
            msm_infra::AppLogger::warn_with_detail(
                "monitor",
                "Failed to write running-server registry",
                &err,
            );
            self.pending_warnings.push(msg);
        }

        let start_line = if is_en {
            format!(
                "[System] Server started (PID {pid}, Java: {}), waiting for ready signal...",
                prepared.java_display
            )
        } else {
            format!(
                "[System] 已啟動伺服器（PID {pid}，Java：{}），等待就緒訊號...",
                prepared.java_display
            )
        };
        self.ingest_lines(&[start_line]);
        Ok(pid)
    }

    pub fn start_server(&mut self, servers_root: &Path, user_data_dir: &Path) -> CoreResult<u32> {
        if self.process.is_some() {
            return Err(CoreError::process(crate::i18n::tr_active(
                "伺服器已在執行中",
                "Server is already running",
            )));
        }
        let prepared = Self::prepare_start_server(servers_root, user_data_dir, &self.server_name)?;
        self.spawn_prepared_server(prepared, user_data_dir)
    }

    pub fn send_command(&mut self, raw_cmd: &str) -> CoreResult<()> {
        let trimmed = raw_cmd.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        if trimmed.bytes().any(|b| matches!(b, b'\r' | b'\n' | b'\0')) {
            return Err(CoreError::validation(crate::i18n::tr_active(
                "指令不可包含換行或空字元",
                "Command cannot contain newlines or null characters",
            )));
        }
        let Some(proc) = self.process.as_ref() else {
            return Err(CoreError::process(crate::i18n::tr_active(
                "伺服器目前未在執行中，無法送出指令",
                "Server is not running; cannot send command",
            )));
        };
        proc.write_stdin_line(trimmed)?;
        self.history.push(trimmed);
        self.ingest_lines(&[format!("[System] > {trimmed}")]);
        Ok(())
    }

    pub fn stop_server(&mut self) -> CoreResult<()> {
        self.send_command("stop")
    }

    pub fn force_kill(&mut self, user_data_dir: &Path) -> CoreResult<()> {
        let Some(proc) = self.process.as_ref() else {
            return Ok(());
        };
        let pid = proc.pid();
        let is_en = crate::i18n::is_english_active();
        if let Err(err) = proc.kill() {
            AppLogger::error_with_detail(
                "monitor",
                format!("Failed to force-stop child process ({})", self.server_name),
                &err,
            );
            return Err(err);
        }
        let exit_deadline = Instant::now() + std::time::Duration::from_secs(10);
        loop {
            match proc.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < exit_deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                Ok(None) => {
                    return Err(CoreError::process(if is_en {
                        format!(
                            "Force-stop signal sent, but server process PID {pid} did not confirm exit within 10 seconds"
                        )
                    } else {
                        format!("已送出強制終止，但伺服器行程 PID {pid} 在 10 秒內仍未確認退出")
                    }));
                }
                Err(err) => {
                    AppLogger::error_with_detail(
                        "monitor",
                        format!("Failed to confirm exit of server process PID {pid}"),
                        &err,
                    );
                    return Err(err);
                }
            }
        }
        if let Some(proc) = self.process.take()
            && !proc.join_output_readers_timeout(std::time::Duration::from_secs(3))
        {
            AppLogger::warn(
                "monitor",
                format!(
                    "Timed out waiting for output reader threads after force-stop ({}); skipping blocking wait",
                    self.server_name
                ),
            );
        }
        if let Err(err) = RunningServerRegistry::with_win32(user_data_dir).remove(&self.server_name)
        {
            let msg = if is_en {
                format!(
                    "Failed to clean up running-server registry ({}): {err}",
                    self.server_name
                )
            } else {
                format!("清理執行中伺服器登記表失敗 ({})：{err}", self.server_name)
            };
            AppLogger::warn_with_detail(
                "monitor",
                format!(
                    "Failed to clean up running-server registry ({})",
                    self.server_name
                ),
                &err,
            );
            self.pending_warnings.push(msg);
        }
        let kill_line = if is_en {
            format!("[System] Server process force-stopped (PID={pid})")
        } else {
            format!("[System] 已強制終止伺服器行程（PID={pid}）")
        };
        self.ingest_lines(&[kill_line]);
        self.is_ready = false;
        self.memory_mb = 0;
        self.cpu_percent_tenths = 0;
        self.last_cpu_sample = None;
        self.last_stats_tick = None;
        self.started_at = None;
        self.players.clear();
        Ok(())
    }

    pub fn check_port_available(server_dir: &Path) -> CoreResult<u16> {
        let (bind_ip, port) = read_server_bind_endpoint(server_dir);
        let host = bind_ip.as_deref().unwrap_or("0.0.0.0");
        std::net::TcpListener::bind((host, port)).map_err(|_| {
            CoreError::process(if crate::i18n::is_english_active() {
                format!(
                    "Port {host}:{port} is already in use by another program. Stop that program or change server-port / server-ip in server.properties."
                )
            } else {
                format!(
                    "通訊埠 {host}:{port} 已被其他程式佔用，請先關閉該程式或修改 server.properties 的 server-port / server-ip"
                )
            })
        })?;
        Ok(port)
    }

    pub fn poll_process_detailed(&mut self, user_data_dir: &Path) -> MonitorPollDelta {
        let mut delta = MonitorPollDelta::default();
        let (drained, pid, exit_status) = {
            let Some(proc) = self.process.as_ref() else {
                return delta;
            };
            let exit_status = match proc.try_wait() {
                Ok(status) => status,
                Err(err) => {
                    AppLogger::warn_with_detail(
                        "monitor",
                        format!(
                            "Failed to query process status for server '{}'",
                            self.server_name
                        ),
                        &err,
                    );
                    None
                }
            };
            (proc.drain_output_lines(), proc.pid(), exit_status)
        };

        let prev_ready = self.is_ready;
        let _ = self.players.take_dirty();
        let prev_displayed_len = self.log_buffer.displayed_entries().len();

        if !drained.is_empty() {
            let texts: Vec<String> = drained.into_iter().map(|l| l.text).collect();
            self.apply_drained_log_lines(texts, prev_displayed_len, &mut delta);
        }

        if self.is_ready != prev_ready {
            delta.state_changed = true;
        }
        if self.players.take_dirty() {
            delta.players_changed = true;
        }

        self.sample_process_resources(pid, &mut delta);

        if let Some(exit_code) = exit_status {
            self.handle_process_exit(exit_code, user_data_dir, &mut delta);
        }

        delta
    }

    fn apply_drained_log_lines(
        &mut self,
        texts: Vec<String>,
        prev_displayed_len: usize,
        delta: &mut MonitorPollDelta,
    ) {
        self.ingest_lines(&texts);
        delta.raw_output_lines.extend(texts);
        delta.console_changed = true;
        let disp = self.log_buffer.displayed_entries();
        let raw_len = delta.raw_output_lines.len();
        let to_row = |entry: &crate::console_log::LogEntry| {
            let severity = match entry.level {
                LogLevel::Info => 0,
                LogLevel::Warn => 1,
                LogLevel::Error => 2,
                LogLevel::System => 3,
            };
            (
                entry.level.tag().to_owned(),
                entry.text.to_string(),
                severity,
            )
        };
        if self.log_buffer.is_unfiltered()
            && disp.len() >= prev_displayed_len
            && disp.len() < DEFAULT_HIGH_WATERMARK
        {
            delta.appended_rows = disp.iter().skip(prev_displayed_len).map(to_row).collect();
        } else if self.log_buffer.is_unfiltered()
            && prev_displayed_len > 0
            && raw_len <= disp.len()
            && raw_len <= 256
        {
            let tail_start = disp.len().saturating_sub(raw_len);
            let removed = prev_displayed_len.saturating_sub(tail_start);
            if removed <= prev_displayed_len && disp.len() == prev_displayed_len + raw_len - removed
            {
                delta.removed_head_count = removed;
                delta.appended_rows = disp.iter().skip(tail_start).map(to_row).collect();
            } else {
                delta.full_console_rebuild = true;
            }
        } else {
            delta.full_console_rebuild = true;
        }
    }

    fn sample_process_resources(&mut self, pid: u32, delta: &mut MonitorPollDelta) {
        let now = Instant::now();
        let should_sample_stats = self
            .last_stats_tick
            .is_none_or(|prev| now.duration_since(prev) >= std::time::Duration::from_secs(1));
        if !should_sample_stats {
            return;
        }
        self.last_stats_tick = Some(now);
        let inspector = Win32ProcessInspector::new();
        match inspector.query_resources(pid) {
            Ok(snapshot) => {
                self.last_stats_error_logged = false;
                let mem_bytes = if snapshot.private_working_set_bytes > 0 {
                    snapshot.private_working_set_bytes
                } else if snapshot.private_bytes > 0 {
                    snapshot.private_bytes
                } else {
                    snapshot.working_set_bytes
                };
                self.memory_mb = mem_bytes / (1024 * 1024);
                let total_100ns = snapshot
                    .kernel_time_100ns
                    .saturating_add(snapshot.user_time_100ns);
                if let Some((prev_100ns, prev_at)) = self.last_cpu_sample {
                    let elapsed_100ns = now.duration_since(prev_at).as_nanos() as f64 / 100.0;
                    if elapsed_100ns >= 100_000.0 {
                        let logical_cores = cached_logical_cpu_cores();
                        let diff = total_100ns.saturating_sub(prev_100ns) as f64;
                        let pct =
                            ((diff / (elapsed_100ns * logical_cores)) * 100.0).clamp(0.0, 100.0);
                        self.cpu_percent_tenths = (pct * 10.0).round() as u32;
                        self.last_cpu_sample = Some((total_100ns, now));
                    }
                } else {
                    self.last_cpu_sample = Some((total_100ns, now));
                }
            }
            Err(err) => {
                if !self.last_stats_error_logged {
                    self.last_stats_error_logged = true;
                    msm_infra::AppLogger::warn_with_detail(
                        "monitor",
                        format!(
                            "Failed to read resource snapshot for server '{}' (PID {pid})",
                            self.server_name
                        ),
                        &err,
                    );
                }
            }
        }
        delta.stats_changed = true;
    }

    fn handle_process_exit(
        &mut self,
        exit_code: i32,
        user_data_dir: &Path,
        delta: &mut MonitorPollDelta,
    ) {
        if let Some(finished) = self.process.take() {
            if !finished.join_output_readers_timeout(std::time::Duration::from_secs(3)) {
                msm_infra::AppLogger::warn(
                    "monitor",
                    format!(
                        "Timed out waiting for output reader threads for server '{}'; skipping blocking wait",
                        self.server_name
                    ),
                );
            }
            let tail = finished.drain_output_lines();
            if !tail.is_empty() {
                let texts: Vec<String> = tail.into_iter().map(|l| l.text).collect();
                self.ingest_lines(&texts);
                delta.raw_output_lines.extend(texts);
            }
        }
        self.is_ready = false;
        self.memory_mb = 0;
        self.cpu_percent_tenths = 0;
        self.last_cpu_sample = None;
        self.last_stats_tick = None;
        self.started_at = None;
        self.players.clear();

        let is_en = crate::i18n::is_english_active();
        let running = RunningServerRegistry::with_win32(user_data_dir);
        if let Err(err) = running.remove(&self.server_name) {
            let msg = if is_en {
                format!(
                    "Failed to remove running-server registry entry ({}): {err}",
                    self.server_name
                )
            } else {
                format!("移除執行中登記表失敗 ({})：{err}", self.server_name)
            };
            msm_infra::AppLogger::warn_with_detail(
                "monitor",
                format!(
                    "Failed to remove running-server registry entry ({})",
                    self.server_name
                ),
                &err,
            );
            self.pending_warnings.push(msg);
        }
        let stop_line = if is_en {
            format!("[System] Server stopped (exit code {exit_code})")
        } else {
            format!("[System] 伺服器已停止（結束代碼 {exit_code}）")
        };
        self.ingest_lines(&[stop_line]);
        delta.state_changed = true;
        delta.players_changed = true;
        delta.console_changed = true;
        delta.full_console_rebuild = true;
        delta.appended_rows.clear();
    }
}

pub fn stop_all_sessions(
    sessions: &mut Vec<ServerMonitorSession>,
    user_data_dir: &Path,
    graceful_timeout: std::time::Duration,
    force_kill_on_timeout: bool,
) -> Vec<ServerMonitorSession> {
    for s in sessions.iter_mut() {
        if s.is_running()
            && let Err(err) = s.stop_server()
        {
            AppLogger::warn_with_detail(
                "monitor",
                format!("Failed to send stop command to '{}'", s.server_name()),
                &err,
            );
        }
    }
    let deadline = Instant::now() + graceful_timeout;
    while sessions.iter().any(ServerMonitorSession::is_running) && Instant::now() < deadline {
        for s in sessions.iter_mut() {
            if s.is_running() {
                let _ = s.poll_process_detailed(user_data_dir);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    if force_kill_on_timeout {
        let mut failed = Vec::new();
        for mut s in std::mem::take(sessions) {
            if s.is_running() {
                if let Err(err) = s.force_kill(user_data_dir) {
                    AppLogger::error_with_detail(
                        "monitor",
                        format!("Failed to force-stop server ({})", s.server_name()),
                        &err,
                    );
                    failed.push(s);
                } else if s.is_running() {
                    failed.push(s);
                }
            }
        }
        failed
    } else {
        let taken = std::mem::take(sessions);
        taken
            .into_iter()
            .filter(ServerMonitorSession::is_running)
            .collect()
    }
}

fn extract_player_name(line: &str, suffix: &str) -> Option<String> {
    let idx = line.find(suffix)?;
    let before = line[..idx].trim_end();
    let candidate = before.split_whitespace().last()?;
    let clean = candidate.trim_start_matches(':').trim();
    if clean.is_empty()
        || clean.len() > 32
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return None;
    }
    Some(clean.to_owned())
}

pub fn is_player_list_command(raw_cmd: &str) -> bool {
    let trimmed = raw_cmd.trim().trim_start_matches('/').trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut parts = trimmed.split_whitespace();
    let Some(first) = parts.next() else {
        return false;
    };
    let cmd = first.to_ascii_lowercase();
    if matches!(
        cmd.as_str(),
        "op" | "deop" | "kick" | "ban" | "pardon" | "ban-ip" | "pardon-ip"
    ) {
        return true;
    }
    if cmd == "whitelist"
        && let Some(sub) = parts.next()
    {
        return matches!(sub.to_ascii_lowercase().as_str(), "add" | "remove");
    }
    false
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerRosterEntry {
    pub name: String,
    pub is_online: bool,
    pub is_op: bool,
    pub is_whitelisted: bool,
    pub is_banned: bool,
}

type PlayerBundleStamp = [(Option<std::time::SystemTime>, u64); 5];
type PlayerBundleCacheEntry = (
    PlayerBundleStamp,
    std::sync::Arc<msm_infra::servers::ServerPlayerConfigBundle>,
);
type PlayerBundleCacheMap = std::collections::HashMap<PathBuf, PlayerBundleCacheEntry>;

static PLAYER_BUNDLE_CACHE: std::sync::LazyLock<std::sync::Mutex<PlayerBundleCacheMap>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

fn player_bundle_mtime_stamp(server_dir: &Path) -> PlayerBundleStamp {
    const FILES: [&str; 5] = [
        "ops.json",
        "whitelist.json",
        "banned-players.json",
        "banned-ips.json",
        "usercache.json",
    ];
    let mut stamp = [(None, 0u64); 5];
    for (slot, name) in stamp.iter_mut().zip(FILES) {
        if let Ok(meta) = fs::metadata(server_dir.join(name)) {
            *slot = (meta.modified().ok(), meta.len());
        }
    }
    stamp
}

fn load_player_bundle_cached(
    server_dir: &Path,
) -> std::sync::Arc<msm_infra::servers::ServerPlayerConfigBundle> {
    let key = PathBuf::from(server_dir.to_string_lossy().to_ascii_lowercase());
    let stamp = player_bundle_mtime_stamp(server_dir);
    if let Ok(guard) = PLAYER_BUNDLE_CACHE.lock()
        && let Some((cached_stamp, bundle)) = guard.get(&key)
        && *cached_stamp == stamp
    {
        return std::sync::Arc::clone(bundle);
    }
    let loaded =
        std::sync::Arc::new(ServerPlayerConfigStore::load_bundle(server_dir).unwrap_or_default());
    if let Ok(mut guard) = PLAYER_BUNDLE_CACHE.lock() {
        if !guard.contains_key(&key)
            && guard.len() >= 16
            && let Some(evict) = guard.keys().next().cloned()
        {
            guard.remove(&evict);
        }
        guard.insert(key, (stamp, std::sync::Arc::clone(&loaded)));
    }
    loaded
}

pub fn build_player_roster(server_dir: &Path, online_players: &[String]) -> Vec<PlayerRosterEntry> {
    let online_set: std::collections::HashSet<String> = online_players
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    let bundle = load_player_bundle_cached(server_dir);

    let op_set: std::collections::HashSet<String> = bundle
        .operators
        .iter()
        .map(|e| e.name.to_ascii_lowercase())
        .collect();
    let wl_set: std::collections::HashSet<String> = bundle
        .whitelist
        .iter()
        .map(|e| e.name.to_ascii_lowercase())
        .collect();
    let ban_set: std::collections::HashSet<String> = bundle
        .banned_players
        .iter()
        .map(|e| e.name.to_ascii_lowercase())
        .collect();

    let mut canonical_names: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();
    for name in online_players {
        if !name.trim().is_empty() {
            canonical_names.insert(name.to_ascii_lowercase(), name.clone());
        }
    }
    for name in bundle
        .user_cache
        .iter()
        .map(|e| &e.name)
        .chain(bundle.operators.iter().map(|e| &e.name))
        .chain(bundle.whitelist.iter().map(|e| &e.name))
        .chain(bundle.banned_players.iter().map(|e| &e.name))
    {
        if !name.trim().is_empty() {
            canonical_names
                .entry(name.to_ascii_lowercase())
                .or_insert_with(|| name.clone());
        }
    }

    let mut rows: Vec<PlayerRosterEntry> = canonical_names
        .into_iter()
        .map(|(lower, name)| PlayerRosterEntry {
            name,
            is_online: online_set.contains(&lower),
            is_op: op_set.contains(&lower),
            is_whitelisted: wl_set.contains(&lower),
            is_banned: ban_set.contains(&lower),
        })
        .collect();

    rows.sort_unstable_by(|a, b| {
        b.is_online.cmp(&a.is_online).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });
    rows
}

// Always read via ServerPropertiesStore::load() to keep os error 32 retries and size caps.
pub fn read_server_bind_endpoint(server_dir: &Path) -> (Option<String>, u16) {
    let props_path = server_dir.join(ServerDefaults::SERVER_PROPERTIES_FILE);
    let doc = match msm_infra::config::ServerPropertiesStore::load(server_dir) {
        Ok(doc) => doc,
        Err(err) => {
            if props_path.exists() {
                msm_infra::AppLogger::warn_with_detail(
                    "monitor",
                    "Failed to read server.properties; falling back to default 0.0.0.0:25565",
                    &err,
                );
            }
            return (None, 25565);
        }
    };
    let server_ip = doc
        .get("server-ip")
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty());
    let port = doc
        .get("server-port")
        .and_then(|v| v.trim().parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(25565);
    (server_ip, port)
}
