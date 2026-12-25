//! 共用 Win32 本機時區時間轉換與格式化工具（支援歷史夏令時間，無外部套件相依）。

use std::time::{SystemTime, UNIX_EPOCH};

/// Unix epoch（1970-01-01 UTC）與 Windows FILETIME epoch（1601-01-01 UTC）之差（秒）。
pub const UNIX_TO_FILETIME_SECS: i128 = 11_644_473_600;

/// 拆解後的日期與時間（本機時區，若 Win32 轉換失敗或非 Windows 則退回 UTC）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalDateTime {
    pub year: i64,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

/// 將 Unix 秒數轉為本機時區日期時間（Windows 使用 `SystemTimeToTzSpecificLocalTime` 套用歷史夏令時間）。
pub fn unix_secs_to_local_datetime(unix_secs: i64) -> LocalDateTime {
    if let Some(dt) = win32_local_datetime(unix_secs) {
        return dt;
    }
    let days = unix_secs.div_euclid(86_400);
    let day_secs = unix_secs.rem_euclid(86_400);
    let hour = (day_secs / 3_600) as u16;
    let minute = ((day_secs % 3_600) / 60) as u16;
    let second = (day_secs % 60) as u16;
    let (year, month, day) = civil_from_days(days);
    LocalDateTime {
        year,
        month: month as u16,
        day: day as u16,
        hour,
        minute,
        second,
    }
}

/// 將 `SystemTime` 格式化為本機時區 `YYYY/MM/DD hh:mm`。
pub fn format_system_time_ymd_hm(time: SystemTime) -> String {
    let secs = match time.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    };
    let dt = unix_secs_to_local_datetime(secs);
    format!(
        "{:04}/{:02}/{:02} {:02}:{:02}",
        dt.year, dt.month, dt.day, dt.hour, dt.minute
    )
}

/// 將 Unix 秒數格式化為本機時區 `YYYY-MM-DD hh:mm:ss`（`0` 回傳空字串）。
pub fn format_unix_secs_local(secs: u64) -> String {
    if secs == 0 {
        return String::new();
    }
    let dt = unix_secs_to_local_datetime(secs.min(i64::MAX as u64) as i64);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second
    )
}

/// Howard Hinnant civil-from-days 演算法（作為 Win32 失敗與非 Windows 的 UTC 備援）。
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    (y, m as i64, d as i64)
}

fn win32_local_datetime(unix_secs: i64) -> Option<LocalDateTime> {
    let ft_secs = i128::from(unix_secs).checked_add(UNIX_TO_FILETIME_SECS)?;
    if ft_secs < 0 {
        return None;
    }
    let ft_100ns = u64::try_from(ft_secs.checked_mul(10_000_000)?).ok()?;

    #[repr(C)]
    #[allow(non_snake_case)]
    struct FileTime {
        dwLowDateTime: u32,
        dwHighDateTime: u32,
    }
    #[repr(C)]
    #[allow(non_snake_case)]
    struct SystemTimeWin {
        wYear: u16,
        wMonth: u16,
        wDayOfWeek: u16,
        wDay: u16,
        wHour: u16,
        wMinute: u16,
        wSecond: u16,
        wMilliseconds: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FileTimeToSystemTime(
            lpFileTime: *const FileTime,
            lpSystemTime: *mut SystemTimeWin,
        ) -> i32;
        fn SystemTimeToTzSpecificLocalTime(
            lpTimeZoneInformation: *const core::ffi::c_void,
            lpUniversalTime: *const SystemTimeWin,
            lpLocalTime: *mut SystemTimeWin,
        ) -> i32;
    }
    let ft = FileTime {
        dwLowDateTime: ft_100ns as u32,
        dwHighDateTime: (ft_100ns >> 32) as u32,
    };
    // Safety: 傳入合法 stack struct 指標；null 時區參數使用目前系統時區與對應年份 DST 規則。
    unsafe {
        let mut utc_st: SystemTimeWin = std::mem::zeroed();
        if FileTimeToSystemTime(&raw const ft, &raw mut utc_st) == 0 {
            return None;
        }
        let mut local_st: SystemTimeWin = std::mem::zeroed();
        if SystemTimeToTzSpecificLocalTime(core::ptr::null(), &raw const utc_st, &raw mut local_st)
            == 0
        {
            return None;
        }
        Some(LocalDateTime {
            year: i64::from(local_st.wYear),
            month: local_st.wMonth,
            day: local_st.wDay,
            hour: local_st.wHour,
            minute: local_st.wMinute,
            second: local_st.wSecond,
        })
    }
}
