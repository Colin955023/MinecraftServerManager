//! 應用程式輪替檔案日誌與工作階段標記（session.marker）診斷。

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const LOG_RETENTION_DAYS: u64 = 30;
const LOG_MAX_FILES: usize = 30;
const SESSION_MARKER_FILE: &str = "session.marker";

fn format_utc_now(for_filename: bool) -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO);
    let secs = dur.as_secs() as i64;
    let millis = dur.subsec_millis();
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let hour = sod / 3_600;
    let min = (sod % 3_600) / 60;
    let sec = sod % 60;

    // Howard Hinnant civil_from_days 演算法（零額外依賴）。
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    if for_filename {
        format!("{year:04}-{m:02}-{d:02}-{hour:02}-{min:02}-{sec:02}")
    } else {
        format!("{year:04}-{m:02}-{d:02} {hour:02}:{min:02}:{sec:02}.{millis:03}")
    }
}

static GLOBAL_LOGGER: OnceLock<AppLogger> = OnceLock::new();

struct LoggerInner {
    file: Option<File>,
    path: PathBuf,
    marker_path: PathBuf,
}

/// 執行緒安全的檔案日誌記錄器，支援自動清理、敏感資料遮罩與異常結束偵測。
pub struct AppLogger {
    inner: Mutex<LoggerInner>,
    previous_unclean_exit: bool,
}

impl AppLogger {
    /// 建立獨立日誌記錄器實例（可供測試或初始化使用）。
    pub fn open(log_dir: &Path) -> std::io::Result<Self> {
        fs::create_dir_all(log_dir)?;
        cleanup_old_logs(log_dir, LOG_MAX_FILES.saturating_sub(1), LOG_RETENTION_DAYS);

        let marker_path = log_dir.join(SESSION_MARKER_FILE);
        let previous_unclean_exit = marker_path.exists();

        let stamp = format_utc_now(true);
        let pid = std::process::id();
        let log_path = log_dir.join(format!("{stamp}-p{pid}.log"));
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)?;

        // 寫入工作階段標記，若下次啟動仍存在代表未正常關閉。
        let _ = fs::write(&marker_path, format!("pid={pid}\nstarted={stamp}\n"));

        let logger = Self {
            inner: Mutex::new(LoggerInner {
                file: Some(file),
                path: log_path,
                marker_path,
            }),
            previous_unclean_exit,
        };
        if previous_unclean_exit {
            logger.write_line(
                "WARN",
                "session",
                "偵測到上次執行未正常結束（session.marker 仍存在）",
            );
        }
        Ok(logger)
    }

    /// 初始化全域日誌記錄器；若已初始化則回傳既有日誌路徑。
    pub fn init_global(log_dir: &Path) -> std::io::Result<PathBuf> {
        if let Some(existing) = GLOBAL_LOGGER.get() {
            return Ok(existing.log_path());
        }
        let logger = Self::open(log_dir)?;
        let path = logger.log_path();
        let _ = GLOBAL_LOGGER.set(logger);
        Ok(path)
    }

    /// 取得目前全域日誌檔路徑。
    pub fn current_log_path() -> Option<PathBuf> {
        GLOBAL_LOGGER.get().map(Self::log_path)
    }

    /// 取得上次啟動是否為未正常結束。
    pub fn previous_unclean_exit(&self) -> bool {
        self.previous_unclean_exit
    }

    /// 取得本實例之日誌檔路徑。
    pub fn log_path(&self) -> PathBuf {
        self.inner
            .lock()
            .map(|g| g.path.clone())
            .unwrap_or_default()
    }

    /// 寫入一筆 INFO 等級日誌。
    pub fn info(target: &str, message: impl AsRef<str>) {
        if let Some(logger) = GLOBAL_LOGGER.get() {
            logger.write_line("INFO", target, message.as_ref());
        }
    }

    /// 寫入一筆 WARN 等級日誌。
    pub fn warn(target: &str, message: impl AsRef<str>) {
        if let Some(logger) = GLOBAL_LOGGER.get() {
            logger.write_line("WARN", target, message.as_ref());
        }
    }

    /// 寫入一筆 ERROR 等級日誌。
    pub fn error(target: &str, message: impl AsRef<str>) {
        if let Some(logger) = GLOBAL_LOGGER.get() {
            logger.write_line("ERROR", target, message.as_ref());
        }
    }

    /// 寫入一筆附帶完整錯誤鏈（Display + Debug）的 WARN 等級日誌，便於精準除錯。
    pub fn warn_with_detail<E: std::fmt::Display + std::fmt::Debug>(
        target: &str,
        summary: impl AsRef<str>,
        err: &E,
    ) {
        if let Some(logger) = GLOBAL_LOGGER.get() {
            let msg = format!("{}：{err} | detail={err:?}", summary.as_ref());
            logger.write_line("WARN", target, &msg);
        }
    }

    /// 寫入一筆附帶完整錯誤鏈（Display + Debug）的 ERROR 等級日誌，便於精準除錯。
    pub fn error_with_detail<E: std::fmt::Display + std::fmt::Debug>(
        target: &str,
        summary: impl AsRef<str>,
        err: &E,
    ) {
        if let Some(logger) = GLOBAL_LOGGER.get() {
            let msg = format!("{}：{err} | detail={err:?}", summary.as_ref());
            logger.write_line("ERROR", target, &msg);
        }
    }

    /// 標記本工作階段已正常結束並移除 session.marker。
    pub fn mark_clean_shutdown() {
        if let Some(logger) = GLOBAL_LOGGER.get() {
            logger.finish_clean();
        }
    }

    /// 釋放全域日誌檔案控制代碼並移除 session.marker（供試用模式清理資料夾前呼叫）。
    pub fn close_global_for_cleanup() {
        if let Some(logger) = GLOBAL_LOGGER.get()
            && let Ok(mut guard) = logger.inner.lock()
        {
            guard.file = None;
            if guard.marker_path.exists() {
                let _ = fs::remove_file(&guard.marker_path);
            }
        }
    }

    /// 寫入單行日誌並立即 flush（確保崩潰前資訊不遺失）。
    pub fn write_line(&self, level: &str, target: &str, message: &str) {
        let ts = format_utc_now(false);
        let masked = mask_sensitive_data(message);
        let line = format!("[{ts}] [{level}] [{target}] {masked}\n");
        if let Ok(mut guard) = self.inner.lock()
            && let Some(file) = guard.file.as_mut()
        {
            let _ = file.write_all(line.as_bytes());
            let _ = file.flush();
        }
    }

    /// 清除 session.marker 並記錄正常結束訊息。
    pub fn finish_clean(&self) {
        self.write_line("INFO", "session", "應用程式已正常結束");
        if let Ok(guard) = self.inner.lock()
            && guard.marker_path.exists()
        {
            let _ = fs::remove_file(&guard.marker_path);
        }
    }
}

/// 遮罩常見敏感資訊（Bearer ...、token=...、password=...）。
pub fn mask_sensitive_data(input: &str) -> String {
    let mut result = mask_key_value_ci(input, "bearer ", ' ');
    result = mask_key_value_ci(&result, "token=", '&');
    result = mask_key_value_ci(&result, "password=", '&');
    result = mask_key_value_ci(&result, "api_key=", '&');
    result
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
        let val_start = match_start + needle_len;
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
        logs.sort_by_key(|(_, modified)| *modified);
        let remove_count = logs.len() - max_keep;
        for (path, _) in logs.into_iter().take(remove_count) {
            let _ = fs::remove_file(path);
        }
    }
}
