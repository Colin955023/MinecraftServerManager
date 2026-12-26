//! Win32 Named Mutex 單一執行個體防護。

use std::io;

/// 持有期間獨佔指定名稱的系統 Mutex，離開作用域自動釋放。
pub struct SingleInstanceGuard {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

// Safety: Named Mutex 核心物件控制代碼在 Drop 時安全關閉。
unsafe impl Send for SingleInstanceGuard {}
unsafe impl Sync for SingleInstanceGuard {}

impl SingleInstanceGuard {
    /// 嘗試取得單一執行個體鎖；若已被其他執行個體持有，回傳 Ok(None)。
    pub fn try_acquire(mutex_name: &str) -> io::Result<Option<Self>> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
        use windows_sys::Win32::System::Threading::CreateMutexW;

        let wide: Vec<u16> = std::ffi::OsStr::new(mutex_name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        // Safety: wide 為以 null 結尾之有效 UTF-16 名稱，建立後立即檢查 ERROR_ALREADY_EXISTS。
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, wide.as_ptr());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }

            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);
                return Ok(None);
            }

            Ok(Some(Self { handle }))
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // Safety: self 獨佔持有有效 Mutex handle。
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
    }
}

fn scoped_pipe_name(pipe_name: &str) -> String {
    let user_tag = std::env::var("USERNAME").unwrap_or_default();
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
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, OPEN_EXISTING, WriteFile};
    use windows_sys::Win32::System::Pipes::WaitNamedPipeW;

    let scoped = scoped_pipe_name(pipe_name);
    let wide: Vec<u16> = std::ffi::OsStr::new(&scoped)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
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
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Foundation::{
                CloseHandle, ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE,
            };
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND, ReadFile,
            };
            use windows_sys::Win32::System::Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
                PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
            };

            let scoped_pipe = scoped_pipe_name(&pipe);

            let wide: Vec<u16> = std::ffi::OsStr::new(&scoped_pipe)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();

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
                // Safety: 等待下一個執行個體連線。
                let connected = unsafe {
                    ConnectNamedPipe(handle, std::ptr::null_mut()) != 0
                        || GetLastError() == ERROR_PIPE_CONNECTED
                };
                if connected {
                    let mut buf = [0u8; 16];
                    let mut read: u32 = 0;
                    // Safety: 讀取喚醒位元組後中斷連線並觸發回呼。
                    unsafe {
                        let _ = ReadFile(
                            handle,
                            buf.as_mut_ptr(),
                            buf.len() as u32,
                            &mut read,
                            std::ptr::null_mut(),
                        );
                        let _ = DisconnectNamedPipe(handle);
                    }
                    on_wakeup();
                }
                // Safety: 關閉單次連線的 Pipe 控制代碼。
                unsafe {
                    CloseHandle(handle);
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
