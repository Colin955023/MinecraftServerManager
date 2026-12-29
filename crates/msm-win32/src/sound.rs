//! Windows 系統提示音效封裝（遵循使用者開關）。

/// 系統提示音效類型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemSoundKind {
    Ok,
    Info,
    Warning,
    Error,
}

/// 播放 Windows 系統提示音效；enabled 為 false 時直接略過並回傳 false。
pub fn play_system_sound(kind: SystemSoundKind, enabled: bool) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MB_ICONASTERISK, MB_ICONEXCLAMATION, MB_ICONHAND, MB_OK,
    };

    if !enabled {
        return false;
    }

    let sound_type = match kind {
        SystemSoundKind::Ok => MB_OK,
        SystemSoundKind::Info => MB_ICONASTERISK,
        SystemSoundKind::Warning => MB_ICONEXCLAMATION,
        SystemSoundKind::Error => MB_ICONHAND,
    };

    // Safety: MessageBeep 為無副作用指標之系統音效呼叫。
    unsafe { MessageBeep(sound_type) != 0 }
}
