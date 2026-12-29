use crate::WindowsVersion;

pub const WIN10_2004_BUILD: u32 = 19041;
pub const WIN11_21H2_BUILD: u32 = 22000;
pub const WIN11_22H2_BUILD: u32 = 22621;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowVisualCapabilities {
    pub build_number: u32,
    pub supports_dark_titlebar: bool,
    pub supports_rounded_corners: bool,
    pub supports_mica: bool,
}

impl WindowVisualCapabilities {
    pub const fn from_build_number(build_number: u32) -> Self {
        Self {
            build_number,
            supports_dark_titlebar: build_number >= WIN10_2004_BUILD,
            supports_rounded_corners: build_number >= WIN11_21H2_BUILD,
            supports_mica: build_number >= WIN11_22H2_BUILD,
        }
    }

    pub fn detect_current() -> Self {
        let ver = WindowsVersion::detect_current();
        Self::from_build_number(ver.build)
    }
}

pub fn is_system_dark_mode() -> bool {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows_sys::core::w;

    let subkey = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let value_name = w!("AppsUseLightTheme");

    let mut value: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    // SAFETY: All strings are static null-terminated UTF-16 literals and buffers live on the stack.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            value_name,
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast::<c_void>(),
            &raw mut size,
        )
    };
    if status == ERROR_SUCCESS {
        value == 0
    } else {
        true
    }
}

pub const fn rgb_to_colorref(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetCursorPos, GetSystemMetrics, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION,
    HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, ICON_BIG, ICON_SMALL, IMAGE_ICON,
    LR_DEFAULTCOLOR, LoadImageW, PostMessageW, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
    SendMessageW, WM_CANCELMODE, WM_LBUTTONUP, WM_NCLBUTTONDOWN, WM_SETICON,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum WindowResizeEdge {
    Left = HTLEFT as i32,
    Right = HTRIGHT as i32,
    Top = HTTOP as i32,
    TopLeft = HTTOPLEFT as i32,
    TopRight = HTTOPRIGHT as i32,
    Bottom = HTBOTTOM as i32,
    BottomLeft = HTBOTTOMLEFT as i32,
    BottomRight = HTBOTTOMRIGHT as i32,
}

impl WindowResizeEdge {
    pub const fn from_hit_code(code: i32) -> Option<Self> {
        match code {
            x if x == HTLEFT as i32 => Some(Self::Left),
            x if x == HTRIGHT as i32 => Some(Self::Right),
            x if x == HTTOP as i32 => Some(Self::Top),
            x if x == HTTOPLEFT as i32 => Some(Self::TopLeft),
            x if x == HTTOPRIGHT as i32 => Some(Self::TopRight),
            x if x == HTBOTTOM as i32 => Some(Self::Bottom),
            x if x == HTBOTTOMLEFT as i32 => Some(Self::BottomLeft),
            x if x == HTBOTTOMRIGHT as i32 => Some(Self::BottomRight),
            _ => None,
        }
    }
}

#[inline]
fn current_cursor_lparam() -> isize {
    let mut pt = POINT { x: 0, y: 0 };
    // SAFETY: pt is a valid stack POINT pointer.
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    (((pt.y as i16 as u16) as usize) << 16 | ((pt.x as i16 as u16) as usize)) as isize
}

fn dispatch_nonclient_left_drag(hwnd: isize, hit_test: u32) {
    if hwnd == 0 {
        return;
    }
    let handle: HWND = hwnd as HWND;
    let lparam = current_cursor_lparam();
    // SAFETY: Caller supplies a valid top-level HWND; delegates drag/resize to DWM after releasing capture.
    unsafe {
        let _ = ReleaseCapture();
        let _ = SendMessageW(handle, WM_NCLBUTTONDOWN, hit_test as usize, lparam);
        let _ = PostMessageW(handle, WM_LBUTTONUP, 0, 0);
        let _ = PostMessageW(handle, WM_CANCELMODE, 0, 0);
    }
}

unsafe fn set_window_icon_slot(
    handle: HWND,
    hinstance: *mut std::ffi::c_void,
    res_ptr: *const u16,
    slot: u32,
    cx_metric: i32,
    cy_metric: i32,
) {
    unsafe {
        let w = GetSystemMetrics(cx_metric);
        let h = GetSystemMetrics(cy_metric);
        let icon = LoadImageW(hinstance, res_ptr, IMAGE_ICON, w, h, LR_DEFAULTCOLOR);
        if !icon.is_null() {
            let old = SendMessageW(handle, WM_SETICON, slot as usize, icon as isize);
            if old != 0 && old != icon as isize {
                let _ = DestroyIcon(old as _);
            }
        }
    }
}

pub fn apply_window_icon_from_resource(hwnd: isize, resource_id: u16) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

    if hwnd == 0 {
        return;
    }

    // SAFETY: Loads embedded ICON resources for a valid HWND and destroys any replaced old icon.
    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        if hinstance.is_null() {
            return;
        }
        let handle: HWND = hwnd as HWND;
        let res_ptr = resource_id as usize as *const u16;
        set_window_icon_slot(
            handle,
            hinstance,
            res_ptr,
            ICON_SMALL,
            SM_CXSMICON,
            SM_CYSMICON,
        );
        set_window_icon_slot(handle, hinstance, res_ptr, ICON_BIG, SM_CXICON, SM_CYICON);
    }
}

