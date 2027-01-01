use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use msm_app::app_shell::{AppShellState, ToastSeverity};
use msm_app::theme::{DEFAULT_ACCENT_HEX, ResolvedTheme};
use msm_infra::logging::AppLogger;
use msm_infra::updater::AvailableUpdateInfo;
use msm_win32::{
    SystemSoundKind, WindowVisualCapabilities, apply_window_visual_style, close_window,
    is_system_dark_mode, play_system_sound,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{ComponentHandle, Timer, TimerMode};

use crate::ui_helpers::open_directory_in_explorer;
use crate::{AppTheme, MainWindow, PendingConfirmAction};

thread_local! {
    pub(crate) static SKIP_SAVE_ON_CLOSE: Cell<bool> = const { Cell::new(false) };
    static SHUTDOWN_IN_FLIGHT_COUNT: Cell<usize> = const { Cell::new(0) };
    pub(crate) static CLOSE_CONFIRMED: Cell<bool> = const { Cell::new(false) };
    pub(crate) static WINDOW_PLACEMENT_SAVED: Cell<bool> = const { Cell::new(false) };
    pub(crate) static TOAST_TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
    static TOAST_SOUND_TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
}

pub(crate) fn show_confirm(
    window: &MainWindow,
    title: &str,
    message: &str,
    ok_text: &str,
    danger: bool,
) {
    window.set_confirm_title(title.into());
    window.set_confirm_message(message.into());
    window.set_confirm_ok_text(ok_text.into());
    window.set_confirm_secondary_text("".into());
    window.set_confirm_cancel_text(msm_app::i18n::tr_active("取消", "Cancel").into());
    window.set_confirm_danger(danger);
    window.set_confirm_visible(true);
}

pub(crate) fn show_update_available_dialog(
    window: &MainWindow,
    confirm_slot: &Rc<RefCell<Option<PendingConfirmAction>>>,
    current_ver: &str,
    info: &AvailableUpdateInfo,
) {
    let lang = msm_app::i18n::active_language();
    *confirm_slot.borrow_mut() = Some(PendingConfirmAction::PromptAppUpdate {
        release_page_url: info.release_page_url.clone(),
    });
    window.set_confirm_title(
        if lang.is_english() {
            format!("New Version Available: {}", info.tag_name)
        } else {
            format!("發現新版本 {}", info.tag_name)
        }
        .into(),
    );
    window.set_confirm_message(
        if lang.is_english() {
            format!(
                "A new version {} is available (current: v{current_ver})!\n\nRelease notes:\n{}\n\nUpdate now?",
                info.tag_name, info.release_notes
            )
        } else {
            format!(
                "發現新版本 {}（目前版本：v{current_ver}）！\n\n更新內容：\n{}\n\n是否立即更新主程式？",
                info.tag_name, info.release_notes
            )
        }
        .into(),
    );
    window.set_confirm_ok_text(lang.tr("立即更新", "Update Now").into());
    window.set_confirm_secondary_text(lang.tr("前往 Release 頁面", "Open Release Page").into());
    window.set_confirm_cancel_text(lang.tr("取消", "Cancel").into());
    window.set_confirm_danger(false);
    window.set_confirm_visible(true);
}

pub(crate) fn resolve_current_theme(shell: &AppShellState) -> ResolvedTheme {
    let prefs = &shell.settings().window_preferences;
    ResolvedTheme::resolve(
        &prefs.theme_mode,
        prefs.custom_accent_color.as_deref(),
        is_system_dark_mode(),
    )
}

pub(crate) fn apply_theme_to_ui(
    window: &MainWindow,
    resolved: &ResolvedTheme,
    caps: &WindowVisualCapabilities,
) {
    let theme = window.global::<AppTheme>();
    theme.set_dark_mode(resolved.dark_mode);
    theme.set_accent(slint::Color::from_rgb_u8(
        resolved.accent.r,
        resolved.accent.g,
        resolved.accent.b,
    ));
    theme.set_accent_hover(slint::Color::from_rgb_u8(
        resolved.accent_hover.r,
        resolved.accent_hover.g,
        resolved.accent_hover.b,
    ));

    let hex = resolved.accent.to_hex();
    window.set_theme_mode_index(resolved.mode.as_index());
    window.set_accent_hex(hex.clone().into());
    window.set_accent_input(if hex.is_empty() {
        DEFAULT_ACCENT_HEX.into()
    } else {
        hex.into()
    });
    window.invoke_sync_palette(resolved.dark_mode);

    apply_win32_window_style(window, resolved, caps);
}

pub(crate) fn apply_win32_window_style(
    window: &MainWindow,
    resolved: &ResolvedTheme,
    caps: &WindowVisualCapabilities,
) {
    if let Ok(handle) = window.window().window_handle().window_handle()
        && let RawWindowHandle::Win32(win32) = handle.as_raw()
    {
        let hwnd = win32.hwnd.get();
        apply_window_visual_style(hwnd, resolved.dark_mode, Some(resolved.caption_rgb), caps);
    }
}

pub(crate) fn is_shutdown_in_flight() -> bool {
    SHUTDOWN_IN_FLIGHT_COUNT.with(Cell::get) > 0
}

pub(crate) struct ShutdownFlightGuard {
    _not_send: std::marker::PhantomData<Rc<()>>,
}

impl ShutdownFlightGuard {
    pub(crate) fn acquire() -> Self {
        SHUTDOWN_IN_FLIGHT_COUNT.with(|c| c.set(c.get().saturating_add(1)));
        Self {
            _not_send: std::marker::PhantomData,
        }
    }
}

impl Drop for ShutdownFlightGuard {
    fn drop(&mut self) {
        SHUTDOWN_IN_FLIGHT_COUNT.with(|c| c.set(c.get().saturating_sub(1)));
    }
}

pub(crate) fn request_confirmed_close(window: &MainWindow, skip_save: bool) {
    if skip_save {
        SKIP_SAVE_ON_CLOSE.with(|f| f.set(true));
    }
    CLOSE_CONFIRMED.with(|f| f.set(true));
    if !window_hwnd(window).is_some_and(close_window) {
        let _ = window.hide();
        let _ = slint::quit_event_loop();
    }
}

pub(crate) fn window_hwnd(window: &MainWindow) -> Option<isize> {
    let win_handle = window.window().window_handle();
    let handle = win_handle.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
        _ => None,
    }
}

