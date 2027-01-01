use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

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
            crate::logging::AppLogger::warn(
                "http",
                "Host circuit breaker mutex poisoned; recovering state",
            );
            e.into_inner()
        })
    }

    pub fn is_open_at(&self, host: &str, now: Instant) -> bool {
        let key = host.to_ascii_lowercase();
        let guard = self.lock_states();
        guard
            .get(&key)
            .and_then(|s| s.open_until)
            .is_some_and(|until| until > now)
    }

    pub fn is_open(&self, host: &str) -> bool {
        self.is_open_at(host, Instant::now())
    }

    pub fn record_success(&self, host: &str) {
        let key = host.to_ascii_lowercase();
        self.lock_states().remove(&key);
    }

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

    pub fn record_failure(&self, host: &str) {
        self.record_failure_at(host, Instant::now());
    }
}
