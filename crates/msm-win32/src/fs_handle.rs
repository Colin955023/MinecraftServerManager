//! Windows 控制代碼層級防逃逸檔案操作（防 Reparse Point / Junction 與 TOCTOU）。

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// 判斷路徑是否為 Reparse Point（符號連結／Junction）；讀取失敗一律回傳錯誤（Fail-closed）。
pub fn is_reparse_point(path: &Path) -> io::Result<bool> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
    };

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    // Safety: wide 為以 null 結尾之有效 UTF-16 路徑。
    let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        return Err(io::Error::last_os_error());
    }
    Ok((attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0)
}

/// 透過已開啟的檔案控制代碼取得最終正規化真實路徑（移除 \\?\ 並還原 \\?\UNC\）。
pub fn final_path_by_handle(file: &File) -> io::Result<PathBuf> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_NAME_NORMALIZED, GetFinalPathNameByHandleW,
    };

    let handle = file.as_raw_handle() as _;
    let mut buf = vec![0u16; 260];

    loop {
        // Safety: handle 為有效 File 控制代碼，buf 可容納 buf.len() 個 u16。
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

/// 以 FILE_FLAG_OPEN_REPARSE_POINT 開檔，並立即於同一 Handle 驗證非 Reparse Point（防 TOCTOU）。
pub fn open_file_no_reparse(path: &Path, write: bool, create: bool) -> io::Result<File> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_NORMAL,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        GetFileInformationByHandle, OPEN_ALWAYS, OPEN_EXISTING,
    };

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let access = if write {
        GENERIC_READ | GENERIC_WRITE
    } else {
        GENERIC_READ
    };
    let disposition = if create { OPEN_ALWAYS } else { OPEN_EXISTING };

    // Safety: 呼叫 Win32 CreateFileW 並立即檢查控制代碼有效性與 Reparse Point 屬性。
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
                "拒絕開啟符號連結或 Junction",
            ));
        }

        Ok(File::from_raw_handle(handle as _))
    }
}

/// 原子替換檔案：目標已存在時呼叫 ReplaceFileW，不存在時呼叫 MoveFileExW。
pub fn replace_file_atomic(target: &Path, replacement: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW,
    };

    let target_w: Vec<u16> = target
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let replacement_w: Vec<u16> = replacement
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    // Safety: 兩路徑皆為有效 UTF-16 null-terminated 字串。
    let ok = unsafe {
        if target.exists() {
            ReplaceFileW(
                target_w.as_ptr(),
                replacement_w.as_ptr(),
                std::ptr::null(),
                REPLACEFILE_IGNORE_MERGE_ERRORS,
                std::ptr::null(),
                std::ptr::null(),
            )
        } else {
            MoveFileExW(
                replacement_w.as_ptr(),
                target_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
    };

    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// 移除 Windows 擴展長度前綴（\\?\UNC\ 還原為 \\；\\?\ 直接移除）。
pub fn strip_extended_length_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        path.to_owned()
    }
}

/// 查詢指定目錄所在磁碟區的可用空間（位元組）。
pub fn get_disk_free_space_bytes(dir: &Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let wide: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_bytes_available: u64 = 0;
    // Safety: wide 為有效 UTF-16 null-terminated 路徑，free_bytes_available 為有效輸出指標。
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

/// 清除檔案或目錄的唯讀屬性（失敗時忽略，避免備份還原遭唯讀屬性阻擋）。
pub fn clear_readonly_attribute(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_READONLY, GetFileAttributesW, INVALID_FILE_ATTRIBUTES, SetFileAttributesW,
    };

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // Safety: wide 為有效 UTF-16 null-terminated 路徑。
    unsafe {
        let attrs = GetFileAttributesW(wide.as_ptr());
        if attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_READONLY) != 0 {
            let _ = SetFileAttributesW(wide.as_ptr(), attrs & !FILE_ATTRIBUTE_READONLY);
        }
    }
}

/// 監聽指定目錄下的檔案異動事件（ReadDirectoryChangesW），每次偵測到異動時呼叫 on_change。
pub fn watch_directory_changes(
    dir: PathBuf,
    stop_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    mut on_change: impl FnMut() + Send + 'static,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        use std::os::windows::ffi::OsStrExt;
        use std::sync::atomic::Ordering;
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{
            CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
            FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
            FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            OPEN_EXISTING, ReadDirectoryChangesW,
        };

        let wide: Vec<u16> = dir
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // Safety: 以 FILE_LIST_DIRECTORY + FILE_FLAG_BACKUP_SEMANTICS 開啟既有目錄句柄供 ReadDirectoryChangesW 使用。
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return;
        }

        let mut buffer = vec![0u8; 8192];
        let mut bytes_returned: u32 = 0;
        let filter = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_LAST_WRITE;
        while !stop_flag.load(Ordering::Relaxed) {
            // Safety: handle 為有效目錄句柄，buffer 容量為 8192 位元組。
            let ok = unsafe {
                ReadDirectoryChangesW(
                    handle,
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    0,
                    filter,
                    &mut bytes_returned,
                    std::ptr::null_mut(),
                    None,
                )
            };
            if ok == 0 || stop_flag.load(Ordering::Relaxed) {
                break;
            }
            if bytes_returned > 0 {
                on_change();
            }
        }
        // Safety: 結束監聽後釋放目錄句柄。
        unsafe {
            CloseHandle(handle);
        }
    })
}
