use msm_app::theme::{DEFAULT_ACCENT_HEX, ResolvedTheme, RgbColor, ThemeMode};
use msm_win32::{WIN10_2004_BUILD, WIN11_22H2_BUILD, WindowVisualCapabilities};

#[test]
fn theme_mode_roundtrip_and_fallback() {
    assert_eq!(ThemeMode::from_setting("dark"), ThemeMode::Dark);
    assert_eq!(ThemeMode::from_setting("LIGHT"), ThemeMode::Light);
    assert_eq!(ThemeMode::from_setting("system"), ThemeMode::System);
    assert_eq!(ThemeMode::from_setting("unknown"), ThemeMode::System);

    assert_eq!(ThemeMode::System.as_setting_str(), "system");
    assert_eq!(ThemeMode::Dark.as_setting_str(), "dark");
    assert_eq!(ThemeMode::Light.as_setting_str(), "light");
    assert!(ThemeMode::System.resolves_to_dark(true));
    assert!(!ThemeMode::System.resolves_to_dark(false));
    assert!(ThemeMode::Dark.resolves_to_dark(false));
    assert!(!ThemeMode::Light.resolves_to_dark(true));
}

#[test]
fn rgb_hex_parsing_and_normalization() {
    assert_eq!(
        RgbColor::parse_hex("#107c41"),
        Some(RgbColor::new(0x10, 0x7C, 0x41))
    );
    assert_eq!(
        RgbColor::parse_hex("0078d4"),
        Some(RgbColor::new(0x00, 0x78, 0xD4))
    );
    assert_eq!(RgbColor::parse_hex("#123"), None);
    assert_eq!(RgbColor::parse_hex("#ZZZZZZ"), None);
    assert_eq!(RgbColor::new(0x10, 0x7C, 0x41).to_hex(), "#107C41");
}

#[test]
fn resolved_theme_handles_win10_win11_and_invalid_accent() {
    let win11 = WindowVisualCapabilities::from_build_number(WIN11_22H2_BUILD + 100);
    let resolved_11 = ResolvedTheme::resolve("dark", Some("invalid"), false, &win11);
    assert!(resolved_11.dark_mode);
    assert_eq!(resolved_11.accent.to_hex(), DEFAULT_ACCENT_HEX);
    assert_eq!(resolved_11.caption_rgb, (0x19, 0x19, 0x19));

    let win10 = WindowVisualCapabilities::from_build_number(WIN10_2004_BUILD);
    let resolved_10 = ResolvedTheme::resolve("light", Some("#6B4EFF"), true, &win10);
    assert!(!resolved_10.dark_mode);
    assert_eq!(resolved_10.accent.to_hex(), "#6B4EFF");
    assert_eq!(resolved_10.caption_rgb, (0xEA, 0xEA, 0xEA));

    let resolved_10_dark = ResolvedTheme::resolve("dark", None, false, &win10);
    assert_eq!(resolved_10_dark.caption_rgb, resolved_11.caption_rgb);
}
