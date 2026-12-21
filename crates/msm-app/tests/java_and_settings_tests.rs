use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use msm_app::app_shell::{AppShellState, NavPage};
use msm_app::java_and_settings::{UpdateCheckStatus, evaluate_release_check};
use msm_domain::ServerDefaults;
use msm_infra::SettingsManager;

fn make_temp_dir(label: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before epoch")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("msm_java_settings_{label}_{stamp}"));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn persists_update_and_backup_preferences_with_clamping() {
    let dir = make_temp_dir("prefs");
    {
        let mut shell = AppShellState::bootstrap(dir.clone()).expect("bootstrap shell");
        assert_eq!(NavPage::from_index(NavPage::Java.as_index()), NavPage::Java);

        shell.set_auto_update_enabled(false).expect("save update");
        shell
            .set_auto_backup_before_start(true)
            .expect("save auto backup");
        let saved_low = shell.set_backup_retention_count(0).expect("clamp low");
        assert_eq!(saved_low, ServerDefaults::MIN_BACKUP_RETENTION_COUNT);
        let saved_high = shell.set_backup_retention_count(999).expect("clamp high");
        assert_eq!(saved_high, ServerDefaults::MAX_BACKUP_RETENTION_COUNT);
        let saved_mid = shell.set_backup_retention_count(15).expect("save mid");
        assert_eq!(saved_mid, 15);
    }

    let reloaded = SettingsManager::new(&dir).load().expect("reload");
    assert!(!reloaded.auto_update_enabled);
    assert!(reloaded.auto_backup_before_start);
    assert_eq!(reloaded.backup_retention_count, 15);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn evaluate_release_check_enforces_immutable_and_version_order() {
    let newer_immutable = r#"{
        "tag_name": "v3.1.0",
        "draft": false,
        "prerelease": false,
        "immutable": true,
        "assets": [
            {
                "name": "MinecraftServerManager.exe",
                "browser_download_url": "https://github.com/Colin955023/MinecraftServerManager/releases/download/v3.1.0/MinecraftServerManager.exe",
                "size": 1024
            },
            {
                "name": "MinecraftServerManager.exe.sha256",
                "browser_download_url": "https://github.com/Colin955023/MinecraftServerManager/releases/download/v3.1.0/MinecraftServerManager.exe.sha256",
                "size": 64
            }
        ]
    }"#;
    let res = evaluate_release_check("3.0.0", newer_immutable).expect("newer immutable");
    assert!(matches!(res, UpdateCheckStatus::UpdateAvailable(info) if info.tag_name == "v3.1.0"));

    let up_to_date = evaluate_release_check("3.1.0", newer_immutable).expect("same version");
    assert_eq!(up_to_date, UpdateCheckStatus::UpToDate);

    let mutable_release = newer_immutable.replace("\"immutable\": true", "\"immutable\": false");
    assert!(evaluate_release_check("3.0.0", &mutable_release).is_err());
}
