//! 視窗版面純幾何計算與 Windows 螢幕列舉、置中夾限與位置還原。

/// 實體像素矩形（左上角座標與寬高）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RectPx {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// 單一螢幕的外框、工作區（扣除工作列）與 DPI 縮放比例。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayMetrics {
    pub outer_bounds: RectPx,
    pub work_area: RectPx,
    pub scale: f64,
}

const MIN_VISIBLE_TITLE_BAR_WIDTH_DIP: f64 = 120.0;
const TITLE_BAR_HEIGHT_DIP: f64 = 40.0;
const DEFAULT_DPI: f64 = 96.0;

/// 將邏輯尺寸（DIP）換算為實體像素（四捨五入）。
pub fn to_pixels(dip: f64, scale: f64) -> i32 {
    let safe_scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (dip * safe_scale).round() as i32
}

/// 判斷視窗標題列是否有足夠區域位於螢幕工作區內，避免視窗拖到螢幕外無法拖回。
pub fn is_title_bar_visible(window: RectPx, work_area: RectPx, scale: f64) -> bool {
    let left = window.x.max(work_area.x);
    let right = (window.x + window.width).min(work_area.x + work_area.width);
    let top = window.y.max(work_area.y - 8);
    let bottom =
        (window.y + to_pixels(TITLE_BAR_HEIGHT_DIP, scale)).min(work_area.y + work_area.height);
    right - left >= to_pixels(MIN_VISIBLE_TITLE_BAR_WIDTH_DIP, scale)
        && bottom > top
        && window.y >= work_area.y - 8
}

/// 依儲存的實體座標與邏輯尺寸，以標題列中心找出所屬螢幕並換算還原範圍；
/// 會將寬高夾限在該螢幕工作區內，標題列不可見或找不到螢幕時回傳 None。
pub fn resolve_restore_bounds(
    displays: &[DisplayMetrics],
    x: i32,
    y: i32,
    width_dip: i32,
    height_dip: i32,
) -> Option<(RectPx, f64)> {
    for display in displays {
        let raw_width = to_pixels(width_dip as f64, display.scale);
        let raw_height = to_pixels(height_dip as f64, display.scale);
        let width = raw_width.clamp(1, display.work_area.width.max(1));
        let height = raw_height.clamp(1, display.work_area.height.max(1));

        let title_center_x = x + (width / 2);
        let title_center_y = y + to_pixels(TITLE_BAR_HEIGHT_DIP / 2.0, display.scale);
        let outer = display.outer_bounds;
        if title_center_x < outer.x
            || title_center_x >= outer.x + outer.width
            || title_center_y < outer.y
            || title_center_y >= outer.y + outer.height
        {
            continue;
        }

        let max_x =
            (display.work_area.x + display.work_area.width - width).max(display.work_area.x);
        let max_y =
            (display.work_area.y + display.work_area.height - height).max(display.work_area.y);
        let candidate = RectPx {
            x,
            y,
            width,
            height,
        };
        if !is_title_bar_visible(candidate, display.work_area, display.scale) {
            return None;
        }
        let clamped = RectPx {
            x: x.clamp(display.work_area.x, max_x),
            y: y.clamp(display.work_area.y, max_y),
            width,
            height,
        };
        return Some((clamped, display.scale));
    }
    None
}

/// 計算將指定尺寸置中於參考矩形的座標，並夾限於螢幕工作區內。
pub fn center_within(reference: RectPx, work_area: RectPx, width: i32, height: i32) -> (i32, i32) {
    let x = reference.x + ((reference.width - width) / 2);
    let y = reference.y + ((reference.height - height) / 2);
    let max_x = work_area.x.max(work_area.x + work_area.width - width);
    let max_y = work_area.y.max(work_area.y + work_area.height - height);
    (x.clamp(work_area.x, max_x), y.clamp(work_area.y, max_y))
}

/// 計算螢幕座標與 `WINDOWPLACEMENT` workspace 座標間的偏移量（`rcWork.origin - rcMonitor.origin`）。
pub const fn workspace_origin_offset(display: DisplayMetrics) -> (i32, i32) {
    (
        display.work_area.x - display.outer_bounds.x,
        display.work_area.y - display.outer_bounds.y,
    )
}

/// 將螢幕座標矩形轉為 `WINDOWPLACEMENT` workspace 座標矩形。
pub const fn screen_to_workspace_rect(screen: RectPx, offset: (i32, i32)) -> RectPx {
    RectPx {
        x: screen.x - offset.0,
        y: screen.y - offset.1,
        width: screen.width,
        height: screen.height,
    }
}

/// 將 `WINDOWPLACEMENT` workspace 座標矩形轉回螢幕座標矩形。
pub const fn workspace_to_screen_rect(ws: RectPx, offset: (i32, i32)) -> RectPx {
    RectPx {
        x: ws.x + offset.0,
        y: ws.y + offset.1,
        width: ws.width,
        height: ws.height,
    }
}

