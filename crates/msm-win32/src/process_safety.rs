use std::io;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessMemoryStats {
    pub working_set_bytes: u64,
    pub private_working_set_bytes: u64,
    pub private_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessCpuTimes {
    pub kernel_100ns: u64,
    pub user_100ns: u64,
    pub creation_100ns: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MitigationReport {
    pub no_remote_images: bool,
    pub disable_extension_points: bool,
}

pub struct JobObject {
    handle: crate::fs_handle::OwnedHandle,
}

impl JobObject {
    pub fn new_kill_on_close() -> io::Result<Self> {
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };

        // SAFETY: Creates an anonymous Job Object and configures extended limit info.
        unsafe {
            let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            let handle = crate::fs_handle::OwnedHandle::new(raw);

            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

            let ok = SetInformationJobObject(
                handle.as_raw(),
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }

            Ok(Self { handle })
        }
    }

    pub fn assign_pid(&self, pid: u32) -> io::Result<()> {
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
        };

        // SAFETY: Opens the target process handle; OwnedHandle closes it after assignment.
        unsafe {
            let raw_proc = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
            if raw_proc.is_null() {
                return Err(io::Error::last_os_error());
            }
            let proc_handle = crate::fs_handle::OwnedHandle::new(raw_proc);
            let ok = AssignProcessToJobObject(self.handle.as_raw(), proc_handle.as_raw());
            if ok == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        }
    }
}

pub fn query_process_memory(pid: u32) -> io::Result<ProcessMemoryStats> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    #[repr(C)]
    #[allow(non_snake_case)]
    struct ProcessMemoryCountersEx2 {
        cb: u32,
        PageFaultCount: u32,
        PeakWorkingSetSize: usize,
        WorkingSetSize: usize,
        QuotaPeakPagedPoolUsage: usize,
        QuotaPagedPoolUsage: usize,
        QuotaPeakNonPagedPoolUsage: usize,
        QuotaNonPagedPoolUsage: usize,
        PagefileUsage: usize,
        PeakPagefileUsage: usize,
        PrivateUsage: usize,
        PrivateWorkingSetSize: usize,
        SharedCommitUsage: u64,
    }

    // SAFETY: Queries limited process info and closes the handle immediately afterward.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }

        let mut counters2: ProcessMemoryCountersEx2 = std::mem::zeroed();
        let cb2 = std::mem::size_of::<ProcessMemoryCountersEx2>() as u32;
        counters2.cb = cb2;
        if K32GetProcessMemoryInfo(handle, (&raw mut counters2).cast(), cb2) != 0 {
            CloseHandle(handle);
            return Ok(ProcessMemoryStats {
                working_set_bytes: counters2.WorkingSetSize as u64,
                private_working_set_bytes: counters2.PrivateWorkingSetSize as u64,
                private_bytes: counters2.PrivateUsage as u64,
            });
        }

        let mut counters: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        let cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        counters.cb = cb;

        let ok = K32GetProcessMemoryInfo(handle, (&raw mut counters).cast(), cb);
        let err = if ok == 0 {
            Some(io::Error::last_os_error())
        } else {
            None
        };
        CloseHandle(handle);

        match err {
            Some(e) => Err(e),
            None => Ok(ProcessMemoryStats {
                working_set_bytes: counters.WorkingSetSize as u64,
                private_working_set_bytes: 0,
                private_bytes: counters.PrivateUsage as u64,
            }),
        }
    }
}

pub struct ProcessHandleGuard {
    _handle: crate::fs_handle::OwnedHandle,
}

pub fn open_process_with_times(pid: u32) -> io::Result<(ProcessHandleGuard, ProcessCpuTimes)> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    const fn filetime_to_u64(ft: FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
    }

    // SAFETY: Opens a limited-query handle and populates stack FILETIME structs; handle is owned by OwnedHandle.
    unsafe {
        let raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let handle = crate::fs_handle::OwnedHandle::new(raw);

        let mut creation: FILETIME = std::mem::zeroed();
        let mut exit: FILETIME = std::mem::zeroed();
        let mut kernel: FILETIME = std::mem::zeroed();
        let mut user: FILETIME = std::mem::zeroed();

        let ok = GetProcessTimes(
            handle.as_raw(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        );
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((
            ProcessHandleGuard { _handle: handle },
            ProcessCpuTimes {
                kernel_100ns: filetime_to_u64(kernel),
                user_100ns: filetime_to_u64(user),
                creation_100ns: filetime_to_u64(creation),
            },
        ))
    }
}

pub fn query_process_times(pid: u32) -> io::Result<ProcessCpuTimes> {
    open_process_with_times(pid).map(|(_, times)| times)
}

pub struct SleepInhibitor {
    active: bool,
    _not_send: std::marker::PhantomData<*const ()>,
}

impl SleepInhibitor {
    pub fn acquire() -> Self {
        use windows_sys::Win32::System::Power::{
            ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
        };
        // SAFETY: Adjusts only the calling thread's execution state flags.
        let prev = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        Self {
            active: prev != 0,
            _not_send: std::marker::PhantomData,
        }
    }
}

impl Drop for SleepInhibitor {
    fn drop(&mut self) {
        if self.active {
            use windows_sys::Win32::System::Power::{ES_CONTINUOUS, SetThreadExecutionState};
            // SAFETY: Clears ES_SYSTEM_REQUIRED to restore automatic system sleep.
            unsafe {
                let _ = SetThreadExecutionState(ES_CONTINUOUS);
            }
            self.active = false;
        }
    }
}

pub fn set_current_process_eco_qos(enabled: bool) -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
        ProcessPowerThrottling, SetProcessInformation,
    };

    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if enabled {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
    };

    // SAFETY: Applies EcoQoS throttling hint to GetCurrentProcess() with a valid stack struct.
    let ok = unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw const state).cast(),
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    };
    ok != 0
}

pub fn apply_process_mitigations() -> MitigationReport {
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
    };
    use windows_sys::Win32::System::Threading::{
        ProcessExtensionPointDisablePolicy, ProcessImageLoadPolicy, SetProcessMitigationPolicy,
    };

    // 0x1 (NoRemoteImages) | 0x4 (PreferSystem32Images)
    let image_load_flags: u32 = 0x5;
    let ext_point_flags: u32 = 0x1;

    // SAFETY: Configures Win32 default DLL search directory to System32 only and applies
    // process mitigation bitmasks (4-byte DWORD each on Win32 ABI).
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);

        let no_remote_images = SetProcessMitigationPolicy(
            ProcessImageLoadPolicy,
            (&raw const image_load_flags).cast(),
            std::mem::size_of::<u32>(),
        ) != 0;

        let disable_extension_points = SetProcessMitigationPolicy(
            ProcessExtensionPointDisablePolicy,
            (&raw const ext_point_flags).cast(),
            std::mem::size_of::<u32>(),
        ) != 0;

        MitigationReport {
            no_remote_images,
            disable_extension_points,
        }
    }
}

pub fn query_system_total_memory_mb() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: status.dwLength is initialized and status points to writable stack memory.
    let ok = unsafe { GlobalMemoryStatusEx(&raw mut status) };
    if ok != 0 {
        status.ullTotalPhys / (1024 * 1024)
    } else {
        0
    }
}