pub fn load_icon_rgba_from_resource(resource_id: u16, size: u32) -> Option<(u32, u32, Vec<u8>)> {
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

    if size == 0 || size > 1024 {
        return None;
    }

    // SAFETY: Extracts 32-bit BGRA pixels from the embedded HICON via GDI and releases all GDI/icon handles.
    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        if hinstance.is_null() {
            return None;
        }
        let res_ptr = resource_id as usize as *const u16;
        let hicon = LoadImageW(
            hinstance,
            res_ptr,
            IMAGE_ICON,
            size as i32,
            size as i32,
            LR_DEFAULTCOLOR,
        );
        if hicon.is_null() {
            return None;
        }

        let mut info = ICONINFO {
            fIcon: 0,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: std::ptr::null_mut(),
            hbmColor: std::ptr::null_mut(),
        };
        let got_info = GetIconInfo(hicon, &mut info) != 0;
        let result = if got_info && !info.hbmColor.is_null() {
            let hdc = CreateCompatibleDC(std::ptr::null_mut());
            if !hdc.is_null() {
                let mut bi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: size as i32,
                        biHeight: -(size as i32),
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB,
                        biSizeImage: 0,
                        biXPelsPerMeter: 0,
                        biYPelsPerMeter: 0,
                        biClrUsed: 0,
                        biClrImportant: 0,
                    },
                    bmiColors: [std::mem::zeroed(); 1],
                };
                let pixel_bytes = (size as usize)
                    .checked_mul(size as usize)
                    .and_then(|n| n.checked_mul(4))?;
                let mut pixels = vec![0u8; pixel_bytes];
                let rows = GetDIBits(
                    hdc,
                    info.hbmColor,
                    0,
                    size,
                    pixels.as_mut_ptr().cast(),
                    &mut bi,
                    DIB_RGB_COLORS,
                );
                let _ = DeleteDC(hdc);
                if rows == size as i32 {
                    for px in pixels.as_chunks_mut::<4>().0 {
                        px.swap(0, 2);
                    }
                    Some((size, size, pixels))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        if !info.hbmColor.is_null() {
            let _ = DeleteObject(info.hbmColor);
        }
        if !info.hbmMask.is_null() {
            let _ = DeleteObject(info.hbmMask);
        }
        let _ = DestroyIcon(hicon);
        result
    }
}

pub fn apply_window_visual_style(
    hwnd: isize,
    dark_mode: bool,
    caption_rgb: Option<(u8, u8, u8)>,
    caps: &WindowVisualCapabilities,
) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_CAPTION_COLOR, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND, DwmSetWindowAttribute,
    };

    if hwnd == 0 {
        return;
    }

    let handle: HWND = hwnd as HWND;
    let host_caps = WindowVisualCapabilities::detect_current();

    // SAFETY: Caller supplies a valid top-level HWND; attribute values are 4-byte stack integers.
    unsafe {
        if host_caps.supports_dark_titlebar && caps.supports_dark_titlebar {
            let value: i32 = i32::from(dark_mode);
            let _ = DwmSetWindowAttribute(
                handle,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&raw const value).cast(),
                std::mem::size_of::<i32>() as u32,
            );
        }

        if host_caps.supports_rounded_corners {
            let corner: i32 = if caps.supports_rounded_corners {
                DWMWCP_ROUND
            } else {
                DWMWCP_DONOTROUND
            };
            let _ = DwmSetWindowAttribute(
                handle,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&raw const corner).cast(),
                std::mem::size_of::<i32>() as u32,
            );

            if let Some((r, g, b)) = caption_rgb {
                let colorref: u32 = rgb_to_colorref(r, g, b);
                let _ = DwmSetWindowAttribute(
                    handle,
                    DWMWA_CAPTION_COLOR as u32,
                    (&raw const colorref).cast(),
                    std::mem::size_of::<u32>() as u32,
                );
            }
        }

        if host_caps.supports_mica {
            const DWMSBT_NONE: i32 = 1;
            const DWMSBT_MAINWINDOW: i32 = 2;
            let backdrop: i32 = if caps.supports_mica {
                DWMSBT_MAINWINDOW
            } else {
                DWMSBT_NONE
            };
            let _ = DwmSetWindowAttribute(
                handle,
                DWMWA_SYSTEMBACKDROP_TYPE as u32,
                (&raw const backdrop).cast(),
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
}

pub fn begin_window_drag(hwnd: isize) {
    dispatch_nonclient_left_drag(hwnd, HTCAPTION);
}

pub fn begin_window_resize(hwnd: isize, edge: WindowResizeEdge) {
    dispatch_nonclient_left_drag(hwnd, edge as i32 as u32);
}

pub fn minimize_window(hwnd: isize) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, ShowWindow};

    if hwnd == 0 {
        return;
    }
    // SAFETY: Caller supplies a valid top-level HWND.
    unsafe {
        let _ = ShowWindow(hwnd as HWND, SW_MINIMIZE);
    }
}

pub fn is_window_maximized(hwnd: isize) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::IsZoomed;

    if hwnd == 0 {
        return false;
    }
    // SAFETY: Caller supplies a valid top-level HWND.
    unsafe { IsZoomed(hwnd as HWND) != 0 }
}

pub fn toggle_maximize_window(hwnd: isize) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_MAXIMIZE, SW_RESTORE, ShowWindow};

    if hwnd == 0 {
        return false;
    }
    let currently_max = is_window_maximized(hwnd);
    let cmd = if currently_max {
        SW_RESTORE
    } else {
        SW_MAXIMIZE
    };
    // SAFETY: Caller supplies a valid top-level HWND.
    unsafe {
        let _ = ShowWindow(hwnd as HWND, cmd);
    }
    !currently_max
}

pub fn close_window(hwnd: isize) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

    if hwnd == 0 {
        return false;
    }
    // SAFETY: Caller supplies a valid top-level HWND.
    unsafe { PostMessageW(hwnd as HWND, WM_CLOSE, 0, 0) != 0 }
}