/// 依儲存值與目前螢幕配置計算主視窗初始目標螢幕矩形（實體像素）、DPI 縮放與是否沿用儲存座標。
pub fn compute_initial_window_bounds(
    displays: &[DisplayMetrics],
    primary: DisplayMetrics,
    saved_x: Option<i32>,
    saved_y: Option<i32>,
    width_dip: i32,
    height_dip: i32,
) -> (RectPx, f64, bool) {
    let safe_w_dip = if width_dip > 0 { width_dip } else { 1350 };
    let safe_h_dip = if height_dip > 0 { height_dip } else { 820 };

    if let (Some(x), Some(y)) = (saved_x, saved_y)
        && let Some((bounds, scale)) =
            resolve_restore_bounds(displays, x, y, safe_w_dip, safe_h_dip)
    {
        return (bounds, scale, true);
    }

    let width =
        to_pixels(safe_w_dip as f64, primary.scale).clamp(1, primary.work_area.width.max(1));
    let height =
        to_pixels(safe_h_dip as f64, primary.scale).clamp(1, primary.work_area.height.max(1));
    let (x, y) = center_within(primary.work_area, primary.work_area, width, height);
    (
        RectPx {
            x,
            y,
            width,
            height,
        },
        primary.scale,
        false,
    )
}