pub(crate) fn show_toast(window: &MainWindow, title: &str, message: &str, severity: ToastSeverity) {
    let log_line = format!("{title}: {message}");
    let sound_kind = match severity {
        ToastSeverity::Info => {
            AppLogger::info("notify", &log_line);
            SystemSoundKind::Info
        }
        ToastSeverity::Success => {
            AppLogger::info("notify", &log_line);
            SystemSoundKind::Ok
        }
        ToastSeverity::Warning => {
            AppLogger::warn("notify", &log_line);
            SystemSoundKind::Warning
        }
        ToastSeverity::Error => {
            AppLogger::error("notify", &log_line);
            SystemSoundKind::Error
        }
    };
    let sound_on = window.get_sound_enabled();
    window.set_toast_title(title.into());
    window.set_toast_message(message.into());
    window.set_toast_severity(severity.as_index());
    window.set_toast_visible(true);

    let sound_timer = Timer::default();
    sound_timer.start(TimerMode::SingleShot, Duration::ZERO, move || {
        let _ = play_system_sound(sound_kind, sound_on);
    });
    TOAST_SOUND_TIMER.with(|slot| {
        *slot.borrow_mut() = Some(sound_timer);
    });

    let weak = window.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::SingleShot, Duration::from_secs(4), move || {
        if let Some(w) = weak.upgrade() {
            w.set_toast_visible(false);
        }
    });
    TOAST_TIMER.with(|slot| {
        *slot.borrow_mut() = Some(timer);
    });
}

pub(crate) fn open_dir_with_toast(window: &MainWindow, path: &Path) {
    if let Err(msg) = open_directory_in_explorer(path) {
        show_toast(
            window,
            msm_app::i18n::tr_active("開啟資料夾失敗", "Failed to Open Folder"),
            &msg,
            ToastSeverity::Error,
        );
    }
}
