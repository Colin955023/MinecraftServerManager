//! Windows 10 / 11 視窗視覺能力偵測、圖示與 DWM 樣式優雅降級。

use crate::WindowsVersion;

/// Windows 10 2004（支援深色標題列屬性 20）。
pub const WIN10_2004_BUILD: u32 = 19041;
/// Windows 11 21H2（支援系統圓角外框與標題列著色）。
pub const WIN11_21H2_BUILD: u32 = 22000;
/// Windows 11 22H2（支援原生 Mica 材質）。
pub const WIN11_22H2_BUILD: u32 = 22621;

/// 視窗視覺能力旗標，集中控制 Win10 / Win11 降級策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowVisualCapabilities {
    pub build_number: u32,
    pub supports_dark_titlebar: bool,
    pub supports_rounded_corners: bool,
    pub supports_mica: bool,
}

impl WindowVisualCapabilities {
    /// 依據組建編號計算支援的視窗視覺能力。
    pub const fn from_build_number(build_number: u32) -> Self {
        Self {
            build_number,
            supports_dark_titlebar: build_number >= WIN10_2004_BUILD,
            supports_rounded_corners: build_number >= WIN11_21H2_BUILD,
            supports_mica: build_number >= WIN11_22H2_BUILD,
        }
    }

    /// 偵測目前 Windows 系統的視窗視覺能力。
    pub fn detect_current() -> Self {
        let ver = WindowsVersion::detect_current();
        Self::from_build_number(ver.build)
    }

    /// 顯示用的視覺模式標籤。
    pub const fn mode_label(&self) -> &'static str {
        if self.supports_mica {
            "Windows 11（原生 Mica + 圓角）"
        } else if self.supports_rounded_corners {
            "Windows 11（圓角 + 模擬 Mica）"
        } else if self.supports_dark_titlebar {
            "Windows 10（深色標題列 + 模擬 Mica）"
        } else {
            "標準模式"
        }
    }
}

