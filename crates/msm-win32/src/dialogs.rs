//! Windows 原生現代化檔案／資料夾選擇對話框（COM IFileOpenDialog / IFileSaveDialog）與錯誤訊息框。

use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW,
};
use windows_sys::core::{GUID, HRESULT};

const S_OK: HRESULT = 0;
const RPC_E_CHANGED_MODE: HRESULT = -2147417850; // 0x80010106

const FOS_OVERWRITEPROMPT: u32 = 0x0000_0002;
const FOS_PICKFOLDERS: u32 = 0x0000_0020;
const FOS_FORCEFILESYSTEM: u32 = 0x0000_0040;
const FOS_PATHMUSTEXIST: u32 = 0x0000_0800;
const FOS_FILEMUSTEXIST: u32 = 0x0000_1000;
const SIGDN_FILESYSPATH: u32 = 0x8005_8000;

const CLSID_FILE_OPEN_DIALOG: GUID = GUID::from_u128(0xDC1C5A9C_E88A_4DDE_A5A1_60F82A20AEF7);
const IID_IFILE_OPEN_DIALOG: GUID = GUID::from_u128(0xD57C7288_D4AD_4768_BE02_9D969532D960);

const CLSID_FILE_SAVE_DIALOG: GUID = GUID::from_u128(0xC0B4E2F3_BA21_4773_8DBA_335EC946EB8B);
const IID_IFILE_SAVE_DIALOG: GUID = GUID::from_u128(0x84BCCD23_5FDE_4CDB_AEA4_AF64B83D78AB);

#[repr(C)]
struct ComdlgFilterSpec {
    name: *const u16,
    spec: *const u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct IShellItemVtbl {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(this: *mut c_void) -> u32,
    bind_to_handler: usize,
    get_parent: usize,
    get_display_name: unsafe extern "system" fn(
        this: *mut c_void,
        sigdn_name: u32,
        ppsz_name: *mut *mut u16,
    ) -> HRESULT,
    get_attributes: usize,
    compare: usize,
}

/// IModalWindow -> IFileDialog -> IFileOpenDialog / IFileSaveDialog 共用前段 vtable。
#[repr(C)]
#[derive(Clone, Copy)]
struct IFileDialogVtbl {
    // IUnknown (0..2)
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(this: *mut c_void) -> u32,
    // IModalWindow (3)
    show: unsafe extern "system" fn(this: *mut c_void, hwnd_owner: HWND) -> HRESULT,
    // IFileDialog (4..26)
    set_file_types: unsafe extern "system" fn(
        this: *mut c_void,
        c_file_types: u32,
        rg_filter_spec: *const ComdlgFilterSpec,
    ) -> HRESULT,
    set_file_type_index: usize,
    get_file_type_index: usize,
    advise: usize,
    unadvise: usize,
    set_options: unsafe extern "system" fn(this: *mut c_void, fos: u32) -> HRESULT,
    get_options: unsafe extern "system" fn(this: *mut c_void, pfos: *mut u32) -> HRESULT,
    set_default_folder: usize,
    set_folder: usize,
    get_folder: usize,
    get_current_selection: usize,
    set_file_name: unsafe extern "system" fn(this: *mut c_void, psz_name: *const u16) -> HRESULT,
    get_file_name: usize,
    set_title: unsafe extern "system" fn(this: *mut c_void, psz_title: *const u16) -> HRESULT,
    set_ok_button_label: usize,
    set_file_name_label: usize,
    get_result: unsafe extern "system" fn(this: *mut c_void, ppsi: *mut *mut c_void) -> HRESULT,
    add_place: usize,
    set_default_extension:
        unsafe extern "system" fn(this: *mut c_void, psz_default_ext: *const u16) -> HRESULT,
}

#[inline]
pub(crate) fn os_to_wide_null(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    text.as_ref()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// 將 (顯示名稱, 副檔名模式) 陣列編碼為 UTF-16 null 結尾緩衝區。
pub fn encode_dialog_filters(filters: &[(&str, &str)]) -> Vec<(Vec<u16>, Vec<u16>)> {
    filters
        .iter()
        .map(|(name, spec)| (os_to_wide_null(name), os_to_wide_null(spec)))
        .collect()
}

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn init_sta() -> Option<Self> {
        // Safety: 初始化目前執行緒為 STA 以支援 IFileDialog；若已初始化為 MTA 則仍可安全略過 uninit。
        let hr = unsafe { CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32) };
        if hr == S_OK || hr == 1 {
            Some(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Some(Self {
                should_uninit: false,
            })
        } else {
            None
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            // Safety: 僅於本次成功呼叫 CoInitializeEx 時配對釋放。
            unsafe { CoUninitialize() };
        }
    }
}

unsafe fn read_shell_item_path(shell_item: *mut c_void) -> Option<PathBuf> {
    if shell_item.is_null() {
        return None;
    }
    let vtbl_ptr = shell_item.cast::<*const IShellItemVtbl>();
    if vtbl_ptr.is_null() || !vtbl_ptr.is_aligned() {
        return None;
    }
    let vtbl_ptr = unsafe { vtbl_ptr.read() };
    if vtbl_ptr.is_null() || !vtbl_ptr.is_aligned() {
        return None;
    }
    let vtbl = unsafe { vtbl_ptr.read() };
    let mut path_ptr: *mut u16 = null_mut();
    let hr = unsafe { (vtbl.get_display_name)(shell_item, SIGDN_FILESYSPATH, &mut path_ptr) };
    if hr != S_OK || path_ptr.is_null() {
        return None;
    }

    let mut len = 0usize;
    unsafe {
        while std::ptr::read_unaligned(path_ptr.add(len)) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(path_ptr, len);
        let path = String::from_utf16_lossy(slice);
        CoTaskMemFree(path_ptr.cast());
        Some(PathBuf::from(path))
    }
}

struct FileDialogRequest<'a> {
    clsid: &'a GUID,
    iid: &'a GUID,
    owner_hwnd: isize,
    title: &'a str,
    options: u32,
    filters: &'a [(&'a str, &'a str)],
    default_name: Option<&'a str>,
    default_ext: Option<&'a str>,
}

