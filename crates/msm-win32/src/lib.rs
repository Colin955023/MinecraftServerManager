pub mod clipboard;
pub mod dialogs;
pub mod fs_handle;
pub mod network;
pub mod process_safety;
pub mod single_instance;
pub mod sound;
pub mod time_format;
mod version;
mod visual;
pub mod window_layout;

pub use clipboard::copy_text_to_clipboard;
pub use dialogs::{
    encode_dialog_filters, pick_folder, pick_open_file, pick_save_file, show_error_message_box,
};
pub use fs_handle::{
    FILE_ATTRIBUTE_REPARSE_POINT, clear_readonly_attribute, final_path_by_handle,
    get_disk_free_space_bytes, is_reparse_point, open_file_no_reparse, replace_file_atomic,
    set_hidden_attribute, strip_extended_length_prefix,
};
pub use network::{
    AdapterMedium, NetworkAdapterCandidate, NetworkInterfaceKind, enumerate_ipv4_adapters,
};
pub use process_safety::{
    JobObject, MitigationReport, ProcessCpuTimes, ProcessHandleGuard, ProcessMemoryStats,
    SleepInhibitor, apply_process_mitigations, open_process_with_times, query_process_memory,
    query_process_times, set_current_process_eco_qos,
};
pub use single_instance::{
    SingleInstanceGuard, notify_existing_instance, restore_and_focus_window, spawn_wakeup_listener,
};
pub use sound::{SystemSoundKind, play_system_sound};
pub use time_format::{
    LocalDateTime, UNIX_TO_FILETIME_SECS, format_system_time_ymd_hm, format_unix_secs_local,
    unix_secs_to_local_datetime,
};
pub use version::WindowsVersion;
pub use visual::{
    WindowResizeEdge, WindowVisualCapabilities, apply_window_icon_from_resource,
    apply_window_visual_style, begin_window_drag, begin_window_resize, close_window,
    is_system_dark_mode, is_window_maximized, load_icon_rgba_from_resource, minimize_window,
    rgb_to_colorref, toggle_maximize_window,
};
pub use window_layout::{
    DisplayMetrics, RectPx, apply_window_bounds, apply_window_placement, center_within,
    compute_initial_window_bounds, enumerate_displays, get_window_dpi_scale,
    get_window_normal_placement, get_window_rect_px, is_title_bar_visible, is_window_minimized,
    maximize_window, monitor_scale_for_rect, primary_display, resolve_restore_bounds,
    screen_to_workspace_rect, to_pixels, workspace_origin_offset, workspace_to_screen_rect,
};

pub fn detect_system_ui_language() -> &'static str {
    // SAFETY: GetUserDefaultUILanguage takes no pointers and has no preconditions.
    let lang_id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    let primary_lang = lang_id & 0x03FF;
    if primary_lang == 0x04 { "zh-TW" } else { "en" }
}
