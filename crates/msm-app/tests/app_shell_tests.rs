use std::fs;
use std::path::PathBuf;

use msm_app::app_shell::{AppShellState, NavPage};
use msm_app::theme::ThemeMode;
use msm_infra::SettingsManager;

mod common;

fn make_temp_dir(label: &str) -> PathBuf {
    common::make_temp_dir("msm_app_shell", label)
}

#[test]
fn bootstrap_and_persist_visual_preferences() {
    let dir = make_temp_dir("persist");
    {
        let mut shell = AppShellState::bootstrap(&dir).expect("bootstrap shell");
        assert_eq!(shell.active_page(), NavPage::Create);
        assert!(shell.needs_initial_setup());
        assert_eq!(shell.server_count(), 0);
        assert_eq!(shell.running_count(), 0);
        assert!(shell.sound_effects_enabled());

        let chosen_root = dir.join("custom_root");
        let expected_root = chosen_root.join("servers");
        shell
            .complete_initial_setup(&chosen_root)
            .expect("complete initial setup");
        assert!(!shell.needs_initial_setup());
        assert_eq!(shell.servers_root_path(), expected_root);

        shell
            .set_main_window_settings(1280, 760, 120, 80, true)
            .expect("save window placement");

        shell.set_theme_mode(ThemeMode::Light).expect("save theme");
        let saved_accent = shell
            .set_accent_color(Some("#107c41"))
            .expect("save accent");
        assert_eq!(saved_accent.as_deref(), Some("#107C41"));
        shell.set_sound_effects(false).expect("save sound");

        assert!(shell.set_accent_color(Some("bad-color")).is_err());
    }

    let reloaded = SettingsManager::new(&dir).load().expect("reload settings");
    assert_eq!(reloaded.window_preferences.theme_mode, "light");
    assert!(!reloaded.servers_root.trim().is_empty());
    assert_eq!(
        reloaded.window_preferences.custom_accent_color.as_deref(),
        Some("#107C41")
    );
    assert_eq!(reloaded.sound_effects_enabled, Some(false));
    let mw = reloaded.window_preferences.main_window;
    assert_eq!(
        (mw.width, mw.height, mw.x, mw.y, mw.maximized),
        (1280, 760, Some(120), Some(80), true)
    );

    let _ = fs::remove_dir_all(&dir);
}
