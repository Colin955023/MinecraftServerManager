#[test]
fn job_object_memory_times_and_power_helpers_work() {
    use msm_win32::{
        JobObject, SleepInhibitor, query_process_memory, query_process_times,
        set_current_process_eco_qos,
    };

    let _job = JobObject::new_kill_on_close().expect("建立 Job Object 失敗");

    let pid = std::process::id();
    let mem = query_process_memory(pid).expect("查詢本行程記憶體失敗");
    assert!(mem.working_set_bytes > 0);
    assert!(mem.private_bytes > 0);

    let times = query_process_times(pid).expect("查詢本行程 CPU 時間失敗");
    assert!(times.creation_100ns > 0);

    {
        let guard = SleepInhibitor::acquire();
        assert!(guard.is_active());
    }

    // 僅確認 API 呼叫安全不崩潰，並於結束前復原
    let _ = set_current_process_eco_qos(true);
    let _ = set_current_process_eco_qos(false);
}

#[test]
fn single_instance_guard_blocks_duplicate_and_releases_on_drop() {
    use std::time::{SystemTime, UNIX_EPOCH};

    use msm_win32::SingleInstanceGuard;

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("系統時間異常")
        .as_nanos();
    let mutex_name = format!("Local\\MSM_TEST_SINGLE_{}_{nanos}", std::process::id());

    let first = SingleInstanceGuard::try_acquire(&mutex_name)
        .expect("第一次取得 Mutex 不應失敗")
        .expect("第一次應成功取得鎖");
    let second =
        SingleInstanceGuard::try_acquire(&mutex_name).expect("第二次取得 Mutex 不應發生系統錯誤");
    assert!(second.is_none(), "重複取得應回傳 None");

    drop(first);

    let third = SingleInstanceGuard::try_acquire(&mutex_name)
        .expect("釋放後重新取得不應失敗")
        .expect("釋放後應可重新取得鎖");
    drop(third);
}
