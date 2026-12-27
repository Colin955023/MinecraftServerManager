use std::fs;
use std::path::PathBuf;

use msm_app::app_shell::{AppShellState, NavPage};
use msm_app::java_and_settings::{UpdateCheckStatus, evaluate_release_check};
use msm_domain::ServerDefaults;
use msm_infra::SettingsManager;

mod common;

fn make_temp_dir(label: &str) -> PathBuf {
    common::make_temp_dir("msm_java_settings", label)
}

#[test]
fn persists_update_and_backup_preferences_with_clamping() {
    let dir = make_temp_dir("prefs");
    {
        let mut shell = AppShellState::bootstrap(&dir).expect("bootstrap shell");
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
    assert!(matches!(
        res,
        UpdateCheckStatus::UpdateAvailable(ref info)
            if info.tag_name == "v3.1.0"
                && info.release_page_url == msm_infra::updater::DEFAULT_RELEASE_PAGE_URL
                && info.release_notes == "（無更新紀錄）"
    ));

    let with_notes_and_url = r#"{
        "tag_name": "v3.1.0",
        "html_url": "https://github.com/Colin955023/MinecraftServerManager/releases/tag/v3.1.0",
        "body": "\n===\n行1\n行2\n行3\n行4\n行5\n行6\n行7\n行8\n行9\n行10\n行11\n行12\n行13\n行14\n行15\n行16\n\n",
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
    let parsed_notes = evaluate_release_check("3.0.0", with_notes_and_url).expect("notes");
    match parsed_notes {
        UpdateCheckStatus::UpdateAvailable(info) => {
            assert_eq!(
                info.release_page_url,
                "https://github.com/Colin955023/MinecraftServerManager/releases/tag/v3.1.0"
            );
            assert!(!info.release_notes.contains("==="));
            assert!(info.release_notes.contains("行15"));
            assert!(!info.release_notes.contains("行16"));
            assert!(
                info.release_notes
                    .ends_with("...（完整內容請檢視發行頁面）")
            );
        }
        UpdateCheckStatus::UpToDate => panic!("expected update"),
    }

    let up_to_date = evaluate_release_check("3.1.0", newer_immutable).expect("same version");
    assert_eq!(up_to_date, UpdateCheckStatus::UpToDate);

    let mutable_release = newer_immutable.replace("\"immutable\": true", "\"immutable\": false");
    assert!(evaluate_release_check("3.0.0", &mutable_release).is_err());
}
