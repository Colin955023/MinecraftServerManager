#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemSoundKind {
    Ok,
    Info,
    Warning,
    Error,
}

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

    // SAFETY: MessageBeep takes no pointers and only triggers a system sound.
    unsafe { MessageBeep(sound_type) != 0 }
}