fn run_file_dialog(req: &FileDialogRequest<'_>) -> Option<PathBuf> {
    let _com = ComGuard::init_sta()?;
    let mut dialog: *mut c_void = null_mut();
    // Safety: 透過標準 CLSID / IID 建立系統內建之 IFileOpenDialog / IFileSaveDialog。
    let hr = unsafe {
        CoCreateInstance(
            req.clsid,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            req.iid,
            &mut dialog,
        )
    };
    if hr != S_OK || dialog.is_null() {
        return None;
    }

    unsafe {
        let vtbl_ptr = dialog.cast::<*const IFileDialogVtbl>();
        if vtbl_ptr.is_null() || !vtbl_ptr.is_aligned() {
            return None;
        }
        let vtbl = vtbl_ptr.read();
        if vtbl.is_null() || !vtbl.is_aligned() {
            return None;
        }
        let vtbl = vtbl.read();
        let mut current_opts: u32 = 0;
        if (vtbl.get_options)(dialog, &mut current_opts) == S_OK {
            let _ = (vtbl.set_options)(dialog, current_opts | req.options);
        }

        if !req.title.is_empty() {
            let title_w = os_to_wide_null(req.title);
            let _ = (vtbl.set_title)(dialog, title_w.as_ptr());
        }

        let encoded_filters = encode_dialog_filters(req.filters);
        let specs: Vec<ComdlgFilterSpec> = encoded_filters
            .iter()
            .map(|(name, spec)| ComdlgFilterSpec {
                name: name.as_ptr(),
                spec: spec.as_ptr(),
            })
            .collect();
        if !specs.is_empty() {
            let _ = (vtbl.set_file_types)(dialog, specs.len() as u32, specs.as_ptr());
        }

        if let Some(name) = req.default_name
            && !name.is_empty()
        {
            let name_w = os_to_wide_null(name);
            let _ = (vtbl.set_file_name)(dialog, name_w.as_ptr());
        }

        if let Some(ext) = req.default_ext
            && !ext.is_empty()
        {
            let ext_w = os_to_wide_null(ext);
            let _ = (vtbl.set_default_extension)(dialog, ext_w.as_ptr());
        }

        let show_hr = (vtbl.show)(dialog, req.owner_hwnd as HWND);
        let picked = if show_hr == S_OK {
            let mut item: *mut c_void = null_mut();
            if (vtbl.get_result)(dialog, &mut item) == S_OK && !item.is_null() {
                let path = read_shell_item_path(item);
                let item_vtbl_ptr = item.cast::<*const IShellItemVtbl>();
                if !item_vtbl_ptr.is_null() && item_vtbl_ptr.is_aligned() {
                    let item_vtbl = item_vtbl_ptr.read();
                    if !item_vtbl.is_null() && item_vtbl.is_aligned() {
                        (item_vtbl.read().release)(item);
                    }
                }
                path
            } else {
                None
            }
        } else {
            None
        };
        (vtbl.release)(dialog);
        picked
    }
}

/// 開啟原生「選擇資料夾」對話框（IFileOpenDialog + FOS_PICKFOLDERS）。
pub fn pick_folder(owner_hwnd: isize, title: &str) -> Option<PathBuf> {
    run_file_dialog(&FileDialogRequest {
        clsid: &CLSID_FILE_OPEN_DIALOG,
        iid: &IID_IFILE_OPEN_DIALOG,
        owner_hwnd,
        title,
        options: FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST,
        filters: &[],
        default_name: None,
        default_ext: None,
    })
}

/// 開啟原生「選擇檔案」對話框（IFileOpenDialog）。
pub fn pick_open_file(owner_hwnd: isize, title: &str, filters: &[(&str, &str)]) -> Option<PathBuf> {
    run_file_dialog(&FileDialogRequest {
        clsid: &CLSID_FILE_OPEN_DIALOG,
        iid: &IID_IFILE_OPEN_DIALOG,
        owner_hwnd,
        title,
        options: FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_FILEMUSTEXIST,
        filters,
        default_name: None,
        default_ext: None,
    })
}

/// 開啟原生「另存新檔」對話框（IFileSaveDialog）。
pub fn pick_save_file(
    owner_hwnd: isize,
    title: &str,
    default_name: &str,
    filters: &[(&str, &str)],
) -> Option<PathBuf> {
    let default_ext = std::path::Path::new(default_name)
        .extension()
        .and_then(|e| e.to_str());
    run_file_dialog(&FileDialogRequest {
        clsid: &CLSID_FILE_SAVE_DIALOG,
        iid: &IID_IFILE_SAVE_DIALOG,
        owner_hwnd,
        title,
        options: FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST,
        filters,
        default_name: Some(default_name),
        default_ext,
    })
}

/// 顯示原生錯誤訊息視窗（用於啟動失敗或未預期 panic 診斷通知）。
pub fn show_error_message_box(title: &str, message: &str) {
    let title_w = os_to_wide_null(title);
    let msg_w = os_to_wide_null(message);
    // Safety: 傳入 null 結尾的 UTF-16 字串指標。
    unsafe {
        let _ = MessageBoxW(
            null_mut(),
            msg_w.as_ptr(),
            title_w.as_ptr(),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}