/// 偵測目前 Windows 應用程式預設是否為深色模式（讀取 AppsUseLightTheme）。
pub fn is_system_dark_mode() -> bool {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    const SUBKEY: &[u16] = &[
        b'S' as u16,
        b'o' as u16,
        b'f' as u16,
        b't' as u16,
        b'w' as u16,
        b'a' as u16,
        b'r' as u16,
        b'e' as u16,
        b'\\' as u16,
        b'M' as u16,
        b'i' as u16,
        b'c' as u16,
        b'r' as u16,
        b'o' as u16,
        b's' as u16,
        b'o' as u16,
        b'f' as u16,
        b't' as u16,
        b'\\' as u16,
        b'W' as u16,
        b'i' as u16,
        b'n' as u16,
        b'd' as u16,
        b'o' as u16,
        b'w' as u16,
        b's' as u16,
        b'\\' as u16,
        b'C' as u16,
        b'u' as u16,
        b'r' as u16,
        b'r' as u16,
        b'e' as u16,
        b'n' as u16,
        b't' as u16,
        b'V' as u16,
        b'e' as u16,
        b'r' as u16,
        b's' as u16,
        b'i' as u16,
        b'o' as u16,
        b'n' as u16,
        b'\\' as u16,
        b'T' as u16,
        b'h' as u16,
        b'e' as u16,
        b'm' as u16,
        b'e' as u16,
        b's' as u16,
        b'\\' as u16,
        b'P' as u16,
        b'e' as u16,
        b'r' as u16,
        b's' as u16,
        b'o' as u16,
        b'n' as u16,
        b'a' as u16,
        b'l' as u16,
        b'i' as u16,
        b'z' as u16,
        b'e' as u16,
        0,
    ];
    const VALUE_NAME: &[u16] = &[
        b'A' as u16,
        b'p' as u16,
        b'p' as u16,
        b's' as u16,
        b'U' as u16,
        b's' as u16,
        b'e' as u16,
        b'L' as u16,
        b'i' as u16,
        b'g' as u16,
        b'h' as u16,
        b't' as u16,
        b'T' as u16,
        b'h' as u16,
        b'e' as u16,
        b'm' as u16,
        b'e' as u16,
        0,
    ];

    let mut value: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    // Safety: 傳入皆為 null 結尾靜態 UTF-16 字串與有效 stack DWORD 緩衝區。
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            SUBKEY.as_ptr(),
            VALUE_NAME.as_ptr(),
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

/// 將 RGB 轉為 Win32 COLORREF（0x00BBGGRR）。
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

/// 視窗八方向邊緣縮放區域（對應 Win32 HT* 命中代碼）。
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

/// 打包滑鼠螢幕座標為 WM_NCLBUTTONDOWN 所需之 lParam。
#[inline]
fn current_cursor_lparam() -> isize {
    let mut pt = POINT { x: 0, y: 0 };
    // Safety: 傳入有效的 stack POINT 指標。
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    (((pt.y as i16 as u16) as usize) << 16 | ((pt.x as i16 as u16) as usize)) as isize
}

/// 執行非客戶區左鍵拖曳或縮放，並在完成後補發放開與取消訊息避免 Slint 卡住 pointer capture。
fn dispatch_nonclient_left_drag(hwnd: isize, hit_test: u32) {
    if hwnd == 0 {
        return;
    }
    let handle: HWND = hwnd as HWND;
    let lparam = current_cursor_lparam();
    // Safety: 呼叫端傳入有效頂層視窗控制代碼，同步交由 DWM 處理拖曳／縮放後解除 Slint 指標鎖定。
    unsafe {
        let _ = ReleaseCapture();
        let _ = SendMessageW(handle, WM_NCLBUTTONDOWN, hit_test as usize, lparam);
        let _ = PostMessageW(handle, WM_LBUTTONUP, 0, 0);
        let _ = PostMessageW(handle, WM_CANCELMODE, 0, 0);
    }
}

/// 將指定槽位（ICON_SMALL / ICON_BIG）設為執行檔內嵌 ICON，並釋放被取代的舊 HICON。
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

/// 從目前 .exe 的內嵌圖示資源套用標題列小圖示與工作列大圖示，並釋放被取代的舊 HICON。
pub fn apply_window_icon_from_resource(hwnd: isize, resource_id: u16) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

    if hwnd == 0 {
        return;
    }

    // Safety: 載入目前執行檔內嵌之 ICON 資源並設給有效視窗控制代碼；若舊圖示非空則安全釋放避免洩漏。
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

/// 直接從 .exe 內嵌圖示資源解碼為 RGBA 像素緩衝（供 Slint 標題列與對話框單一來源顯示）。
pub fn load_icon_rgba_from_resource(resource_id: u16, size: u32) -> Option<(u32, u32, Vec<u8>)> {
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

    if size == 0 {
        return None;
    }

    // Safety: 透過 Win32 GDI 擷取內嵌 HICON 的 32-bit BGRA 像素，並保證釋放所有 GDI / Icon 控制代碼。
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
                        biHeight: -(size as i32), // top-down DIB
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
                let mut pixels = vec![0u8; (size * size * 4) as usize];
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
                    // BGRA -> RGBA 原地轉換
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

/// 依目標能力套用 DWM 視窗樣式（可主動切換圓角／直角與原生 Mica／停用，單項失敗安全忽略）。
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

    // Safety: 呼叫端傳入有效之頂層視窗 HWND，屬性值皆為 stack 上的 4-byte 整數。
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

/// 啟動原生視窗拖曳（支援 Windows Aero Snap 與螢幕貼邊，並自動解除指標抓取）。
pub fn begin_window_drag(hwnd: isize) {
    dispatch_nonclient_left_drag(hwnd, HTCAPTION);
}

/// 啟動原生視窗八方向邊緣縮放（並自動解除指標抓取）。
pub fn begin_window_resize(hwnd: isize, edge: WindowResizeEdge) {
    dispatch_nonclient_left_drag(hwnd, edge as i32 as u32);
}

/// 最小化指定視窗。
pub fn minimize_window(hwnd: isize) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, ShowWindow};

    if hwnd == 0 {
        return;
    }
    // Safety: 呼叫端傳入有效頂層視窗控制代碼。
    unsafe {
        let _ = ShowWindow(hwnd as HWND, SW_MINIMIZE);
    }
}

/// 查詢視窗目前是否為最大化狀態。
pub fn is_window_maximized(hwnd: isize) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::IsZoomed;

    if hwnd == 0 {
        return false;
    }
    // Safety: 呼叫端傳入有效頂層視窗控制代碼。
    unsafe { IsZoomed(hwnd as HWND) != 0 }
}

/// 切換視窗最大化／還原狀態，回傳切換後是否為最大化。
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
    // Safety: 呼叫端傳入有效頂層視窗控制代碼。
    unsafe {
        let _ = ShowWindow(hwnd as HWND, cmd);
    }
    !currently_max
}

/// 傳送 WM_CLOSE 請求視窗正常關閉；回傳是否成功排入訊息佇列。
pub fn close_window(hwnd: isize) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

    if hwnd == 0 {
        return false;
    }
    // Safety: 呼叫端傳入有效頂層視窗控制代碼。
    unsafe { PostMessageW(hwnd as HWND, WM_CLOSE, 0, 0) != 0 }
}