mod win32_impl {
    use super::{
        DEFAULT_DPI, DisplayMetrics, RectPx, screen_to_workspace_rect, workspace_origin_offset,
        workspace_to_screen_rect,
    };
    use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
        MonitorFromPoint, MonitorFromRect, MonitorFromWindow,
    };
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowPlacement, GetWindowRect, IsIconic, SW_MAXIMIZE, SW_SHOWMAXIMIZED, SW_SHOWNORMAL,
        SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPlacement, SetWindowPos, ShowWindow,
        WINDOWPLACEMENT,
    };
    use windows_sys::core::BOOL;

    fn rect_to_px(r: RECT) -> RectPx {
        RectPx {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
        }
    }

    fn dpi_scale_for_monitor(monitor: HMONITOR) -> f64 {
        let mut dpi_x: u32 = 0;
        let mut dpi_y: u32 = 0;
        // Safety: 有效 stack out 指標與 HMONITOR。
        let hr =
            unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut dpi_x, &raw mut dpi_y) };
        if hr == 0 && dpi_x > 0 {
            dpi_x as f64 / DEFAULT_DPI
        } else {
            1.0
        }
    }

    fn monitor_metrics(monitor: HMONITOR) -> Option<DisplayMetrics> {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            rcMonitor: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            rcWork: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            dwFlags: 0,
        };
        // Safety: cbSize 已初始化且 info 指標有效。
        if unsafe { GetMonitorInfoW(monitor, &raw mut info) } == 0 {
            return None;
        }
        Some(DisplayMetrics {
            outer_bounds: rect_to_px(info.rcMonitor),
            work_area: rect_to_px(info.rcWork),
            scale: dpi_scale_for_monitor(monitor),
        })
    }

    unsafe extern "system" fn enum_monitor_cb(
        monitor: HMONITOR,
        _hdc: HDC,
        _clip: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let displays = unsafe { &mut *(data as *mut Vec<DisplayMetrics>) };
        if let Some(m) = monitor_metrics(monitor) {
            displays.push(m);
        }
        1
    }

    /// 列舉目前系統所有螢幕的外框、工作區與 DPI 縮放比例。
    pub fn enumerate_displays() -> Vec<DisplayMetrics> {
        let mut displays: Vec<DisplayMetrics> = Vec::new();
        let data = (&raw mut displays) as LPARAM;
        // Safety: displays 活到 EnumDisplayMonitors 返回為止，回呼只會借用它 push。
        unsafe {
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(enum_monitor_cb),
                data,
            );
        }
        displays
    }

    /// 取得主螢幕的工作區與縮放比例；查詢失敗時回傳安全預設值。
    pub fn primary_display() -> DisplayMetrics {
        let pt = POINT { x: 0, y: 0 };
        let monitor = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY) };
        monitor_metrics(monitor).unwrap_or(DisplayMetrics {
            outer_bounds: RectPx {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            work_area: RectPx {
                x: 0,
                y: 0,
                width: 1920,
                height: 1040,
            },
            scale: 1.0,
        })
    }

    /// 依矩形取得最接近螢幕的 DPI 縮放比例。
    pub fn monitor_scale_for_rect(rect: RectPx) -> f64 {
        let win_rect = RECT {
            left: rect.x,
            top: rect.y,
            right: rect.x + rect.width,
            bottom: rect.y + rect.height,
        };
        let monitor = unsafe { MonitorFromRect(&raw const win_rect, MONITOR_DEFAULTTOPRIMARY) };
        dpi_scale_for_monitor(monitor)
    }

    /// 取得視窗所屬螢幕的有效 DPI 縮放比例（優先 `GetDpiForWindow`，失敗時回傳 `None`）。
    pub fn get_window_dpi_scale(hwnd: isize) -> Option<f64> {
        if hwnd == 0 {
            return None;
        }
        // Safety: 傳入有效 HWND。
        let dpi = unsafe { GetDpiForWindow(hwnd as HWND) };
        if dpi > 0 {
            Some(dpi as f64 / DEFAULT_DPI)
        } else {
            None
        }
    }

    fn monitor_offset_for_rect(rect: RectPx) -> (i32, i32) {
        let win_rect = RECT {
            left: rect.x,
            top: rect.y,
            right: rect.x + rect.width,
            bottom: rect.y + rect.height,
        };
        let monitor = unsafe { MonitorFromRect(&raw const win_rect, MONITOR_DEFAULTTOPRIMARY) };
        monitor_metrics(monitor)
            .map(workspace_origin_offset)
            .unwrap_or((0, 0))
    }

    fn monitor_offset_for_hwnd(hwnd: isize) -> (i32, i32) {
        let monitor = unsafe { MonitorFromWindow(hwnd as HWND, MONITOR_DEFAULTTOPRIMARY) };
        monitor_metrics(monitor)
            .map(workspace_origin_offset)
            .unwrap_or((0, 0))
    }

    /// 透過 Win32 `GetWindowPlacement` 取得視窗的權威還原矩形（已轉為螢幕座標）與是否最大化。
    pub fn get_window_normal_placement(hwnd: isize) -> Option<(RectPx, bool)> {
        if hwnd == 0 {
            return None;
        }
        let mut wp: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
        wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
        if unsafe { GetWindowPlacement(hwnd as HWND, &raw mut wp) } == 0 {
            return None;
        }
        let is_max = wp.showCmd == SW_SHOWMAXIMIZED as u32;
        let offset = monitor_offset_for_hwnd(hwnd);
        let screen_rect = workspace_to_screen_rect(rect_to_px(wp.rcNormalPosition), offset);
        Some((screen_rect, is_max))
    }

    /// 以 `SetWindowPlacement` 成對設定視窗還原矩形（自動轉為 workspace 座標）與顯示狀態。
    pub fn apply_window_placement(hwnd: isize, screen_bounds: RectPx, maximized: bool) -> bool {
        if hwnd == 0 {
            return false;
        }
        let offset = monitor_offset_for_rect(screen_bounds);
        let ws = screen_to_workspace_rect(screen_bounds, offset);
        let wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            flags: 0,
            showCmd: if maximized {
                SW_SHOWMAXIMIZED as u32
            } else {
                SW_SHOWNORMAL as u32
            },
            ptMinPosition: POINT { x: -1, y: -1 },
            ptMaxPosition: POINT { x: -1, y: -1 },
            rcNormalPosition: RECT {
                left: ws.x,
                top: ws.y,
                right: ws.x + ws.width.max(1),
                bottom: ws.y + ws.height.max(1),
            },
        };
        // Safety: length 已正確設定，傳入 stack 上的 WINDOWPLACEMENT 指標。
        unsafe { SetWindowPlacement(hwnd as HWND, &raw const wp) != 0 }
    }

    /// 讀取視窗目前實體像素矩形。
    pub fn get_window_rect_px(hwnd: isize) -> Option<RectPx> {
        if hwnd == 0 {
            return None;
        }
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if unsafe { GetWindowRect(hwnd as HWND, &raw mut rect) } == 0 {
            return None;
        }
        Some(rect_to_px(rect))
    }

    /// 判斷視窗目前是否為最小化狀態。
    pub fn is_window_minimized(hwnd: isize) -> bool {
        hwnd != 0 && unsafe { IsIconic(hwnd as HWND) } != 0
    }

    /// 將視窗移動並調整至指定實體像素矩形（不改變 Z 序與焦點）。
    pub fn apply_window_bounds(hwnd: isize, bounds: RectPx) {
        if hwnd == 0 {
            return;
        }
        unsafe {
            SetWindowPos(
                hwnd as HWND,
                std::ptr::null_mut(),
                bounds.x,
                bounds.y,
                bounds.width.max(1),
                bounds.height.max(1),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    /// 最大化視窗。
    pub fn maximize_window(hwnd: isize) {
        if hwnd != 0 {
            unsafe {
                ShowWindow(hwnd as HWND, SW_MAXIMIZE);
            }
        }
    }
}

pub use win32_impl::{
    apply_window_bounds, apply_window_placement, enumerate_displays, get_window_dpi_scale,
    get_window_normal_placement, get_window_rect_px, is_window_minimized, maximize_window,
    monitor_scale_for_rect, primary_display,
};
