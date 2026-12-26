use std::collections::BTreeMap;
use std::path::PathBuf;

use msm_core::{
    JvmOptionPolicy, ManagedProcessPort, ProcessInspectorPort, ProcessLaunchSpec,
    ProcessStartTimeStatus,
};
use msm_infra::{
    FILETIME_TO_UTC_TICKS_OFFSET, ProcessRunner, Win32ProcessInspector, filetime_to_utc_ticks,
};

#[test]
fn process_runner_captures_output_and_sanitizes_environment() {
    let mut env_overrides = BTreeMap::new();
    env_overrides.insert(
        "JAVA_TOOL_OPTIONS".to_owned(),
        Some("-javaagent:bad".to_owned()),
    );
    let sanitized = JvmOptionPolicy::create_server_process_env_overrides(
        vec!["MSM_SECRET".to_owned(), "JAVA_TOOL_OPTIONS".to_owned()],
        None,
    );
    // 確保會移除危險注入變數與 MSM_* 變數
    assert_eq!(sanitized.get("JAVA_TOOL_OPTIONS"), Some(&None));
    assert_eq!(sanitized.get("MSM_SECRET"), Some(&None));

    let spec = ProcessLaunchSpec {
        program: PathBuf::from("powershell.exe"),
        args: vec![
            "-NoProfile".to_owned(),
            "-Command".to_owned(),
            "Write-Output \"MSM_OUT:$($env:JAVA_TOOL_OPTIONS)|$($env:MSM_SECRET)|$($env:MSM_TEST_VAL)\""
                .to_owned(),
        ],
        working_dir: PathBuf::new(),
        env_overrides: {
            let mut m = sanitized;
            m.insert("MSM_TEST_VAL".to_owned(), Some("ok".to_owned()));
            m
        },
        no_window: true,
    };

    let runner = ProcessRunner::new();
    let proc = runner.spawn_managed(&spec).unwrap();
    let (code, output) = proc.wait_with_collected_output().unwrap();
    assert_eq!(code, 0);
    assert!(
        output.contains("MSM_OUT:||ok"),
        "預期環境淨化後僅保留覆寫值，實際輸出：{output}"
    );
}

#[test]
fn win32_process_inspector_reads_current_process_and_guards_pid_reuse() {
    let inspector = Win32ProcessInspector::new();
    let pid = std::process::id();
    let start = inspector.query_start_time(pid);
    match start {
        ProcessStartTimeStatus::Found(ticks) => {
            assert!(ticks > FILETIME_TO_UTC_TICKS_OFFSET);
        }
        other => panic!("預期找到目前行程啟動時間，實際：{other:?}"),
    }

    let res = inspector.query_resources(pid).unwrap();
    assert!(res.working_set_bytes > 0);
    assert_eq!(filetime_to_utc_ticks(0), FILETIME_TO_UTC_TICKS_OFFSET);

    // 啟動時間明顯不符時必須拒絕誤殺並安全回傳 Ok(true)
    assert!(inspector.kill_process_tree(pid, 1, 10_000_000).unwrap());
}

#[test]
fn process_runner_rejects_control_char_injection_in_stdin() {
    let spec = ProcessLaunchSpec {
        program: PathBuf::from("powershell.exe"),
        args: vec![
            "-NoProfile".to_owned(),
            "-Command".to_owned(),
            "Start-Sleep -Seconds 5".to_owned(),
        ],
        working_dir: PathBuf::new(),
        env_overrides: BTreeMap::new(),
        no_window: true,
    };
    let runner = ProcessRunner::new();
    let proc = runner.spawn_managed(&spec).unwrap();
    assert!(proc.write_stdin_line("say hi\nop evil").is_err());
    assert!(proc.write_stdin_line("say hi\rstop").is_err());
    assert!(proc.write_stdin_line("say hi\0x").is_err());
    let _ = proc.kill();
}
