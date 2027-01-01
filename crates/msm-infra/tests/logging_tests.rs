mod common;

use std::fs;

use common::TempTestDir;
use msm_infra::{AppLogger, mask_sensitive_data};

#[test]
fn logger_creates_file_masks_secrets_and_tracks_unclean_exit() {
    let dir = TempTestDir::new("msm_logging_test", "basic");
    let log_dir = dir.path().join("Logs");

    let first = AppLogger::open(&log_dir).expect("open first");
    first.write_line("INFO", "test", "Authorization: Bearer super_secret_token");
    first.write_line("WARN", "test", "url?token=abc123&password=pw9");
    let first_content = fs::read_to_string(first.log_path()).expect("read log");
    assert!(!first_content.contains("Previous session did not exit cleanly"));
    assert!(first_content.contains("Bearer ***"));
    assert!(first_content.contains("token=***"));
    assert!(first_content.contains("password=***"));
    assert!(!first_content.contains("super_secret_token"));
    assert!(!first_content.contains("abc123"));
    assert!(!first_content.contains("pw9"));

    let second = AppLogger::open(&log_dir).expect("open second");
    let second_content = fs::read_to_string(second.log_path()).expect("read second log");
    assert_eq!(
        second_content
            .matches("Previous session did not exit cleanly")
            .count(),
        1
    );
    second.finish_clean();
    assert!(!log_dir.join("session.marker").exists());

    let third = AppLogger::open(&log_dir).expect("open third");
    let third_content = fs::read_to_string(third.log_path()).expect("read third log");
    let expected_third = usize::from(third.log_path() == second.log_path());
    assert_eq!(
        third_content
            .matches("Previous session did not exit cleanly")
            .count(),
        expected_third
    );
    third.finish_clean();
}

#[test]
fn logger_cleans_up_excess_log_files() {
    let dir = TempTestDir::new("msm_logging_test", "cleanup");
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
    let dir = TempTestDir::new("msm_logging_test", "reopen");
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
