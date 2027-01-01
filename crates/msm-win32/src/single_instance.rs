use std::io;

pub struct SingleInstanceGuard {
    _handle: crate::fs_handle::OwnedHandle,
}

impl SingleInstanceGuard {
    pub fn try_acquire(mutex_name: &str) -> io::Result<Option<Self>> {
        use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
        use windows_sys::Win32::System::Threading::CreateMutexW;

        let wide = crate::dialogs::os_to_wide_null(mutex_name);
        // SAFETY: wide is a valid null-terminated UTF-16 name; checks ERROR_ALREADY_EXISTS immediately after creation.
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

fn current_user_sid_string() -> Option<String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn ConvertSidToStringSidW(sid: *mut core::ffi::c_void, string_sid: *mut *mut u16) -> i32;
    }

    // SAFETY: Queries the current process token's User SID and frees the OS-allocated string buffer.
    unsafe {
        let mut raw_token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut raw_token) == 0
            || raw_token.is_null()
        {
            return None;
        }
        let token = crate::fs_handle::OwnedHandle::new(raw_token);
        let mut needed: u32 = 0;
        let _ = GetTokenInformation(
            token.as_raw(),
            TokenUser,
            std::ptr::null_mut(),
            0,
            &raw mut needed,
        );
        if needed == 0 {
            return None;
        }
        let mut buf = vec![0u8; needed as usize];
        if GetTokenInformation(
            token.as_raw(),
            TokenUser,
            buf.as_mut_ptr().cast(),
            needed,
            &raw mut needed,
        ) == 0
        {
            return None;
        }
        let token_user = &*(buf.as_ptr().cast::<TOKEN_USER>());
        let mut sid_ptr: *mut u16 = std::ptr::null_mut();
        if ConvertSidToStringSidW(token_user.User.Sid, &raw mut sid_ptr) == 0 || sid_ptr.is_null() {
            return None;
        }
        let mut len = 0usize;
        while *sid_ptr.add(len) != 0 {
            len += 1;
        }
        let sid_str = String::from_utf16_lossy(std::slice::from_raw_parts(sid_ptr, len));
        let _ = LocalFree(sid_ptr.cast());
        if sid_str.is_empty() {
            None
        } else {
            Some(sid_str)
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
    // SAFETY: buf is a valid stack buffer of length len; returns character count including null terminator on success.
    let ok = unsafe { GetUserNameW(buf.as_mut_ptr(), &raw mut len) };
    if ok != 0 && len > 1 && (len as usize) <= buf.len() {
        let end = (len as usize - 1).min(buf.len());
        return String::from_utf16_lossy(&buf[..end]);
    }
    std::env::var("USERNAME").unwrap_or_default()
}

fn scoped_pipe_name(pipe_name: &str) -> String {
    if let Some(sid) = current_user_sid_string() {
        let safe_sid: String = sid
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if !safe_sid.is_empty() {
            return format!("{pipe_name}_{safe_sid}");
        }
    }
    let user_tag = os_user_name();
    let safe_user: String = user_tag
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if !safe_user.is_empty() {
        format!("{pipe_name}_{safe_user}")
    } else {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in user_tag.as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{pipe_name}_u{hash:016x}")
    }
}

pub fn notify_existing_instance(pipe_name: &str) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, OPEN_EXISTING, SECURITY_ANONYMOUS, SECURITY_SQOS_PRESENT, WriteFile,
    };
    use windows_sys::Win32::System::Pipes::WaitNamedPipeW;

    let scoped = scoped_pipe_name(pipe_name);
    let wide = crate::dialogs::os_to_wide_null(&scoped);
    // SAFETY: Connects to the existing instance's named pipe with anonymous SQOS and writes a single wakeup byte.
    unsafe {
        let _ = WaitNamedPipeW(wide.as_ptr(), 500);
        let handle = CreateFileW(
            wide.as_ptr(),
            GENERIC_WRITE,
            0,
            std::ptr::null(),
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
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

fn create_owner_only_security_descriptor() -> *mut core::ffi::c_void {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            string_security_descriptor: *const u16,
            string_sd_revision: u32,
            security_descriptor: *mut *mut core::ffi::c_void,
            security_descriptor_size: *mut u32,
        ) -> i32;
    }

    const SDDL_REVISION_1: u32 = 1;
    let sddl = crate::dialogs::os_to_wide_null("D:(A;;GA;;;OW)");
    let mut sd: *mut core::ffi::c_void = std::ptr::null_mut();
    // SAFETY: Converts a static valid SDDL string into an OS-allocated security descriptor (caller frees with LocalFree).
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &raw mut sd,
            std::ptr::null_mut(),
        )
    };
    if ok != 0 { sd } else { std::ptr::null_mut() }
}

pub fn spawn_wakeup_listener(pipe_name: &str, on_wakeup: impl Fn() + Send + 'static) {
    let pipe = pipe_name.to_owned();
    if let Err(err) = std::thread::Builder::new()
        .name("msm-wakeup-pipe".to_owned())
        .spawn(move || {
            use windows_sys::Win32::Foundation::{
                ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE, LocalFree,
            };
            use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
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
                let sd = create_owner_only_security_descriptor();
                let sa = SECURITY_ATTRIBUTES {
                    nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                    lpSecurityDescriptor: sd,
                    bInheritHandle: 0,
                };
                let sa_ptr = if sd.is_null() {
                    std::ptr::null()
                } else {
                    &raw const sa
                };
                // SAFETY: Creates a single-instance local-only named pipe rejecting remote clients with owner-only DACL.
                let handle = unsafe {
                    let h = CreateNamedPipeW(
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
                        sa_ptr,
                    );
                    if !sd.is_null() {
                        let _ = LocalFree(sd);
                    }
                    h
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
                // SAFETY: Waits for the next instance to connect to the pipe.
                let connected = unsafe {
                    ConnectNamedPipe(pipe_handle.as_raw(), std::ptr::null_mut()) != 0
                        || GetLastError() == ERROR_PIPE_CONNECTED
                };
                if connected {
                    let mut buf = [0u8; 16];
                    let mut read: u32 = 0;
                    // SAFETY: Reads the wakeup byte and disconnects; OwnedHandle closes the handle on drop.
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
        eprintln!("Failed to spawn single-instance wake pipe thread: {err}");
    }
}

pub fn restore_and_focus_window(hwnd: isize) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    if hwnd == 0 {
        return;
    }
    let raw = hwnd as HWND;
    // SAFETY: Caller supplies a valid main window HWND.
    unsafe {
        if IsIconic(raw) != 0 {
            let _ = ShowWindow(raw, SW_RESTORE);
        }
        let _ = SetForegroundWindow(raw);
    }
}
