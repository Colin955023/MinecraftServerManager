use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const LOG_RETENTION_DAYS: u64 = 30;
const LOG_MAX_FILES: usize = 30;
const SESSION_MARKER_FILE: &str = "session.marker";

pub fn format_local_now(for_filename: bool) -> String {
    format_system_time_local(SystemTime::now(), for_filename)
}

pub fn format_system_time_local(time: SystemTime, for_filename: bool) -> String {
    let dur = time.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO);
    let secs = dur.as_secs() as i64;
    let millis = dur.subsec_millis();
    let dt = msm_win32::time_format::unix_secs_to_local_datetime(secs);
    if for_filename {
        format!(
            "{:04}-{:02}-{:02}-{:02}-{:02}-{:02}",
            dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second
        )
    } else {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{millis:03}",
            dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second
        )
    }
}

static GLOBAL_LOGGER: OnceLock<AppLogger> = OnceLock::new();

struct LoggerInner {
    file: Option<File>,
    path: PathBuf,
    marker_path: PathBuf,
}

pub struct AppLogger {
    inner: Mutex<LoggerInner>,
}

impl AppLogger {
    pub fn open(log_dir: &Path) -> std::io::Result<Self> {
        fs::create_dir_all(log_dir)?;
        cleanup_old_logs(log_dir, LOG_MAX_FILES.saturating_sub(1), LOG_RETENTION_DAYS);

        let marker_path = log_dir.join(SESSION_MARKER_FILE);
        let previous_unclean_exit = marker_path.exists();

        let stamp = format_local_now(true);
        let pid = std::process::id();
        let log_path = log_dir.join(format!("{stamp}-p{pid}.log"));
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)?;

        let _ = fs::write(&marker_path, format!("pid={pid}\nstarted={stamp}\n"));

        let logger = Self {
            inner: Mutex::new(LoggerInner {
                file: Some(file),
                path: log_path,
                marker_path,
            }),
        };
        if previous_unclean_exit {
            logger.write_line(
                "WARN",
                "session",
                "Previous session did not exit cleanly (session.marker still present)",
            );
        }
        Ok(logger)
    }

    pub fn init_global(log_dir: &Path) -> std::io::Result<PathBuf> {
        if let Some(existing) = GLOBAL_LOGGER.get() {
            existing.reopen_if_closed()?;
            return Ok(existing.log_path());
        }
        let logger = Self::open(log_dir)?;
        let path = logger.log_path();
        let _ = GLOBAL_LOGGER.set(logger);
        Ok(path)
    }

    pub fn current_log_path() -> Option<PathBuf> {
        GLOBAL_LOGGER.get().map(Self::log_path)
    }

    pub fn log_path(&self) -> PathBuf {
        self.inner
            .lock()
            .map(|g| g.path.clone())
            .unwrap_or_default()
    }

    pub fn info(target: &str, message: impl AsRef<str>) {
        if let Some(logger) = GLOBAL_LOGGER.get() {
            logger.write_line("INFO", target, message.as_ref());
        }
    }

    pub fn warn(target: &str, message: impl AsRef<str>) {
        if let Some(logger) = GLOBAL_LOGGER.get() {
            logger.write_line("WARN", target, message.as_ref());
        }
    }

    pub fn error(target: &str, message: impl AsRef<str>) {
        if let Some(logger) = GLOBAL_LOGGER.get() {
            logger.write_line("ERROR", target, message.as_ref());
        }
    }

    pub fn warn_with_detail<E: std::fmt::Display + std::fmt::Debug>(
        target: &str,
        summary: impl AsRef<str>,
        err: &E,
    ) {
        if let Some(logger) = GLOBAL_LOGGER.get() {
            let msg = format!("{}: {err} | detail={err:?}", summary.as_ref());
            logger.write_line("WARN", target, &msg);
        }
    }

    pub fn error_with_detail<E: std::fmt::Display + std::fmt::Debug>(
        target: &str,
        summary: impl AsRef<str>,
        err: &E,
    ) {
        if let Some(logger) = GLOBAL_LOGGER.get() {
            let msg = format!("{}: {err} | detail={err:?}", summary.as_ref());
            logger.write_line("ERROR", target, &msg);
        }
    }

    pub fn mark_clean_shutdown() {
        if let Some(logger) = GLOBAL_LOGGER.get() {
            logger.finish_clean();
        }
    }

    pub fn close_for_cleanup(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.file = None;
            if guard.marker_path.exists() {
                let _ = fs::remove_file(&guard.marker_path);
            }
        }
    }

    pub fn reopen_if_closed(&self) -> std::io::Result<()> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| std::io::Error::other("Logger mutex poisoned"))?;
        if guard.file.is_some() {
            return Ok(());
        }
        if let Some(parent) = guard.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&guard.path)?;
        let stamp = format_local_now(true);
        let pid = std::process::id();
        let _ = fs::write(&guard.marker_path, format!("pid={pid}\nstarted={stamp}\n"));
        guard.file = Some(file);
        Ok(())
    }

    pub fn close_global_for_cleanup() {
        if let Some(logger) = GLOBAL_LOGGER.get() {
            logger.close_for_cleanup();
        }
    }

    pub fn write_line(&self, level: &str, target: &str, message: &str) {
        let ts = format_local_now(false);
        let masked = sanitize_log_line(&mask_sensitive_data(message));
        let line = format!("[{ts}] [{level}] [{target}] {masked}\n");
        if let Ok(mut guard) = self.inner.lock()
            && let Some(file) = guard.file.as_mut()
        {
            let _ = file.write_all(line.as_bytes());
            let _ = file.flush();
        }
    }

    pub fn finish_clean(&self) {
        self.write_line("INFO", "session", "Application exited cleanly");
        if let Ok(guard) = self.inner.lock()
            && guard.marker_path.exists()
        {
            let _ = fs::remove_file(&guard.marker_path);
        }
    }
}

