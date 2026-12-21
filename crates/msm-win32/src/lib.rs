//! msm-win32：封裝 Windows 10/11 原生 API（視覺偵測、安全 Handle、Job Object、EcoQoS、防睡眠）。

pub mod clipboard;
pub mod dialogs;
pub mod fs_handle;
pub mod network;
pub mod process_safety;
pub mod single_instance;
pub mod sound;
mod version;
mod visual;
pub mod window_layout;

pub use clipboard::copy_text_to_clipboard;
pub use dialogs::{
    confirm_yes_no, encode_dialog_filters, pick_folder, pick_open_file, pick_save_file,
    show_error_message_box,
};
pub use fs_handle::{
    clear_readonly_attribute, final_path_by_handle, get_disk_free_space_bytes, is_reparse_point,
    open_file_no_reparse, replace_file_atomic, strip_extended_length_prefix,
    watch_directory_changes,
};
pub use network::{
    NetworkAdapterCandidate, NetworkInterfaceKind, VpnAdapterInfo, detect_vpn_ipv4,
    enumerate_ipv4_adapters,
};
pub use process_safety::{
    JobObject, MitigationReport, ProcessCpuTimes, ProcessMemoryStats, SleepInhibitor,
    apply_process_mitigations, query_process_memory, query_process_times,
    set_current_process_eco_qos,
};
pub use single_instance::{
    SingleInstanceGuard, notify_existing_instance, restore_and_focus_window, spawn_wakeup_listener,
};
pub use sound::{SystemSoundKind, play_system_sound};
pub use version::WindowsVersion;
pub use visual::{
    WIN10_2004_BUILD, WIN11_21H2_BUILD, WIN11_22H2_BUILD, WindowResizeEdge,
    WindowVisualCapabilities, apply_window_icon_from_resource, apply_window_visual_style,
    begin_window_drag, begin_window_resize, close_window, is_system_dark_mode, is_window_maximized,
    load_icon_rgba_from_resource, minimize_window, rgb_to_colorref, toggle_maximize_window,
};
pub use window_layout::{
    DisplayMetrics, RectPx, apply_window_bounds, center_within, enumerate_displays,
    get_window_rect_px, is_title_bar_visible, is_window_minimized, maximize_window,
    monitor_scale_for_rect, primary_display, resolve_restore_bounds, restore_or_center_main_window,
    to_pixels,
};
