//! 伺服器監控工作階段：高頻主控台緩衝、指令歷史、線上玩家追蹤、崩潰報告與行程監控。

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

/// 主控台指令輸入歷史（支援上下鍵切換與連續重複過濾）。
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

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// 透過主控台訊息追蹤的即時線上玩家集合。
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

    pub fn count(&self) -> usize {
        self.players.len()
    }
}

/// 靜態玩家名單檔案摘要（ops.json、whitelist.json、banned-players.json）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerListsSummary {
    pub op_names: Vec<String>,
    pub whitelist_names: Vec<String>,
    pub banned_names: Vec<String>,
    pub banned_ips: Vec<String>,
}

/// 讀取指定伺服器的管理員、白名單與封鎖玩家名單。
pub fn load_player_lists_summary(server_dir: &Path) -> PlayerListsSummary {
    let Ok(bundle) = ServerPlayerConfigStore::load_bundle(server_dir) else {
        return PlayerListsSummary::default();
    };
    PlayerListsSummary {
        op_names: bundle.operators.into_iter().map(|e| e.name).collect(),
        whitelist_names: bundle.whitelist.into_iter().map(|e| e.name).collect(),
        banned_names: bundle.banned_players.into_iter().map(|e| e.name).collect(),
        banned_ips: bundle.banned_ips.into_iter().map(|e| e.ip).collect(),
    }
}

/// 玩家名單分類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerListKind {
    Ops,
    Whitelist,
    Banned,
    BannedIps,
}

/// 將玩家新增至指定名單並原子寫入（自動從 usercache.json 補齊 UUID）。
pub fn add_player_to_list(
    server_dir: &Path,
    kind: PlayerListKind,
    player_name: &str,
) -> CoreResult<()> {
    let name = player_name.trim();
    if name.is_empty() {
        return Err(CoreError::validation("玩家名稱不可為空"));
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

/// 從指定名單移除玩家並原子寫入。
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

/// 崩潰報告清單項目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashReportItem {
    pub file_name: String,
    pub size_bytes: u64,
    pub size_label: String,
}

/// 列舉 crash-reports/*.txt（依修改時間由新到舊）。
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
        let size_bytes = meta.len();
        let size_label = if size_bytes >= 1024 {
            format!("{:.1} KB", size_bytes as f64 / 1024.0)
        } else {
            format!("{size_bytes} B")
        };
        items.push((
            modified,
            CrashReportItem {
                file_name: name.to_owned(),
                size_bytes,
                size_label,
            },
        ));
    }

    items.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.file_name.cmp(&a.1.file_name))
    });
    items.into_iter().map(|(_, item)| item).collect()
}