fn sanitize_log_line(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\r' | '\n' => out.push(' '),
            '\t' => out.push('\t'),
            c if c.is_control() => {}
            other => out.push(other),
        }
    }
    out
}

pub fn mask_sensitive_data(input: &str) -> String {
    let mut result = mask_authorization_header(input);
    result = mask_key_value_ci(&result, "bearer ", ' ');
    result = mask_key_value_ci(&result, "rcon.password=", '&');
    result = mask_key_value_ci(&result, "management-server-secret=", '&');
    result = mask_key_value_ci(&result, "token=", '&');
    result = mask_key_value_ci(&result, "password=", '&');
    result = mask_key_value_ci(&result, "secret=", '&');
    result = mask_key_value_ci(&result, "api_key=", '&');
    for json_key in [
        "rcon.password",
        "management-server-secret",
        "token",
        "password",
        "secret",
        "api_key",
        "authorization",
    ] {
        result = mask_json_string_field_ci(&result, json_key);
    }
    result
}

fn mask_json_string_field_ci(input: &str, key_lower: &str) -> String {
    let needle = format!("\"{key_lower}\"");
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while cursor < input.len() {
        let Some(rel) = lower[cursor..].find(&needle) else {
            out.push_str(&input[cursor..]);
            break;
        };
        let mut idx = cursor + rel + needle.len();
        while idx < input.len() && matches!(input.as_bytes()[idx], b' ' | b'\t' | b'\r' | b'\n') {
            idx += 1;
        }
        if input.as_bytes().get(idx) != Some(&b':') {
            out.push_str(&input[cursor..idx]);
            cursor = idx;
            continue;
        }
        idx += 1;
        while idx < input.len() && matches!(input.as_bytes()[idx], b' ' | b'\t' | b'\r' | b'\n') {
            idx += 1;
        }
        if input.as_bytes().get(idx) != Some(&b'"') {
            out.push_str(&input[cursor..idx]);
            cursor = idx;
            continue;
        }
        let val_start = idx + 1;
        out.push_str(&input[cursor..val_start]);
        out.push_str("***");

        let mut val_end = val_start;
        let bytes = input.as_bytes();
        while val_end < bytes.len() {
            if bytes[val_end] == b'\\' && val_end + 1 < bytes.len() {
                val_end += 2;
                continue;
            }
            if bytes[val_end] == b'"' {
                break;
            }
            val_end += 1;
        }
        cursor = val_end;
    }
    out
}

