use std::fs;
use std::path::PathBuf;

use msm_app::monitor_view::{
    CommandHistory, OnlinePlayerTracker, ServerMonitorSession, list_crash_reports,
    load_player_lists_summary, read_crash_report,
};

mod common;

fn make_temp_dir(label: &str) -> PathBuf {
    common::make_temp_dir("msm_monitor", label)
}

#[test]
fn command_history_deduplicates_and_navigates() {
    let mut history = CommandHistory::new();
    assert_eq!(history.move_prev(), None);

    history.push("list");
    history.push("list");
    history.push("say hi");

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
    let lines = ServerMonitorSession::read_latest_log_lines(&dir).expect("read latest.log");
    let loaded = lines.len();
    session.push_display_lines(&lines);
    assert_eq!(loaded, 5);
    assert!(!session.is_ready(), "停止中載入舊日誌不可誤判為已就緒");
    assert!(
        session.online_players().is_empty(),
        "停止中載入舊日誌不可殘留舊線上玩家"
    );

    session.set_filter(3, "oops");
    let rows = session.displayed_rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "ERROR");

    session.clear_logs();
    assert!(session.displayed_rows().is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn truncate_crash_report_preview_preserves_utf8_boundaries() {
    let text = "崩潰".repeat(30_000);
    assert!(text.len() > 128 * 1024);
    let truncated = msm_app::monitor_view::truncate_crash_report_preview(text);
    assert!(truncated.contains("已截斷"));
    assert!(truncated.len() < 135 * 1024);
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
    assert!(session.send_command("say hi\nop evil").is_err());
    assert!(session.send_command("say hi\r\nstop").is_err());
    session.clear_logs();
    assert!(session.export_console_text().is_empty());
}

#[test]
fn is_player_list_command_matches_only_roster_mutating_commands() {
    use msm_app::monitor_view::is_player_list_command;

    for cmd in [
        "op Steve",
        "/DEOP Steve",
        "kick Alex griefing",
        "ban BadGuy",
        "/pardon BadGuy",
        "ban-ip 1.2.3.4",
        "pardon-ip 1.2.3.4",
        "whitelist add Notch",
        "/WHITELIST REMOVE Notch",
    ] {
        assert!(is_player_list_command(cmd), "expected match for: {cmd}");
    }
    for cmd in [
        "",
        "list",
        "say hello",
        "whitelist list",
        "whitelist on",
        "stop",
        "operator foo",
    ] {
        assert!(!is_player_list_command(cmd), "unexpected match for: {cmd}");
    }
}
