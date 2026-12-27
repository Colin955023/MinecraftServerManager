use std::fs;
use std::path::PathBuf;

use msm_app::app_shell::{
    AppShellState, CloseRequestDecision, NavPage, cleanup_trial_dirs, decide_close_request,
};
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

#[test]
fn decide_close_request_prioritizes_confirmed_close_over_trial_and_guards() {
    assert_eq!(
        decide_close_request(true, true, true, true, true),
        CloseRequestDecision::AllowClose
    );
    assert_eq!(
        decide_close_request(true, false, false, true, false),
        CloseRequestDecision::AllowClose
    );
    assert_eq!(
        decide_close_request(false, true, true, true, true),
        CloseRequestDecision::BlockShutdownInFlight
    );
    assert_eq!(
        decide_close_request(false, false, true, true, true),
        CloseRequestDecision::BlockInitVerification
    );
    assert_eq!(
        decide_close_request(false, false, false, true, true),
        CloseRequestDecision::PromptTrialClose
    );
    assert_eq!(
        decide_close_request(false, false, false, true, false),
        CloseRequestDecision::PromptTrialClose
    );
    assert_eq!(
        decide_close_request(false, false, false, false, true),
        CloseRequestDecision::PromptRunningServers
    );
    assert_eq!(
        decide_close_request(false, false, false, false, false),
        CloseRequestDecision::AllowClose
    );
}

#[test]
fn trial_cleanup_removes_dirs_while_confirmed_close_breaks_reprompt_loop() {
    let orig_dir = make_temp_dir("trial_orig");
    let mut shell = AppShellState::bootstrap(&orig_dir).expect("bootstrap shell");
    let servers_root = shell.enter_trial_mode().expect("enter trial mode");
    let (trial_dir, official_dir) = shell.trial_cleanup_targets();
    let trial_path = trial_dir.clone().expect("trial dir must be recorded");
    assert!(shell.is_trial_mode());
    assert!(servers_root.exists());
    assert_eq!(official_dir.as_deref(), Some(orig_dir.as_path()));

    // 未確認關閉前，試用模式仍須跳出結束確認對話框。
    assert_eq!(
        decide_close_request(false, false, false, shell.is_trial_mode(), false),
        CloseRequestDecision::PromptTrialClose
    );

    cleanup_trial_dirs(trial_dir.as_deref(), official_dir.as_deref());
    assert!(!trial_path.exists());
    assert!(!orig_dir.exists());

    // cleanup_trial_dirs 不清除 shell.trial_dir；確認關閉後必須以 close_confirmed 放行 WM_CLOSE。
    assert!(shell.is_trial_mode());
    assert_eq!(
        decide_close_request(false, false, false, shell.is_trial_mode(), false),
        CloseRequestDecision::PromptTrialClose
    );
    assert_eq!(
        decide_close_request(true, false, false, shell.is_trial_mode(), false),
        CloseRequestDecision::AllowClose
    );

    // 避免任何殘留目錄
    let _ = fs::remove_dir_all(&trial_path);
    let _ = fs::remove_dir_all(&orig_dir);
}
