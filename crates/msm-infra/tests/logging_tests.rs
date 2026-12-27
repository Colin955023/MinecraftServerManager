use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use msm_infra::{AppLogger, mask_sensitive_data};

struct TempTestDir(PathBuf);

impl TempTestDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "msm_logging_test_{label}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("mkdir");
        Self(path)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn logger_creates_file_masks_secrets_and_tracks_unclean_exit() {
    let dir = TempTestDir::new("basic");
    let log_dir = dir.path().join("Logs");

    let first = AppLogger::open(&log_dir).expect("open first");
    first.write_line("INFO", "test", "Authorization: Bearer super_secret_token");
    first.write_line("WARN", "test", "url?token=abc123&password=pw9");
    let first_content = fs::read_to_string(first.log_path()).expect("read log");
    assert!(!first_content.contains("偵測到上次執行未正常結束"));
    assert!(first_content.contains("Bearer ***"));
    assert!(first_content.contains("token=***"));
    assert!(first_content.contains("password=***"));
    assert!(!first_content.contains("super_secret_token"));
    assert!(!first_content.contains("abc123"));
    assert!(!first_content.contains("pw9"));

    // 未呼叫 finish_clean 即重新開啟，應偵測為上次未正常結束並寫入一筆 WARN。
    //（同一秒與相同 PID 會附加到同一個日誌檔，因此以出現次數驗證。）
    let second = AppLogger::open(&log_dir).expect("open second");
    let second_content = fs::read_to_string(second.log_path()).expect("read second log");
    assert_eq!(
        second_content.matches("偵測到上次執行未正常結束").count(),
        1
    );
    second.finish_clean();
    assert!(!log_dir.join("session.marker").exists());

    // 正常結束後再開一次不應再新增警示（若跨秒產生新檔則預期次數為 0）。
    let third = AppLogger::open(&log_dir).expect("open third");
    let third_content = fs::read_to_string(third.log_path()).expect("read third log");
    let expected_third = usize::from(third.log_path() == second.log_path());
    assert_eq!(
        third_content.matches("偵測到上次執行未正常結束").count(),
        expected_third
    );
    third.finish_clean();
}

#[test]
fn logger_cleans_up_excess_log_files() {
    let dir = TempTestDir::new("cleanup");
    let log_dir = dir.path().join("Logs");
    fs::create_dir_all(&log_dir).expect("mkdir");
    for i in 0..35 {
        fs::write(log_dir.join(format!("old-{i:02}.log")), "x").expect("write");
    }
    let logger = AppLogger::open(&log_dir).expect("open");
    logger.finish_clean();
    let count = fs::read_dir(&log_dir)
        .expect("read_dir")
        .flatten()
        .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("log"))
        .count();
    assert!(count <= 30, "expected <= 30 logs, got {count}");
    assert_eq!(
        mask_sensitive_data("api_key=secret123; ok"),
        "api_key=***; ok"
    );
    assert_eq!(
        mask_sensitive_data("rcon.password=myPass123"),
        "rcon.password=***"
    );
    assert_eq!(mask_sensitive_data("secret=topsecret"), "secret=***");
    assert_eq!(
        mask_sensitive_data("authorization: Bearer tok123"),
        "authorization: Bearer ***"
    );
    assert_eq!(
        mask_sensitive_data("authorization:tok123; next=ok"),
        "authorization:***; next=ok"
    );
    assert_eq!(
        mask_sensitive_data(r#"{"token":"secTok","password": "myPw","api_key":"k1","ok":"yes"}"#),
        r#"{"token":"***","password": "***","api_key":"***","ok":"yes"}"#
    );
}

#[test]
fn logger_reopens_file_after_cleanup_close() {
    let dir = TempTestDir::new("reopen");
    let log_dir = dir.path().join("Logs");
    let logger = AppLogger::open(&log_dir).expect("open");
    let marker = log_dir.join("session.marker");
    assert!(marker.exists());

    logger.close_for_cleanup();
    assert!(!marker.exists());
    logger.write_line("INFO", "test", "while_closed");

    logger.reopen_if_closed().expect("reopen");
    assert!(marker.exists());
    logger.write_line("INFO", "test", "after_reopen");

    let content = fs::read_to_string(logger.log_path()).expect("read log");
    assert!(!content.contains("while_closed"));
    assert!(content.contains("after_reopen"));
    logger.finish_clean();
}
