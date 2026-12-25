use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use msm_app::monitor_view::{
    CommandHistory, OnlinePlayerTracker, ServerMonitorSession, list_crash_reports,
    load_player_lists_summary, read_crash_report,
};

fn make_temp_dir(label: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before epoch")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("msm_monitor_{label}_{stamp}"));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn command_history_deduplicates_and_navigates() {
    let mut history = CommandHistory::new();
    assert!(history.is_empty());
    assert_eq!(history.move_prev(), None);

    history.push("list");
    history.push("list");
    history.push("say hi");
    assert_eq!(history.len(), 2);

    assert_eq!(history.move_prev(), Some("say hi"));
    assert_eq!(history.move_prev(), Some("list"));
    assert_eq!(history.move_prev(), Some("list"));
    assert_eq!(history.move_next(), Some("say hi"));
    assert_eq!(history.move_next(), Some(""));
    assert_eq!(history.move_next(), None);
}

#[test]
fn online_player_tracker_parses_join_and_leave() {
    let mut tracker = OnlinePlayerTracker::new();
    tracker.observe_clean_line("[12:00:01] [Server thread/INFO]: Steve joined the game");
    tracker.observe_clean_line("[12:00:02 INFO]: Alex joined the game");
    assert_eq!(tracker.list(), vec!["Alex", "Steve"]);

    tracker.observe_clean_line("[12:01:00] [Server thread/INFO]: Steve left the game");
    assert_eq!(tracker.list(), vec!["Alex"]);
}

#[test]
fn monitor_session_loads_log_detects_ready_and_filters() {
    let dir = make_temp_dir("session");
    let logs_dir = dir.join("logs");
    fs::create_dir_all(&logs_dir).expect("create logs dir");
    fs::write(
        logs_dir.join("latest.log"),
        "[12:00:00] [Server thread/INFO]: Starting\n\
         [12:00:01] [Server thread/WARN]: Low memory\n\
         [12:00:02] [Server thread/ERROR]: Oops\n\
         \x1b[32m[12:00:03] [Server thread/INFO]: Done (2.5s)! For help, type \"help\"\x1b[0m\n\
         [12:00:04] [Server thread/INFO]: Hero joined the game\n",
    )
    .expect("write latest.log");

    let mut session = ServerMonitorSession::new("Demo".to_owned(), dir.clone());
    let loaded = session.load_latest_log().expect("load latest.log");
    assert_eq!(loaded, 5);
    assert!(session.is_ready());
    assert_eq!(session.online_players(), vec!["Hero"]);

    session.set_filter(3, "oops");
    let rows = session.displayed_rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "ERROR");

    session.clear_logs();
    assert!(session.displayed_rows().is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn crash_reports_and_player_lists_are_safe() {
    let dir = make_temp_dir("crash");
    let crash_dir = dir.join("crash-reports");
    fs::create_dir_all(&crash_dir).expect("create crash-reports dir");
    fs::write(crash_dir.join("crash-2026-01-01.txt"), "detail").expect("write crash report");
    fs::write(dir.join("secret.txt"), "nope").expect("write secret");
    fs::write(
        dir.join("ops.json"),
        r#"[{"uuid":"123","name":"Admin","level":4,"bypassesPlayerLimit":false}]"#,
    )
    .expect("write ops.json");

    let reports = list_crash_reports(&dir);
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].file_name, "crash-2026-01-01.txt");
    assert_eq!(
        read_crash_report(&dir, "crash-2026-01-01.txt").expect("read valid report"),
        "detail"
    );
    assert!(read_crash_report(&dir, "../secret.txt").is_err());

    let summary = load_player_lists_summary(&dir);
    assert_eq!(summary.op_names, vec!["Admin"]);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn export_console_text_outputs_visible_lines_and_clears() {
    let mut session = msm_app::monitor_view::ServerMonitorSession::new(
        "test-copy".to_owned(),
        std::path::PathBuf::from("."),
    );
    session.ingest_lines(&[
        "[INFO] Hello world".to_owned(),
        "[WARN] Heads up".to_owned(),
    ]);
    let exported = session.export_console_text();
    assert!(exported.contains("Hello world"), "got: {exported}");
    assert!(exported.contains("Heads up"), "got: {exported}");
    session.clear_logs();
    assert!(session.export_console_text().is_empty());
}
