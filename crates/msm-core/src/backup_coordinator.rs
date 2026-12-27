//! 即時備份狀態協調器與排程備份間隔規則。

use std::time::{Duration, SystemTime};

use msm_domain::ServerConfig;

/// 即時備份狀態機狀態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiveBackupState {
    Idle,
    PausingSave,
    FlushingSave,
    Archiving,
    ResumingSave,
}

/// 伺服器輸出對即時備份協調器的判讀結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveOutputSignal {
    None,
    AutoSaveDisabled,
    WorldSaved,
    AutoSaveEnabled,
    UnknownCommand,
}

/// 備份模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupMode {
    Offline,
    Live,
}

/// 即時備份協調器狀態機：確保任何異常或逾時皆會要求送出 save-on 恢復自動存檔。
#[derive(Debug, Clone)]
pub struct LiveBackupCoordinator {
    state: LiveBackupState,
    save_disabled: bool,
    save_timeout: Duration,
}

impl Default for LiveBackupCoordinator {
    fn default() -> Self {
        Self::new(Duration::from_secs(60))
    }
}

impl LiveBackupCoordinator {
    pub fn new(save_timeout: Duration) -> Self {
        Self {
            state: LiveBackupState::Idle,
            save_disabled: false,
            save_timeout,
        }
    }

    pub const fn save_timeout(&self) -> Duration {
        self.save_timeout
    }

    /// 開始即時備份流程，回傳應送出的暫停存檔指令。
    pub fn begin_pause_save(&mut self) -> Result<&'static str, &'static str> {
        if self.state != LiveBackupState::Idle {
            return Err("伺服器正在執行備份流程中");
        }
        self.state = LiveBackupState::PausingSave;
        self.save_disabled = true;
        Ok("save-off")
    }

    /// 進入強制寫入世界階段，回傳應送出的 flush 指令。
    pub fn begin_flush_save(&mut self) -> Result<&'static str, &'static str> {
        if self.state != LiveBackupState::PausingSave {
            return Err("狀態不正確，必須先暫停自動存檔");
        }
        self.state = LiveBackupState::FlushingSave;
        Ok("save-all flush")
    }

    /// 舊版不支援 save-all flush 時的降級指令。
    pub fn fallback_flush_command(&self) -> Option<&'static str> {
        if self.state == LiveBackupState::FlushingSave {
            Some("save-all")
        } else {
            None
        }
    }

    /// 收到存檔完成訊號後，進入封存階段。
    pub fn mark_saved_and_begin_archiving(&mut self) -> Result<(), &'static str> {
        if self.state != LiveBackupState::FlushingSave {
            return Err("目前不在等待世界存檔階段");
        }
        self.state = LiveBackupState::Archiving;
        Ok(())
    }

    /// 封存完成（或發生錯誤／逾時）時進入恢復階段，若先前已暫停自動存檔則回傳 Some("save-on")。
    pub fn begin_resume_save(&mut self) -> Option<&'static str> {
        if self.state == LiveBackupState::Idle && !self.save_disabled {
            return None;
        }
        self.state = LiveBackupState::ResumingSave;
        if self.save_disabled {
            Some("save-on")
        } else {
            self.state = LiveBackupState::Idle;
            None
        }
    }

    /// 確認恢復自動存檔指令已成功送出，將狀態機重設回 Idle。
    pub fn finish_resume(&mut self) {
        self.save_disabled = false;
        self.state = LiveBackupState::Idle;
    }

    /// 若恢復自動存檔失敗，仍回到 Idle 但保留需要提醒使用者手動輸入 save-on 的旗標。
    pub fn abort_keeping_recovery_flag(&mut self) {
        self.state = LiveBackupState::Idle;
    }

    /// 解析伺服器主控台輸出行並回傳存檔狀態訊號（過濾玩家聊天內容防止偽造）。
    pub fn classify_output_line(line: &str) -> SaveOutputSignal {
        if is_chat_line(line) {
            return SaveOutputSignal::None;
        }
        let lower = line.to_ascii_lowercase();
        if lower.contains("automatic saving is now disabled") {
            SaveOutputSignal::AutoSaveDisabled
        } else if lower.contains("saved the game") || lower.contains("saved the world") {
            SaveOutputSignal::WorldSaved
        } else if lower.contains("automatic saving is now enabled") {
            SaveOutputSignal::AutoSaveEnabled
        } else if lower.contains("unknown or incomplete command")
            || lower.contains("unknown command")
        {
            SaveOutputSignal::UnknownCommand
        } else {
            SaveOutputSignal::None
        }
    }
}

/// 過濾玩家聊天輸出（例如 `<玩家> ...`、`[Not Secure] <玩家> ...`、`/me` `* 玩家 ...`、`玩家> ...` 或 `玩家: ...`），
/// 避免誤判存檔完成或未知指令，同時保留 `[Plugin] > ...` 等系統／外掛訊息。
fn is_chat_line(line: &str) -> bool {
    let raw_msg = match line.find("]: ") {
        Some(idx) => &line[idx + 3..],
        None => line,
    }
    .trim_start();
    let message = raw_msg.strip_prefix("[Not Secure] ").unwrap_or(raw_msg);
    if message.is_empty() {
        return false;
    }
    if message.starts_with("* ") {
        return true;
    }
    if message.starts_with('<') && message.find('>').is_some_and(|i| i > 1) {
        return true;
    }
    for sep in ["> ", ": "] {
        if let Some(idx) = message.find(sep) {
            let sender = &message[..idx];
            if !sender.is_empty()
                && sender.len() <= 32
                && sender
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            {
                return true;
            }
        }
    }
    false
}

/// 排程備份規則計算。
pub struct ScheduledBackupPolicy;

impl ScheduledBackupPolicy {
    /// 依伺服器設定與基準時間計算下次排程備份時間；間隔為 0 時回傳 None。
    pub fn next_run_time(config: &ServerConfig, from: SystemTime) -> Option<SystemTime> {
        let hours = config.backup_interval_hours();
        if hours == 0 {
            return None;
        }
        from.checked_add(Duration::from_secs(u64::from(hours) * 3600))
    }

    /// 判斷是否應該立即執行本次排程備份（略過已停用、未就緒或正在備份中的伺服器）。
    pub fn should_trigger(
        config: &ServerConfig,
        is_running_and_ready: bool,
        is_backing_up: bool,
        now: SystemTime,
        scheduled_at: Option<SystemTime>,
    ) -> bool {
        if !config.is_scheduled_backup_enabled() || !is_running_and_ready || is_backing_up {
            return false;
        }
        let Some(target) = scheduled_at else {
            return false;
        };
        now >= target
    }
}
