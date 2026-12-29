use std::time::{Duration, SystemTime};

use msm_domain::ServerConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiveBackupState {
    Idle,
    PausingSave,
    FlushingSave,
    Archiving,
    ResumingSave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveOutputSignal {
    None,
    AutoSaveDisabled,
    WorldSaved,
    AutoSaveEnabled,
    UnknownCommand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupMode {
    Offline,
    Live,
}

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

    pub fn begin_pause_save(&mut self) -> Result<&'static str, &'static str> {
        if self.state != LiveBackupState::Idle {
            return Err("伺服器正在執行備份流程中");
        }
        self.state = LiveBackupState::PausingSave;
        self.save_disabled = true;
        Ok("save-off")
    }

    pub fn begin_flush_save(&mut self) -> Result<&'static str, &'static str> {
        if self.state != LiveBackupState::PausingSave {
            return Err("狀態不正確，必須先暫停自動存檔");
        }
        self.state = LiveBackupState::FlushingSave;
        Ok("save-all flush")
    }

    pub fn fallback_flush_command(&self) -> Option<&'static str> {
        if self.state == LiveBackupState::FlushingSave {
            Some("save-all")
        } else {
            None
        }
    }

    pub fn mark_saved_and_begin_archiving(&mut self) -> Result<(), &'static str> {
        if self.state != LiveBackupState::FlushingSave {
            return Err("目前不在等待世界存檔階段");
        }
        self.state = LiveBackupState::Archiving;
        Ok(())
    }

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

    pub fn finish_resume(&mut self) {
        self.save_disabled = false;
        self.state = LiveBackupState::Idle;
    }

    pub fn abort_keeping_recovery_flag(&mut self) {
        self.state = LiveBackupState::Idle;
    }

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

pub struct ScheduledBackupPolicy;

impl ScheduledBackupPolicy {
    pub fn next_run_time(config: &ServerConfig, from: SystemTime) -> Option<SystemTime> {
        let hours = config.backup_interval_hours();
        if hours == 0 {
            return None;
        }
        from.checked_add(Duration::from_secs(u64::from(hours) * 3600))
    }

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
