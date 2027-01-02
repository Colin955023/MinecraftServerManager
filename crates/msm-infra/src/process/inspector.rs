use std::io;
use std::process::Command;

use msm_core::{
    CoreError, CoreResult, ProcessInspectorPort, ProcessResourceSnapshot, ProcessStartTimeStatus,
};
use msm_win32::process_safety::{query_process_memory, query_process_times};

use std::os::windows::process::CommandExt;

pub const FILETIME_TO_UTC_TICKS_OFFSET: i64 = 504_911_232_000_000_000;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const ERROR_ACCESS_DENIED: i32 = 5;

pub const fn filetime_to_utc_ticks(filetime_100ns: u64) -> i64 {
    (filetime_100ns as i64).saturating_add(FILETIME_TO_UTC_TICKS_OFFSET)
}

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
        let mem = query_process_memory(pid).map_err(|e| {
            CoreError::process(format!("Failed to query memory for process {pid}: {e}"))
        })?;
        let times = query_process_times(pid).map_err(|e| {
            CoreError::process(format!("Failed to query CPU times for process {pid}: {e}"))
        })?;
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
        let _pinned_handle = match msm_win32::open_process_with_times(pid) {
            Ok((handle, times)) => {
                let actual = filetime_to_utc_ticks(times.creation_100ns);
                if actual.saturating_sub(expected_start_ticks).abs() > tolerance_ticks {
                    return Ok(true);
                }
                handle
            }
            Err(err) => {
                if err.raw_os_error() == Some(ERROR_ACCESS_DENIED)
                    || err.kind() == io::ErrorKind::PermissionDenied
                {
                    return Err(CoreError::process(format!(
                        "Permission denied while querying process {pid}; termination cancelled"
                    )));
                }
                return Ok(true);
            }
        };

        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
        let taskkill = std::path::PathBuf::from(sys_root)
            .join("System32")
            .join("taskkill.exe");
        let mut cmd = Command::new(taskkill);
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
        cmd.creation_flags(CREATE_NO_WINDOW);

        let status = cmd
            .status()
            .map_err(|e| CoreError::process(format!("Failed to run taskkill: {e}")))?;
        Ok(status.success())
    }
}
