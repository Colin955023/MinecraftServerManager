//! Win32 行程啟動時間、記憶體／CPU 查詢與防 PID 重用誤殺的行程樹終止。

use std::io;
use std::process::Command;

use msm_core::{
    CoreError, CoreResult, ProcessInspectorPort, ProcessResourceSnapshot, ProcessStartTimeStatus,
};
use msm_win32::process_safety::{query_process_memory, query_process_times};

use std::os::windows::process::CommandExt;

/// Windows FILETIME（1601-01-01 UTC）與 .NET DateTime.UtcTicks（0001-01-01 UTC）之差（單位：100 奈秒）。
pub const FILETIME_TO_UTC_TICKS_OFFSET: i64 = 504_911_232_000_000_000;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const ERROR_ACCESS_DENIED: i32 = 5;

/// 將 Windows FILETIME（100ns）轉為相容 running_servers.json 的 UTC ticks。
pub const fn filetime_to_utc_ticks(filetime_100ns: u64) -> i64 {
    (filetime_100ns as i64).saturating_add(FILETIME_TO_UTC_TICKS_OFFSET)
}

/// 基於 Win32 原生 API 的行程檢查器。
#[derive(Debug, Default, Clone, Copy)]
pub struct Win32ProcessInspector;

impl Win32ProcessInspector {
    pub fn new() -> Self {
        Self
    }
}

impl ProcessInspectorPort for Win32ProcessInspector {
    fn query_start_time(&self, pid: u32) -> ProcessStartTimeStatus {
        if pid == 0 {
            return ProcessStartTimeStatus::NotFound;
        }
        match query_process_times(pid) {
            Ok(times) => ProcessStartTimeStatus::Found(filetime_to_utc_ticks(times.creation_100ns)),
            Err(err) => {
                if err.raw_os_error() == Some(ERROR_ACCESS_DENIED)
                    || err.kind() == io::ErrorKind::PermissionDenied
                {
                    ProcessStartTimeStatus::AccessDenied
                } else {
                    ProcessStartTimeStatus::NotFound
                }
            }
        }
    }

    fn query_resources(&self, pid: u32) -> CoreResult<ProcessResourceSnapshot> {
        let mem = query_process_memory(pid)
            .map_err(|e| CoreError::process(format!("查詢行程 {pid} 記憶體失敗：{e}")))?;
        let times = query_process_times(pid)
            .map_err(|e| CoreError::process(format!("查詢行程 {pid} CPU 時間失敗：{e}")))?;
        Ok(ProcessResourceSnapshot {
            working_set_bytes: mem.working_set_bytes,
            private_working_set_bytes: mem.private_working_set_bytes,
            private_bytes: mem.private_bytes,
            kernel_time_100ns: times.kernel_100ns,
            user_time_100ns: times.user_100ns,
        })
    }

    fn kill_process_tree(
        &self,
        pid: u32,
        expected_start_ticks: i64,
        tolerance_ticks: i64,
    ) -> CoreResult<bool> {
        match self.query_start_time(pid) {
            ProcessStartTimeStatus::NotFound => return Ok(true),
            ProcessStartTimeStatus::AccessDenied => {
                return Err(CoreError::process(format!(
                    "無權限查詢行程 {pid}，已取消終止"
                )));
            }
            ProcessStartTimeStatus::Found(actual) => {
                if actual.saturating_sub(expected_start_ticks).abs() > tolerance_ticks {
                    // 啟動時間超出容差表示 PID 已被其他行程重用，不可誤殺。
                    return Ok(true);
                }
            }
        }

        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
        let taskkill = std::path::PathBuf::from(sys_root)
            .join("System32")
            .join("taskkill.exe");
        let mut cmd = Command::new(taskkill);
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
        cmd.creation_flags(CREATE_NO_WINDOW);

        let status = cmd
            .status()
            .map_err(|e| CoreError::process(format!("執行 taskkill 失敗：{e}")))?;
        Ok(status.success())
    }
}
