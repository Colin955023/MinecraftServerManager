use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

pub(crate) struct OwnedHandle(windows_sys::Win32::Foundation::HANDLE);

// SAFETY: Win32 kernel objects (Job Object, Named Mutex, Pipe) are safe to transfer across threads and closed on Drop.
unsafe impl Send for OwnedHandle {}
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    #[inline]
    pub(crate) const fn new(handle: windows_sys::Win32::Foundation::HANDLE) -> Self {
        Self(handle)
    }

    #[inline]
    pub(crate) const fn as_raw(&self) -> windows_sys::Win32::Foundation::HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            // SAFETY: self uniquely owns a valid kernel object handle.
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
            self.0 = std::ptr::null_mut();
        }
    }
}

pub const FILE_ATTRIBUTE_REPARSE_POINT: u32 =
    windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

pub fn is_reparse_point(path: &Path) -> io::Result<bool> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
    };

    let wide = crate::dialogs::os_to_wide_null(path);

    // SAFETY: wide is a valid null-terminated UTF-16 path.
    let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        return Err(io::Error::last_os_error());
    }
    Ok((attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0)
}

pub fn final_path_by_handle(file: &File) -> io::Result<PathBuf> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_NAME_NORMALIZED, GetFinalPathNameByHandleW,
    };

    let handle = file.as_raw_handle() as _;
    let mut buf = vec![0u16; 260];

    loop {
        // SAFETY: handle is a valid File handle and buf can hold buf.len() u16 elements.
        let len = unsafe {
            GetFinalPathNameByHandleW(
                handle,
                buf.as_mut_ptr(),
                buf.len() as u32,
                FILE_NAME_NORMALIZED,
            )
        };
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        let len_usize = len as usize;
        if len_usize < buf.len() {
            let raw = String::from_utf16_lossy(&buf[..len_usize]);
            return Ok(PathBuf::from(strip_extended_length_prefix(&raw)));
        }
        buf.resize(len_usize + 1, 0);
    }
}

pub fn open_file_no_reparse(path: &Path, write: bool, create: bool) -> io::Result<File> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_NORMAL,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        GetFileInformationByHandle, OPEN_ALWAYS, OPEN_EXISTING,
    };

    let wide = crate::dialogs::os_to_wide_null(path);
    let access = if write {
        GENERIC_READ | GENERIC_WRITE
    } else {
        GENERIC_READ
    };
    let disposition = if create { OPEN_ALWAYS } else { OPEN_EXISTING };

    // SAFETY: Calls CreateFileW and immediately validates the handle and reparse-point attribute.
    unsafe {
        let handle = CreateFileW(
            wide.as_ptr(),
            access,
            FILE_SHARE_READ,
            std::ptr::null(),
            disposition,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }

        let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
        if GetFileInformationByHandle(handle, &mut info) == 0 {
            let err = io::Error::last_os_error();
            CloseHandle(handle);
            return Err(err);
        }

        if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            CloseHandle(handle);
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Refusing to open symbolic link or junction",
            ));
        }

        Ok(File::from_raw_handle(handle as _))
    }
}

pub fn replace_file_atomic(target: &Path, replacement: &Path) -> io::Result<()> {
    replace_file_atomic_inner(target, replacement, None)
}

pub fn replace_file_atomic_with_backup(
    target: &Path,
    replacement: &Path,
    backup: &Path,
) -> io::Result<()> {
    replace_file_atomic_inner(target, replacement, Some(backup))
}

fn replace_file_atomic_inner(
    target: &Path,
    replacement: &Path,
    backup: Option<&Path>,
) -> io::Result<()> {
    use windows_sys::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, GetLastError,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW,
    };

    let target_w = crate::dialogs::os_to_wide_null(target);
    let replacement_w = crate::dialogs::os_to_wide_null(replacement);
    let backup_w = backup.map(crate::dialogs::os_to_wide_null);
    let backup_ptr = backup_w.as_ref().map_or(std::ptr::null(), Vec::as_ptr);

    // SAFETY: All path pointers are valid null-terminated UTF-16 buffers.
    unsafe {
        if ReplaceFileW(
            target_w.as_ptr(),
            replacement_w.as_ptr(),
            backup_ptr,
            REPLACEFILE_IGNORE_MERGE_ERRORS,
            std::ptr::null(),
            std::ptr::null(),
        ) != 0
        {
            return Ok(());
        }
        let err_code = GetLastError();
        if err_code != ERROR_FILE_NOT_FOUND && err_code != ERROR_PATH_NOT_FOUND {
            return Err(io::Error::from_raw_os_error(err_code as i32));
        }
        if MoveFileExW(
            replacement_w.as_ptr(),
            target_w.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

pub fn strip_extended_length_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        path.to_owned()
    }
}

pub fn get_disk_free_space_bytes(dir: &Path) -> io::Result<u64> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let wide = crate::dialogs::os_to_wide_null(dir);
    let mut free_bytes_available: u64 = 0;
    // SAFETY: wide is a valid null-terminated UTF-16 path and free_bytes_available is a valid out pointer.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_bytes_available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(free_bytes_available)
}

pub fn clear_readonly_attribute(path: &Path) {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_READONLY, GetFileAttributesW, INVALID_FILE_ATTRIBUTES, SetFileAttributesW,
    };

    let wide = crate::dialogs::os_to_wide_null(path);
    // SAFETY: wide is a valid null-terminated UTF-16 path.
    unsafe {
        let attrs = GetFileAttributesW(wide.as_ptr());
        if attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_READONLY) != 0 {
            let _ = SetFileAttributesW(wide.as_ptr(), attrs & !FILE_ATTRIBUTE_READONLY);
        }
    }
}

pub fn set_hidden_attribute(path: &Path) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_HIDDEN, GetFileAttributesW, INVALID_FILE_ATTRIBUTES, SetFileAttributesW,
    };

    let wide = crate::dialogs::os_to_wide_null(path);
    // SAFETY: wide is a valid null-terminated UTF-16 path.
    unsafe {
        let attrs = GetFileAttributesW(wide.as_ptr());
        if attrs == INVALID_FILE_ATTRIBUTES {
            return false;
        }
        if (attrs & FILE_ATTRIBUTE_HIDDEN) != 0 {
            return true;
        }
        SetFileAttributesW(wide.as_ptr(), attrs | FILE_ATTRIBUTE_HIDDEN) != 0
    }
}
