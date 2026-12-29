use msm_win32::{WindowVisualCapabilities, WindowsVersion, close_window, rgb_to_colorref};

#[test]
fn rgb_to_colorref_packs_bgr_order() {
    assert_eq!(rgb_to_colorref(0x18, 0x1a, 0x20), 0x0020_1a18);
    assert_eq!(rgb_to_colorref(0xf3, 0xf5, 0xf9), 0x00f9_f5f3);
}

#[test]
fn win10_2004_supports_dark_titlebar_only() {
    let caps = WindowVisualCapabilities::from_build_number(19041);
    assert!(caps.supports_dark_titlebar);
    assert!(!caps.supports_rounded_corners);
    assert!(!caps.supports_mica);
}

#[test]
fn win10_22h2_uses_simulated_mica_fallback() {
    let caps = WindowVisualCapabilities::from_build_number(19045);
    assert!(caps.supports_dark_titlebar);
    assert!(!caps.supports_rounded_corners);
    assert!(!caps.supports_mica);
}

#[test]
fn win11_21h2_supports_rounded_corners_without_mica() {
    let caps = WindowVisualCapabilities::from_build_number(22000);
    assert!(caps.supports_dark_titlebar);
    assert!(caps.supports_rounded_corners);
    assert!(!caps.supports_mica);
}

#[test]
fn win11_22h2_supports_all_visual_features() {
    let caps = WindowVisualCapabilities::from_build_number(22621);
    assert!(caps.supports_dark_titlebar);
    assert!(caps.supports_rounded_corners);
    assert!(caps.supports_mica);
}

#[test]
fn older_windows_disables_modern_dwm_flags() {
    let caps = WindowVisualCapabilities::from_build_number(17763);
    assert!(!caps.supports_dark_titlebar);
    assert!(!caps.supports_rounded_corners);
    assert!(!caps.supports_mica);
}

#[test]
fn detect_current_returns_supported_windows_build() {
    let ver = WindowsVersion::detect_current();
    assert!(ver.build >= 19041, "偵測到的組建編號異常：{ver:?}");
    let caps = WindowVisualCapabilities::detect_current();
    assert_eq!(caps.build_number, ver.build);
    assert!(caps.supports_dark_titlebar);
}

#[test]
fn close_window_returns_false_for_null_hwnd() {
    assert!(!close_window(0));
}