fn mask_authorization_header(input: &str) -> String {
    let needle = "authorization:";
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while cursor < input.len() {
        let Some(rel) = lower[cursor..].find(needle) else {
            out.push_str(&input[cursor..]);
            break;
        };
        let mut val_start = cursor + rel + needle.len();
        while val_start < input.len() && matches!(input.as_bytes()[val_start], b' ' | b'\t') {
            val_start += 1;
        }
        if lower[val_start..].starts_with("bearer")
            && lower
                .as_bytes()
                .get(val_start + "bearer".len())
                .is_some_and(|b| matches!(*b, b' ' | b'\t'))
        {
            val_start += "bearer".len();
            while val_start < input.len() && matches!(input.as_bytes()[val_start], b' ' | b'\t') {
                val_start += 1;
            }
        }
        out.push_str(&input[cursor..val_start]);
        out.push_str("***");

        let mut val_end = val_start;
        for (off, ch) in input[val_start..].char_indices() {
            if matches!(ch, '\r' | '\n' | ';' | '"' | '\'') {
                val_end = val_start + off;
                break;
            }
            val_end = val_start + off + ch.len_utf8();
        }
        cursor = val_end;
    }
    out
}

fn mask_key_value_ci(input: &str, needle_lower: &str, stop_sep: char) -> String {
    let lower = input.to_ascii_lowercase();
    let needle_len = needle_lower.len();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while cursor < input.len() {
        let Some(rel) = lower[cursor..].find(needle_lower) else {
            out.push_str(&input[cursor..]);
            break;
        };
        let match_start = cursor + rel;
        let mut val_start = match_start + needle_len;
        while val_start < input.len() && matches!(input.as_bytes()[val_start], b' ' | b'\t') {
            val_start += 1;
        }
        let quote = input
            .as_bytes()
            .get(val_start)
            .copied()
            .filter(|&b| b == b'"' || b == b'\'');
        if let Some(q) = quote {
            val_start += 1;
            out.push_str(&input[cursor..val_start]);
            out.push_str("***");
            let bytes = input.as_bytes();
            let mut val_end = val_start;
            while val_end < bytes.len() {
                if bytes[val_end] == b'\\' && val_end + 1 < bytes.len() {
                    val_end += 2;
                    continue;
                }
                if bytes[val_end] == q {
                    break;
                }
                val_end += 1;
            }
            cursor = val_end;
        } else {
            out.push_str(&input[cursor..val_start]);
            out.push_str("***");
            let mut val_end = val_start;
            for (off, ch) in input[val_start..].char_indices() {
                if ch == stop_sep || ch.is_whitespace() || ch == '"' || ch == '\'' || ch == ';' {
                    val_end = val_start + off;
                    break;
                }
                val_end = val_start + off + ch.len_utf8();
            }
            cursor = val_end;
        }
    }
    out
}

fn cleanup_old_logs(log_dir: &Path, max_keep: usize, max_age_days: u64) {
    let Ok(entries) = fs::read_dir(log_dir) else {
        return;
    };
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(max_age_days * 86_400))
        .unwrap_or(SystemTime::UNIX_EPOCH);

    let mut logs: Vec<(PathBuf, SystemTime)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("log") {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if modified < cutoff {
            let _ = fs::remove_file(&path);
        } else {
            logs.push((path, modified));
        }
    }

    if logs.len() > max_keep {
        logs.sort_unstable_by_key(|(_, modified)| *modified);
        let remove_count = logs.len() - max_keep;
        for (path, _) in logs.into_iter().take(remove_count) {
            let _ = fs::remove_file(path);
        }
    }
}
