//! Win32 Named Mutex 單一執行個體防護。

use std::io;

/// 持有期間獨佔指定名稱的系統 Mutex，離開作用域自動釋放。
pub struct SingleInstanceGuard {
    _handle: crate::fs_handle::OwnedHandle,
}

impl SingleInstanceGuard {
    /// 嘗試取得單一執行個體鎖；若已被其他執行個體持有，回傳 Ok(None)。
    pub fn try_acquire(mutex_name: &str) -> io::Result<Option<Self>> {
        use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
        use windows_sys::Win32::System::Threading::CreateMutexW;

        let wide = crate::dialogs::os_to_wide_null(mutex_name);

        // Safety: wide 為以 null 結尾之有效 UTF-16 名稱，建立後立即檢查 ERROR_ALREADY_EXISTS。
        unsafe {
            let raw = CreateMutexW(std::ptr::null(), 0, wide.as_ptr());
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            let handle = crate::fs_handle::OwnedHandle::new(raw);

            if GetLastError() == ERROR_ALREADY_EXISTS {
                return Ok(None);
            }

            Ok(Some(Self { _handle: handle }))
        }
    }
}

fn os_user_name() -> String {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn GetUserNameW(lpBuffer: *mut u16, pcbBuffer: *mut u32) -> i32;
    }
    let mut buf = [0u16; 257];
    let mut len = buf.len() as u32;
    // Safety: 傳入有效 stack buffer 與其長度，成功時回傳含 null 結尾字元數。
    let ok = unsafe { GetUserNameW(buf.as_mut_ptr(), &raw mut len) };
    if ok != 0 && len > 1 && (len as usize) <= buf.len() {
        let end = (len as usize - 1).min(buf.len());
        return String::from_utf16_lossy(&buf[..end]);
    }
    std::env::var("USERNAME").unwrap_or_default()
}

fn scoped_pipe_name(pipe_name: &str) -> String {
    let user_tag = os_user_name();
    if user_tag.is_empty() {
        pipe_name.to_owned()
    } else {
        let safe_user: String = user_tag
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if safe_user.is_empty() {
            pipe_name.to_owned()
        } else {
            format!("{pipe_name}_{safe_user}")
        }
    }
}

/// 喚醒既有的單一執行個體視窗（透過 Named Pipe 傳送喚醒訊號）。
pub fn notify_existing_instance(pipe_name: &str) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, OPEN_EXISTING, WriteFile};
    use windows_sys::Win32::System::Pipes::WaitNamedPipeW;

    let scoped = scoped_pipe_name(pipe_name);
    let wide = crate::dialogs::os_to_wide_null(&scoped);
    // Safety: 透過 Named Pipe 連線既有執行個體並寫入單一喚醒位元組。
    unsafe {
        let _ = WaitNamedPipeW(wide.as_ptr(), 500);
        let handle = CreateFileW(
            wide.as_ptr(),
            GENERIC_WRITE,
            0,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE {
            return false;
        }
        let payload = *b"W";
        let mut written: u32 = 0;
        let ok = WriteFile(
            handle,
            payload.as_ptr(),
            payload.len() as u32,
            &mut written,
            std::ptr::null_mut(),
        ) != 0;
        CloseHandle(handle);
        ok
    }
}

/// 在背景啟動 Named Pipe 監聽執行緒，收到重複啟動訊號時呼叫 on_wakeup。
pub fn spawn_wakeup_listener(pipe_name: &str, on_wakeup: impl Fn() + Send + 'static) {
    let pipe = pipe_name.to_owned();
    if let Err(err) = std::thread::Builder::new()
        .name("msm-wakeup-pipe".to_owned())
        .spawn(move || {
            use windows_sys::Win32::Foundation::{
                ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE,
            };
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND, ReadFile,
            };
            use windows_sys::Win32::System::Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
                PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
            };

            let scoped_pipe = scoped_pipe_name(&pipe);

            let wide = crate::dialogs::os_to_wide_null(&scoped_pipe);

            let mut fail_count: u32 = 0;
            loop {
                // Safety: 建立僅允許本機入站且拒絕遠端用戶端的單一實例 Named Pipe。
                let handle = unsafe {
                    CreateNamedPipeW(
                        wide.as_ptr(),
                        PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
                        PIPE_TYPE_BYTE
                            | PIPE_READMODE_BYTE
                            | PIPE_WAIT
                            | PIPE_REJECT_REMOTE_CLIENTS,
                        1,
                        64,
                        64,
                        0,
                        std::ptr::null(),
                    )
                };
                if handle == INVALID_HANDLE_VALUE {
                    fail_count = fail_count.saturating_add(1);
                    if fail_count >= 12 {
                        break;
                    }
                    let backoff_ms = (500u64.saturating_mul(1u64 << fail_count.min(4))).min(8000);
                    std::thread::sleep(std::time::Duration::from_millis(backoff_ms));
                    continue;
                }
                fail_count = 0;
                let pipe_handle = crate::fs_handle::OwnedHandle::new(handle);
                // Safety: 等待下一個執行個體連線。
                let connected = unsafe {
                    ConnectNamedPipe(pipe_handle.as_raw(), std::ptr::null_mut()) != 0
                        || GetLastError() == ERROR_PIPE_CONNECTED
                };
                if connected {
                    let mut buf = [0u8; 16];
                    let mut read: u32 = 0;
                    // Safety: 讀取喚醒位元組後中斷連線並觸發回呼；handle 離開作用域時由 OwnedHandle 關閉。
                    unsafe {
                        let _ = ReadFile(
                            pipe_handle.as_raw(),
                            buf.as_mut_ptr(),
                            buf.len() as u32,
                            &mut read,
                            std::ptr::null_mut(),
                        );
                        let _ = DisconnectNamedPipe(pipe_handle.as_raw());
                    }
                    on_wakeup();
                }
            }
        })
    {
        eprintln!("啟動單一實例喚醒管道執行緒失敗：{err}");
    }
}

/// 還原最小化狀態並將指定視窗帶至前景。
pub fn restore_and_focus_window(hwnd: isize) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    if hwnd == 0 {
        return;
    }
    let raw = hwnd as HWND;
    // Safety: 傳入呼叫端持有的有效主視窗 HWND。
    unsafe {
        if IsIconic(raw) != 0 {
            let _ = ShowWindow(raw, SW_RESTORE);
        }
        let _ = SetForegroundWindow(raw);
    }
}
