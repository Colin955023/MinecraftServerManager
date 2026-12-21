//! 每主機速率限制節流器：依據 X-Ratelimit-Remaining 與 X-Ratelimit-Reset 延後請求。

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use reqwest::header::HeaderMap;

/// 剩餘配額低於此門檻時啟動退避等待。
pub const LOW_REMAINING_THRESHOLD: i64 = 5;
/// 預設退避時間。
pub const DEFAULT_BACKOFF: Duration = Duration::from_secs(1);
/// 單次最大退避時間上限。
pub const MAX_BACKOFF: Duration = Duration::from_secs(5);

/// 每主機速率限制節流器。
pub struct HostRateLimitPacer {
    next_allowed: Mutex<HashMap<String, Instant>>,
}

impl Default for HostRateLimitPacer {
    fn default() -> Self {
        Self::new()
    }
}

impl HostRateLimitPacer {
    pub fn new() -> Self {
        Self {
            next_allowed: Mutex::new(HashMap::new()),
        }
    }

    /// 計算指定主機目前尚需等待的時間；無需等待則回傳 None。
    pub fn remaining_delay_at(&self, host: &str, now: Instant) -> Option<Duration> {
        let key = host.to_ascii_lowercase();
        let guard = self.next_allowed.lock().ok()?;
        let &until = guard.get(&key)?;
        if until > now { Some(until - now) } else { None }
    }

    /// 觀察回應標頭並更新該主機的延後時間。
    pub fn observe_response_at(&self, host: &str, headers: &HeaderMap, now: Instant) {
        let remaining = headers
            .get("x-ratelimit-remaining")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<i64>().ok());
        let Some(remaining) = remaining else {
            return;
        };

        let key = host.to_ascii_lowercase();
        let Ok(mut guard) = self.next_allowed.lock() else {
            return;
        };
        if remaining >= LOW_REMAINING_THRESHOLD {
            guard.remove(&key);
            return;
        }

        let reset_secs = headers
            .get("x-ratelimit-reset")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|&s| s > 0);
        let delay = reset_secs.map_or(DEFAULT_BACKOFF, |s| Duration::from_secs(s).min(MAX_BACKOFF));
        let until = now + delay;
        guard
            .entry(key)
            .and_modify(|existing| {
                if until > *existing {
                    *existing = until;
                }
            })
            .or_insert(until);
    }

    /// 若主機接近速率上限，等待至允許時間再繼續。
    pub async fn wait_if_needed(&self, host: &str) {
        if let Some(delay) = self.remaining_delay_at(host, Instant::now()) {
            tokio::time::sleep(delay).await;
        }
    }
}