/// 安全讀取單份崩潰報告（拒絕路徑分隔字元與 ..，上限 2 MB）。
pub fn read_crash_report(server_dir: &Path, file_name: &str) -> CoreResult<String> {
    let safe_name = SafeFileSystem::sanitize_single_file_name(file_name)
        .map_err(|_| CoreError::validation("崩潰報告檔名無效或包含非法路徑"))?;

    let path = server_dir
        .join(ServerDefaults::CRASH_REPORTS_DIR)
        .join(safe_name);
    let bytes = SafeFileSystem::read_bytes_bounded(&path, MAX_LOG_READ_BYTES)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// 安全刪除單份崩潰報告。
pub fn delete_crash_report(server_dir: &Path, file_name: &str) -> CoreResult<()> {
    let safe_name = SafeFileSystem::sanitize_single_file_name(file_name)
        .map_err(|_| CoreError::validation("崩潰報告檔名無效或包含非法路徑"))?;
    let target = server_dir
        .join(ServerDefaults::CRASH_REPORTS_DIR)
        .join(&safe_name);
    if !target.is_file() {
        return Err(CoreError::validation(format!(
            "找不到崩潰報告：{safe_name}"
        )));
    }
    fs::remove_file(&target).map_err(|e| CoreError::io(format!("刪除崩潰報告失敗：{e}")))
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

/// 監控輪詢增量結果（區分數值更新、主控台新行、玩家變動與狀態切換，避免每秒無謂重建整顆 UI 模型與重讀 JSON）。
#[derive(Debug, Clone, Default)]
pub struct MonitorPollDelta {
    pub stats_changed: bool,
    pub console_changed: bool,
    pub players_changed: bool,
    pub state_changed: bool,
    pub appended_rows: Vec<(String, String, i32)>,
    pub removed_head_count: usize,
    pub full_console_rebuild: bool,
    /// 本輪未經等級／關鍵字篩選與行數截斷的原始輸出行（供熱備份狀態機判讀）。
    pub raw_output_lines: Vec<String>,
}

impl MonitorPollDelta {
    #[must_use]
    pub fn any_changed(&self) -> bool {
        self.stats_changed || self.console_changed || self.players_changed || self.state_changed
    }
}

/// 背景準備完成、可供 UI 主執行緒快速拉起的伺服器啟動規格。
pub struct PreparedServerLaunch {
    pub server_dir: PathBuf,
    pub java_display: String,
    pub spec: ProcessLaunchSpec,
}

/// 單一伺服器的監控工作階段。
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
    started_at: Option<Instant>,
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
            started_at: None,
        }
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

    /// 匯出目前顯示中的主控台純文字（單一預估容量緩衝區，減少中間配置）。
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

    /// 回傳符合目前篩選條件的主控台列 (tag, text, severity)。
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

    /// 讀取 logs/latest.log 載入最近紀錄（上限 2 MB）。
    pub fn load_latest_log(&mut self) -> CoreResult<usize> {
        let log_path = self
            .server_dir
            .join(ServerDefaults::LOGS_DIR)
            .join(ServerDefaults::LATEST_LOG_FILE);
        if !log_path.is_file() {
            return Ok(0);
        }
        let bytes = SafeFileSystem::read_bytes_bounded(&log_path, MAX_LOG_READ_BYTES)?;
        let content = String::from_utf8_lossy(&bytes);
        let lines: Vec<String> = content.lines().map(str::to_owned).collect();
        let count = lines.len();
        self.ingest_lines(&lines);
        Ok(count)
    }

    /// 灌入一批原始輸出行，同步更新主控台、就緒狀態與線上玩家。
    pub fn ingest_lines(&mut self, raw_lines: &[String]) {
        let prev_len = self.log_buffer.all_entries().len();
        self.log_buffer.push_batch(raw_lines);
        let all = self.log_buffer.all_entries();
        let start = if all.len() >= raw_lines.len() {
            all.len() - raw_lines.len()
        } else {
            prev_len.min(all.len())
        };
        for entry in all.iter().skip(start) {
            if is_server_ready_line(&entry.text) {
                self.is_ready = true;
            }
            self.players.observe_clean_line(&entry.text);
        }
    }

    /// 於背景執行緒完成 Java 解析、參數驗證與啟動規格組裝（避免 UI 執行緒卡在 HTTP 或磁碟掃描）。
    pub fn prepare_start_server(
        servers_root: &Path,
        user_data_dir: &Path,
        server_name: &str,
    ) -> CoreResult<PreparedServerLaunch> {
        let cfg = ServerRegistryStore::new(servers_root)
            .find_by_str(server_name)?
            .ok_or_else(|| CoreError::validation(format!("找不到伺服器：{server_name}")))?;
        let server_dir = PathBuf::from(cfg.path());
        if !server_dir.is_dir() {
            return Err(CoreError::validation(format!(
                "找不到伺服器目錄：{}",
                server_dir.display()
            )));
        }

        let launch_target =
            detect_launch_target(&server_dir, cfg.loader_type()).ok_or_else(|| {
                CoreError::validation("找不到核心啟動檔（例如 server.jar 或 win_args.txt）")
            })?;
        SafeScriptValidator::validate_jvm_args(cfg.jvm_args())?;
        SafeScriptValidator::validate_launch_target(&server_dir, &launch_target)?;

        let java_exe = if cfg.has_custom_java() {
            let java_cmd = cfg.java_path();
            SafeScriptValidator::validate_java_command(java_cmd)?;
            PathBuf::from(java_cmd)
        } else {
            let (resolved, _) = crate::server_pages::resolve_java_exe_for_mc(
                user_data_dir,
                cfg.minecraft_version().as_str(),
                "",
            )?;
            resolved
        };
        let java_display = java_exe.display().to_string();

        let mut args = Vec::new();
        if !JvmOptionPolicy::has_gc_option(cfg.jvm_args()) {
            args.extend(JvmOptionPolicy::recommend_gc_args(
                cfg.memory_max_mb(),
                None,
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

    /// 以背景準備完成的啟動規格快速拉起子行程。
    pub fn spawn_prepared_server(
        &mut self,
        prepared: PreparedServerLaunch,
        user_data_dir: &Path,
    ) -> CoreResult<u32> {
        if self.process.is_some() {
            return Err(CoreError::process("伺服器已在執行中"));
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
            msm_infra::AppLogger::warn("monitor", format!("寫入執行中登記失敗：{err}"));
        }

        self.ingest_lines(&[format!(
            "[System] 已啟動伺服器（PID {pid}，Java：{}），等待就緒訊號...",
            prepared.java_display
        )]);
        Ok(pid)
    }

    /// 啟動伺服器子行程（無黑窗、淨化環境變數、寫入 running_servers.json）。
    pub fn start_server(&mut self, servers_root: &Path, user_data_dir: &Path) -> CoreResult<u32> {
        if self.process.is_some() {
            return Err(CoreError::process("伺服器已在執行中"));
        }
        let prepared = Self::prepare_start_server(servers_root, user_data_dir, &self.server_name)?;
        self.spawn_prepared_server(prepared, user_data_dir)
    }

    /// 傳送指令至執行中伺服器的標準輸入並記入歷史。
    pub fn send_command(&mut self, raw_cmd: &str) -> CoreResult<()> {
        let trimmed = raw_cmd.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let Some(proc) = self.process.as_ref() else {
            return Err(CoreError::process("伺服器目前未在執行中，無法送出指令"));
        };
        proc.write_stdin_line(trimmed)?;
        self.history.push(trimmed);
        self.ingest_lines(&[format!("[System] > {trimmed}")]);
        Ok(())
    }

    /// 優雅停止伺服器（送出 stop 指令）。
    pub fn stop_server(&mut self) -> CoreResult<()> {
        self.send_command("stop")
    }

    /// 強制終止伺服器行程並移除 running_servers.json 登記。
    /// 若 `kill()` 失敗，保留 `self.process` 與執行中登記，讓上層仍能追蹤並阻止誤刪資料。
    pub fn force_kill(&mut self, user_data_dir: &Path) -> CoreResult<()> {
        let Some(proc) = self.process.as_ref() else {
            return Ok(());
        };
        let pid = proc.pid();
        if let Err(err) = proc.kill() {
            AppLogger::error(
                "monitor",
                format!("強制終止子行程失敗 ({})：{err}", self.server_name),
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
                    return Err(CoreError::process(format!(
                        "已送出強制終止，但伺服器行程 PID {pid} 在 10 秒內仍未確認退出"
                    )));
                }
                Err(err) => {
                    AppLogger::error(
                        "monitor",
                        format!("無法確認伺服器行程 PID {pid} 已退出：{err}"),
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
                    "強制終止後等待輸出讀取執行緒逾時 ({})，略過阻塞等待",
                    self.server_name
                ),
            );
        }
        if let Err(err) = RunningServerRegistry::with_win32(user_data_dir).remove(&self.server_name)
        {
            AppLogger::warn(
                "monitor",
                format!("清理執行中伺服器登記表失敗 ({})：{err}", self.server_name),
            );
        }
        self.ingest_lines(&[format!("[System] 已強制終止伺服器行程（PID={pid}）")]);
        self.is_ready = false;
        self.memory_mb = 0;
        self.cpu_percent_tenths = 0;
        self.last_cpu_sample = None;
        self.last_stats_tick = None;
        self.started_at = None;
        self.players.clear();
        Ok(())
    }

    /// 檢查 server.properties 設定的 server-port（預設 25565）目前是否可綁定。
    pub fn check_port_available(server_dir: &Path) -> CoreResult<u16> {
        let port = msm_infra::ServerPropertiesStore::load(server_dir)
            .ok()
            .and_then(|props| {
                props
                    .get("server-port")
                    .and_then(|v| v.trim().parse::<u16>().ok())
            })
            .unwrap_or(25565);
        std::net::TcpListener::bind(("0.0.0.0", port)).map_err(|_| {
            CoreError::process(format!(
                "通訊埠 {port} 已被其他程式佔用，請先關閉該程式或修改 server.properties 的 server-port"
            ))
        })?;
        Ok(port)
    }

    /// 輪詢輸出串流、資源使用率與行程結束狀態。回傳 true 代表狀態或畫面有更新。
    pub fn poll_process(&mut self, user_data_dir: &Path) -> bool {
        self.poll_process_detailed(user_data_dir).any_changed()
    }

    /// 輪詢背景子行程並回傳細粒度變動旗標與增量主控台列。
    pub fn poll_process_detailed(&mut self, user_data_dir: &Path) -> MonitorPollDelta {
        let mut delta = MonitorPollDelta::default();
        let (drained, pid, exit_status) = {
            let Some(proc) = self.process.as_ref() else {
                return delta;
            };
            (
                proc.drain_output_lines(),
                proc.pid(),
                proc.try_wait().ok().flatten(),
            )
        };

        let prev_ready = self.is_ready;
        let _ = self.players.take_dirty();
        let prev_displayed_len = self.log_buffer.displayed_entries().len();

        if !drained.is_empty() {
            let texts: Vec<String> = drained.into_iter().map(|l| l.text).collect();
            self.ingest_lines(&texts);
            delta.raw_output_lines.extend(texts);
            delta.console_changed = true;
            let disp = self.log_buffer.displayed_entries();
            let raw_len = delta.raw_output_lines.len();
            if self.log_buffer.is_unfiltered()
                && disp.len() >= prev_displayed_len
                && disp.len() < DEFAULT_HIGH_WATERMARK
            {
                delta.appended_rows = disp
                    .iter()
                    .skip(prev_displayed_len)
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
                    .collect();
            } else if self.log_buffer.is_unfiltered()
                && prev_displayed_len > 0
                && raw_len <= disp.len()
                && raw_len <= 256
            {
                let tail_start = disp.len().saturating_sub(raw_len);
                let removed = prev_displayed_len.saturating_sub(tail_start);
                if removed <= prev_displayed_len
                    && disp.len() == prev_displayed_len + raw_len - removed
                {
                    delta.removed_head_count = removed;
                    delta.appended_rows = disp
                        .iter()
                        .skip(tail_start)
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
                        .collect();
                } else {
                    delta.full_console_rebuild = true;
                }
            } else {
                delta.full_console_rebuild = true;
            }
        }

        if self.is_ready != prev_ready {
            delta.state_changed = true;
        }
        if self.players.take_dirty() {
            delta.players_changed = true;
        }

        let now = Instant::now();
        let should_sample_stats = self
            .last_stats_tick
            .is_none_or(|prev| now.duration_since(prev) >= std::time::Duration::from_secs(1));
        if should_sample_stats {
            self.last_stats_tick = Some(now);
            let inspector = Win32ProcessInspector::new();
            if let Ok(snapshot) = inspector.query_resources(pid) {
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
            delta.stats_changed = true;
        }

        if let Some(exit_code) = exit_status {
            if let Some(finished) = self.process.take() {
                finished.join_output_readers();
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

            let running = RunningServerRegistry::with_win32(user_data_dir);
            if let Err(err) = running.remove(&self.server_name) {
                msm_infra::AppLogger::warn("monitor", format!("移除執行中登記失敗：{err}"));
            }
            self.ingest_lines(&[format!("[System] 伺服器已停止（結束代碼 {exit_code}）")]);
            delta.state_changed = true;
            delta.players_changed = true;
            delta.console_changed = true;
            delta.full_console_rebuild = true;
            delta.appended_rows.clear();
        }

        delta
    }
}

/// 向多個執行中監控工作階段送出 stop 並於指定逾時內等待優雅退出。
/// 若 `force_kill_on_timeout` 為 true，逾時後強制結束並回傳空陣列；
/// 否則回傳尚未退出的工作階段，供呼叫端決定繼續等待或強制結束。
pub fn stop_all_sessions(
    sessions: &mut Vec<ServerMonitorSession>,
    user_data_dir: &Path,
    graceful_timeout: std::time::Duration,
    force_kill_on_timeout: bool,
) -> Vec<ServerMonitorSession> {
    for s in sessions.iter_mut() {
        if s.is_running() {
            let _ = s.stop_server();
        }
    }
    let deadline = Instant::now() + graceful_timeout;
    while sessions.iter().any(ServerMonitorSession::is_running) && Instant::now() < deadline {
        for s in sessions.iter_mut() {
            if s.is_running() {
                let _ = s.poll_process(user_data_dir);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    if force_kill_on_timeout {
        let mut failed = Vec::new();
        for mut s in std::mem::take(sessions) {
            if s.is_running() {
                if let Err(err) = s.force_kill(user_data_dir) {
                    AppLogger::error(
                        "monitor",
                        format!("強制終止伺服器失敗 ({})：{err}", s.server_name()),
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

/// 監控頁整合玩家列表項目（合併線上追蹤、usercache.json、ops.json、whitelist.json、banned-players.json）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerRosterEntry {
    pub name: String,
    pub is_online: bool,
    pub is_op: bool,
    pub is_whitelisted: bool,
    pub is_banned: bool,
}

type PlayerBundleStamp = [Option<std::time::SystemTime>; 5];

static PLAYER_BUNDLE_CACHE: std::sync::LazyLock<
    std::sync::Mutex<
        Option<(
            PathBuf,
            PlayerBundleStamp,
            msm_infra::servers::ServerPlayerConfigBundle,
        )>,
    >,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(None));

fn player_bundle_mtime_stamp(server_dir: &Path) -> PlayerBundleStamp {
    const FILES: [&str; 5] = [
        "ops.json",
        "whitelist.json",
        "banned-players.json",
        "banned-ips.json",
        "usercache.json",
    ];
    let mut stamp = [None; 5];
    for (slot, name) in stamp.iter_mut().zip(FILES) {
        *slot = fs::metadata(server_dir.join(name))
            .ok()
            .and_then(|m| m.modified().ok());
    }
    stamp
}

fn load_player_bundle_cached(server_dir: &Path) -> msm_infra::servers::ServerPlayerConfigBundle {
    let stamp = player_bundle_mtime_stamp(server_dir);
    if let Ok(guard) = PLAYER_BUNDLE_CACHE.lock()
        && let Some((ref dir, cached_stamp, ref bundle)) = *guard
        && dir == server_dir
        && cached_stamp == stamp
    {
        return bundle.clone();
    }
    let loaded = ServerPlayerConfigStore::load_bundle(server_dir).unwrap_or_default();
    if let Ok(mut guard) = PLAYER_BUNDLE_CACHE.lock() {
        *guard = Some((server_dir.to_path_buf(), stamp, loaded.clone()));
    }
    loaded
}

/// 建構完整玩家列表：線上玩家優先排序，其次為所有曾連線或名列 OP／白名單／封鎖名單的離線玩家。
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

    rows.sort_by(|a, b| {
        b.is_online.cmp(&a.is_online).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });
    rows
}

/// 讀取指定伺服器 server.properties 的 server-ip（若未指定為 None）與 server-port（預設 25565）。
pub fn read_server_bind_endpoint(server_dir: &Path) -> (Option<String>, u16) {
    let props_path = server_dir.join(ServerDefaults::SERVER_PROPERTIES_FILE);
    let Ok(raw) = fs::read_to_string(props_path) else {
        return (None, 25565);
    };
    let doc = msm_core::PropertiesDocumentCodec::parse(&raw);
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

/// 讀取指定伺服器 server.properties 的 server-port（未設定或無效時預設 25565）。
pub fn read_server_port(server_dir: &Path) -> u16 {
    read_server_bind_endpoint(server_dir).1
}
