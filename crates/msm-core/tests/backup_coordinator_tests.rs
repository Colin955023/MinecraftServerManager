use std::time::{Duration, SystemTime};

use msm_core::{
    LiveBackupCoordinator, LiveBackupState, MemoryCheckLevel, SaveOutputSignal,
    ScheduledBackupPolicy, apply_memory_flags, calculate_memory_fraction_mb, check_server_memory,
    normalize_optional_min_memory_mb, parse_memory_setting,
};
use msm_domain::{LoaderKind, MinecraftVersion, ServerConfig, ServerConfigParams, ServerName};

fn sample_config(interval_hours: u32) -> ServerConfig {
    ServerConfig::new(ServerConfigParams {
        name: ServerName::parse("survival").unwrap(),
        minecraft_version: MinecraftVersion::parse("1.21.4").unwrap(),
        loader_type: LoaderKind::Paper,
        loader_version: "100".to_owned(),
        memory_max_mb: 4096,
        memory_min_mb: Some(2048),
        path: "C:\\Servers\\survival".to_owned(),
        jvm_args: Vec::new(),
        backup_path: "C:\\Backups".to_owned(),
        java_path: String::new(),
        backup_interval_hours: interval_hours,
    })
    .unwrap()
}

#[test]
fn live_backup_state_machine_recovers_on_error() {
    let mut coord = LiveBackupCoordinator::default();
    assert_eq!(coord.state(), LiveBackupState::Idle);
    assert_eq!(coord.begin_pause_save(), Ok("save-off"));
    assert!(coord.needs_save_on_recovery());
    assert_eq!(coord.begin_flush_save(), Ok("save-all flush"));
    assert_eq!(coord.fallback_flush_command(), Some("save-all"));

    // 模擬中途異常：begin_resume_save 必須仍要求送出 save-on
    assert_eq!(coord.begin_resume_save(), Some("save-on"));
    coord.abort_keeping_recovery_flag();
    assert_eq!(coord.state(), LiveBackupState::Idle);
    assert!(coord.needs_save_on_recovery());

    // 正常完整流程
    let mut ok = LiveBackupCoordinator::new(Duration::from_secs(30));
    assert_eq!(ok.begin_pause_save(), Ok("save-off"));
    assert_eq!(ok.begin_flush_save(), Ok("save-all flush"));
    assert!(ok.mark_saved_and_begin_archiving().is_ok());
    assert_eq!(ok.state(), LiveBackupState::Archiving);
    assert_eq!(ok.begin_resume_save(), Some("save-on"));
    ok.finish_resume();
    assert_eq!(ok.state(), LiveBackupState::Idle);
    assert!(!ok.needs_save_on_recovery());
}

#[test]
fn classifies_minecraft_save_output_lines() {
    assert_eq!(
        LiveBackupCoordinator::classify_output_line(
            "[12:00:00 INFO]: Automatic saving is now disabled"
        ),
        SaveOutputSignal::AutoSaveDisabled
    );
    assert_eq!(
        LiveBackupCoordinator::classify_output_line("[12:00:01 INFO]: Saved the game"),
        SaveOutputSignal::WorldSaved
    );
    assert_eq!(
        LiveBackupCoordinator::classify_output_line("[12:00:01 INFO]: Saved the world"),
        SaveOutputSignal::WorldSaved
    );
    assert_eq!(
        LiveBackupCoordinator::classify_output_line(
            "[12:00:02 INFO]: Automatic saving is now enabled"
        ),
        SaveOutputSignal::AutoSaveEnabled
    );
    assert_eq!(
        LiveBackupCoordinator::classify_output_line("Unknown or incomplete command"),
        SaveOutputSignal::UnknownCommand
    );
    assert_eq!(
        LiveBackupCoordinator::classify_output_line("Player joined the game"),
        SaveOutputSignal::None
    );
}

#[test]
fn scheduled_backup_policy_checks_interval_and_busy_state() {
    let disabled = sample_config(0);
    let base = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000);
    assert_eq!(ScheduledBackupPolicy::next_run_time(&disabled, base), None);

    let enabled = sample_config(3);
    let next = ScheduledBackupPolicy::next_run_time(&enabled, base).unwrap();
    assert_eq!(next, base + Duration::from_secs(3 * 3600));
    assert!(!ScheduledBackupPolicy::should_trigger(
        &enabled,
        true,
        false,
        next - Duration::from_secs(1),
        Some(next)
    ));
    assert!(!ScheduledBackupPolicy::should_trigger(
        &enabled,
        false,
        false,
        next,
        Some(next)
    ));
    assert!(!ScheduledBackupPolicy::should_trigger(
        &enabled,
        true,
        true,
        next,
        Some(next)
    ));
    assert!(ScheduledBackupPolicy::should_trigger(
        &enabled,
        true,
        false,
        next,
        Some(next)
    ));
}

#[test]
fn memory_helpers_parse_check_and_rewrite() {
    assert_eq!(
        parse_memory_setting("-Xms512M -Xmx4G -Xmx6144M", "Xmx"),
        Some(6144)
    );
    assert_eq!(
        parse_memory_setting("-XX:MaxRAM=8G -Xms2g", "Xms"),
        Some(2048)
    );
    assert_eq!(normalize_optional_min_memory_mb(Some(5000), 4096), None);
    assert_eq!(
        normalize_optional_min_memory_mb(Some(1024), 4096),
        Some(1024)
    );
    assert_eq!(calculate_memory_fraction_mb(16_384, 1, 4), Some(4096));

    let warn = check_server_memory("10000", "2048", 16_384, false);
    assert_eq!(warn.level, MemoryCheckLevel::Warning);
    let clamped = check_server_memory("20000", "2048", 16_384, true);
    assert_eq!(clamped.level, MemoryCheckLevel::Warning);
    assert_eq!(clamped.max_mb, 16_384);

    let updated = apply_memory_flags("java -Xmx2G -jar server.jar", 1024, 4096);
    assert_eq!(updated, "java -Xms1024M -Xmx4096M -jar server.jar");
}
