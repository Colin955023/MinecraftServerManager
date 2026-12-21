use msm_win32::{SystemSoundKind, is_system_dark_mode, play_system_sound};

#[test]
fn disabled_system_sound_never_plays() {
    for kind in [
        SystemSoundKind::Ok,
        SystemSoundKind::Info,
        SystemSoundKind::Warning,
        SystemSoundKind::Error,
    ] {
        assert!(!play_system_sound(kind, false));
    }
}

#[test]
fn system_dark_mode_detection_succeeds_without_panic() {
    let _dark = is_system_dark_mode();
}
