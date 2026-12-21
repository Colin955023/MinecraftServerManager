//! 真實 Windows 版本偵測（透過 ntdll.dll 的 RtlGetVersion，不受 manifest 偽裝影響）。

/// 作業系統版本資訊。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsVersion {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
}

impl WindowsVersion {
    /// 取得目前執行環境的真實 Windows 版本。
    pub fn detect_current() -> Self {
        #[repr(C)]
        struct OsVersionInfoW {
            os_version_info_size: u32,
            major_version: u32,
            minor_version: u32,
            build_number: u32,
            platform_id: u32,
            csd_version: [u16; 128],
        }

        type RtlGetVersionFn = unsafe extern "system" fn(*mut OsVersionInfoW) -> i32;

        // Safety: ntdll.dll 為 Windows 核心模組，且結構體欄位與 OSVERSIONINFOW 完全對齊。
        unsafe {
            use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

            let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
            if ntdll.is_null() {
                return Self {
                    major: 0,
                    minor: 0,
                    build: 0,
                };
            }

            let Some(proc_addr) = GetProcAddress(ntdll, c"RtlGetVersion".as_ptr().cast()) else {
                return Self {
                    major: 0,
                    minor: 0,
                    build: 0,
                };
            };

            let rtl_get_version: RtlGetVersionFn = std::mem::transmute(proc_addr);
            let mut info = OsVersionInfoW {
                os_version_info_size: std::mem::size_of::<OsVersionInfoW>() as u32,
                major_version: 0,
                minor_version: 0,
                build_number: 0,
                platform_id: 0,
                csd_version: [0u16; 128],
            };

            if rtl_get_version(&mut info) == 0 {
                Self {
                    major: info.major_version,
                    minor: info.minor_version,
                    build: info.build_number,
                }
            } else {
                Self {
                    major: 0,
                    minor: 0,
                    build: 0,
                }
            }
        }
    }
}
