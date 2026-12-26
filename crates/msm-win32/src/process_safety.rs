//! Windows 行程安全與系統整合：Job Object、記憶體／CPU 查詢、EcoQoS、防睡眠與行程緩解。

use std::io;

/// 行程記憶體用量快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessMemoryStats {
    pub working_set_bytes: u64,
    pub private_working_set_bytes: u64,
    pub private_bytes: u64,
}

/// 行程 CPU 時間與啟動時間（單位：100 奈秒）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessCpuTimes {
    pub kernel_100ns: u64,
    pub user_100ns: u64,
    pub creation_100ns: u64,
}

/// 行程緩解策略套用結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MitigationReport {
    pub no_remote_images: bool,
    pub disable_extension_points: bool,
}

/// Job Object RAII 包裝：設定 JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE，避免子行程成為孤兒。
pub struct JobObject {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

// Safety: Win32 Job Object 控制代碼為核心物件，可安全跨執行緒傳遞並在 Drop 時關閉。
unsafe impl Send for JobObject {}
unsafe impl Sync for JobObject {}

impl JobObject {
    /// 建立隨主行程關閉自動終止子行程的 Job Object。
    pub fn new_kill_on_close() -> io::Result<Self> {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };

        // Safety: 建立匿名 Job Object 並設定延伸限制資訊。
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }

            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

            let ok = SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                let err = io::Error::last_os_error();
                CloseHandle(handle);
                return Err(err);
            }

            Ok(Self { handle })
        }
    }

    /// 將指定 PID 加入此 Job Object。
    pub fn assign_pid(&self, pid: u32) -> io::Result<()> {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
        };

        // Safety: 開啟目標行程控制代碼，指派完成後立即關閉該行程控制代碼。
        unsafe {
            let proc_handle = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
            if proc_handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let ok = AssignProcessToJobObject(self.handle, proc_handle);
            let err = if ok == 0 {
                Some(io::Error::last_os_error())
            } else {
                None
            };
            CloseHandle(proc_handle);
            match err {
                Some(e) => Err(e),
                None => Ok(()),
            }
        }
    }
}

impl Drop for JobObject {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // Safety: self 獨佔持有有效 Job Object handle。
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
    }
}

/// 查詢指定 PID 的記憶體用量（優先使用 `PROCESS_MEMORY_COUNTERS_EX2::PrivateWorkingSetSize` 對齊工作管理員）。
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

    // Safety: 查詢限定資訊，完成後立即關閉行程 handle。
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

/// 查詢指定 PID 的 CPU 時間與啟動時間（GetProcessTimes）。
pub fn query_process_times(pid: u32) -> io::Result<ProcessCpuTimes> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    const fn filetime_to_u64(ft: FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
    }

    // Safety: 傳入有效 stack 上 FILETIME 結構，完成後立即關閉行程 handle。
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }

        let mut creation: FILETIME = std::mem::zeroed();
        let mut exit: FILETIME = std::mem::zeroed();
        let mut kernel: FILETIME = std::mem::zeroed();
        let mut user: FILETIME = std::mem::zeroed();

        let ok = GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user);
        let err = if ok == 0 {
            Some(io::Error::last_os_error())
        } else {
            None
        };
        CloseHandle(handle);

        match err {
            Some(e) => Err(e),
            None => Ok(ProcessCpuTimes {
                kernel_100ns: filetime_to_u64(kernel),
                user_100ns: filetime_to_u64(user),
                creation_100ns: filetime_to_u64(creation),
            }),
        }
    }
}

/// 防系統自動睡眠 RAII Guard（備份或大型壓縮期間使用，離開作用域自動復原）。
pub struct SleepInhibitor {
    active: bool,
    _not_send: std::marker::PhantomData<*const ()>,
}

impl SleepInhibitor {
    pub fn acquire() -> Self {
        use windows_sys::Win32::System::Power::{
            ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
        };
        // Safety: 僅調整目前執行緒之系統電源要求狀態。
        let prev = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        Self {
            active: prev != 0,
            _not_send: std::marker::PhantomData,
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }
}

impl Drop for SleepInhibitor {
    fn drop(&mut self) {
        if self.active {
            use windows_sys::Win32::System::Power::{ES_CONTINUOUS, SetThreadExecutionState};
            // Safety: 清除 ES_SYSTEM_REQUIRED 旗標恢復系統自動睡眠。
            unsafe {
                let _ = SetThreadExecutionState(ES_CONTINUOUS);
            }
            self.active = false;
        }
    }
}

/// 對目前主程式啟用或停用 EcoQoS 節能排程（**絕不可呼叫在子行程 Java 上**）。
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

    // Safety: 僅針對 GetCurrentProcess() 套用電源節流提示。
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

/// 逐項套用行程安全緩解策略（禁止遠端載入 DLL、停用擴充點注入）；個別失敗不影響啟動。
pub fn apply_process_mitigations() -> MitigationReport {
    use windows_sys::Win32::System::Threading::{
        ProcessExtensionPointDisablePolicy, ProcessImageLoadPolicy, SetProcessMitigationPolicy,
    };

    // PROCESS_MITIGATION_IMAGE_LOAD_POLICY: bit 0 = NoRemoteImages
    let image_load_flags: u32 = 0x1;
    // PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY: bit 0 = DisableExtensionPoints
    let ext_point_flags: u32 = 0x1;

    // Safety: 兩政策結構在 Win32 ABI 上皆為單一 4-byte DWORD 位元遮罩。
    unsafe {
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

/// 查詢本機實體記憶體總量（MB）；失敗時回傳 0。
pub fn query_system_total_memory_mb() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // Safety: status 結構已完成 dwLength 初始化且為可寫堆疊記憶體。
    let ok = unsafe { GlobalMemoryStatusEx(&raw mut status) };
    if ok != 0 {
        status.ullTotalPhys / (1024 * 1024)
    } else {
        0
    }
}
