//! 每主機熔斷器：連續失敗達門檻後暫停該主機請求一段時間。

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// 每主機熔斷狀態追蹤器。
pub struct HostCircuitBreaker {
    failure_threshold: u32,
    open_duration: Duration,
    states: Mutex<HashMap<String, HostState>>,
}

struct HostState {
    consecutive_failures: u32,
    open_until: Option<Instant>,
}

impl Default for HostCircuitBreaker {
    fn default() -> Self {
        Self::new(3, Duration::from_secs(30))
    }
}

impl HostCircuitBreaker {
    pub fn new(failure_threshold: u32, open_duration: Duration) -> Self {
        Self {
            failure_threshold: failure_threshold.max(1),
            open_duration,
            states: Mutex::new(HashMap::new()),
        }
    }

    fn lock_states(&self) -> std::sync::MutexGuard<'_, HashMap<String, HostState>> {
        self.states.lock().unwrap_or_else(|e| {
            crate::logging::AppLogger::warn("http", "主機熔斷器鎖狀態異常，已嘗試復原");
            e.into_inner()
        })
    }

    /// 判斷主機於 now 時刻是否處於熔斷期間。
    pub fn is_open_at(&self, host: &str, now: Instant) -> bool {
        let key = host.to_ascii_lowercase();
        let guard = self.lock_states();
        guard
            .get(&key)
            .and_then(|s| s.open_until)
            .is_some_and(|until| until > now)
    }

    /// 判斷主機目前是否處於熔斷期間。
    pub fn is_open(&self, host: &str) -> bool {
        self.is_open_at(host, Instant::now())
    }

    /// 請求成功時清除主機失敗紀錄。
    pub fn record_success(&self, host: &str) {
        let key = host.to_ascii_lowercase();
        self.lock_states().remove(&key);
    }

    /// 記錄一次傳輸失敗；達門檻即進入熔斷。
    pub fn record_failure_at(&self, host: &str, now: Instant) {
        let key = host.to_ascii_lowercase();
        let mut guard = self.lock_states();
        let entry = guard.entry(key).or_insert(HostState {
            consecutive_failures: 0,
            open_until: None,
        });
        entry.consecutive_failures = entry.consecutive_failures.saturating_add(1);
        if entry.consecutive_failures >= self.failure_threshold {
            entry.consecutive_failures = 0;
            entry.open_until = Some(now + self.open_duration);
        }
    }

    /// 記錄一次傳輸失敗（使用目前時刻）。
    pub fn record_failure(&self, host: &str) {
        self.record_failure_at(host, Instant::now());
    }
}
