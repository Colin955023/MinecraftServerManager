use msm_app::app_shell::{AppShellState, NavPage};
use msm_app::java_and_settings::{UpdateCheckStatus, evaluate_release_check_in_dir};
use msm_domain::ServerDefaults;
use msm_infra::SettingsManager;

mod common;

#[test]
fn persists_update_and_backup_preferences_with_clamping() {
    let temp = common::TempTestDir::new("msm_java_settings", "prefs");
    let dir = temp.path().to_path_buf();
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
}

#[test]
fn evaluate_release_check_enforces_immutable_and_version_order() {
    let zh_dir = common::TempTestDir::new("msm_java_settings", "release_zh");
    let mut zh_settings = SettingsManager::new(zh_dir.path()).load().expect("load zh");
    zh_settings.language = "zh-TW".to_owned();
    SettingsManager::new(zh_dir.path())
        .save(&zh_settings)
        .expect("save zh");

    let en_dir = common::TempTestDir::new("msm_java_settings", "release_en");
    let mut en_settings = SettingsManager::new(en_dir.path()).load().expect("load en");
    en_settings.language = "en".to_owned();
    SettingsManager::new(en_dir.path())
        .save(&en_settings)
        .expect("save en");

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
    let res_zh = evaluate_release_check_in_dir("3.0.0", newer_immutable, Some(zh_dir.path()))
        .expect("newer immutable zh");
    assert!(matches!(
        res_zh,
        UpdateCheckStatus::UpdateAvailable(ref info)
            if info.tag_name == "v3.1.0"
                && info.release_page_url == msm_infra::updater::DEFAULT_RELEASE_PAGE_URL
                && info.release_notes == "（無更新紀錄）"
    ));

    let res_en = evaluate_release_check_in_dir("3.0.0", newer_immutable, Some(en_dir.path()))
        .expect("newer immutable en");
    assert!(matches!(
        res_en,
        UpdateCheckStatus::UpdateAvailable(ref info)
            if info.tag_name == "v3.1.0"
                && info.release_page_url == msm_infra::updater::DEFAULT_RELEASE_PAGE_URL
                && info.release_notes == "(No release notes)"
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
    let parsed_notes =
        evaluate_release_check_in_dir("3.0.0", with_notes_and_url, Some(zh_dir.path()))
            .expect("notes zh");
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

    let parsed_notes_en =
        evaluate_release_check_in_dir("3.0.0", with_notes_and_url, Some(en_dir.path()))
            .expect("notes en");
    match parsed_notes_en {
        UpdateCheckStatus::UpdateAvailable(info) => {
            assert!(
                info.release_notes
                    .ends_with("... (See the release page for full details)")
            );
        }
        UpdateCheckStatus::UpToDate => panic!("expected update"),
    }

    let up_to_date =
        evaluate_release_check_in_dir("3.1.0", newer_immutable, None).expect("same version");
    assert_eq!(up_to_date, UpdateCheckStatus::UpToDate);

    let mutable_release = newer_immutable.replace("\"immutable\": true", "\"immutable\": false");
    assert!(evaluate_release_check_in_dir("3.0.0", &mutable_release, None).is_err());
}

#[test]
fn ui_language_mapping_and_channel_filter_work() {
    use msm_app::i18n::UiLanguage;
    use msm_infra::mods::ModrinthVersionInfo;

    assert_eq!(UiLanguage::from_setting("zh-TW"), UiLanguage::ZhTw);
    assert_eq!(UiLanguage::from_setting("zh-HK"), UiLanguage::ZhTw);
    assert_eq!(UiLanguage::from_setting("zh-CN"), UiLanguage::ZhTw);
    assert_eq!(UiLanguage::from_setting("en"), UiLanguage::En);
    assert_eq!(UiLanguage::from_setting("en-US"), UiLanguage::En);
    assert_eq!(UiLanguage::from_setting("en-GB"), UiLanguage::En);
    assert_eq!(UiLanguage::setting_to_index("system"), 0);
    assert_eq!(UiLanguage::setting_to_index("zh-TW"), 1);
    assert_eq!(UiLanguage::setting_to_index("zh-HK"), 1);
    assert_eq!(UiLanguage::setting_to_index("en"), 2);
    assert_eq!(UiLanguage::setting_to_index("en-US"), 2);
    assert_eq!(UiLanguage::from_index(1), "zh-TW");
    assert_eq!(UiLanguage::from_index(2), "en");
    assert_eq!(UiLanguage::from_index(0), "system");
    assert_eq!(UiLanguage::ZhTw.tr("繁中", "EN"), "繁中");
    assert_eq!(UiLanguage::En.tr("繁中", "EN"), "EN");
    assert_eq!(
        UiLanguage::ZhTw.plural(1, "個模組", "mod", "mods"),
        "1 個模組"
    );
    assert_eq!(UiLanguage::En.plural(0, "個模組", "mod", "mods"), "0 mods");
    assert_eq!(UiLanguage::En.plural(1, "個模組", "mod", "mods"), "1 mod");
    assert_eq!(UiLanguage::En.plural(3, "個模組", "mod", "mods"), "3 mods");
    assert_eq!(UiLanguage::ZhTw.list_sep(), "、");
    assert_eq!(UiLanguage::En.list_sep(), ", ");

    let mk = |vt: &str| ModrinthVersionInfo {
        id: "id".to_owned(),
        project_id: "proj".to_owned(),
        version_number: "1.0.0".to_owned(),
        name: "v1".to_owned(),
        version_type: vt.to_owned(),
        game_versions: vec![],
        loaders: vec![],
        files: vec![],
        dependencies: vec![],
    };
    assert!(mk("release").matches_release_channel("release"));
    assert!(!mk("beta").matches_release_channel("release"));
    assert!(mk("beta").matches_release_channel("beta"));
    assert!(!mk("alpha").matches_release_channel("beta"));
    assert!(mk("alpha").matches_release_channel("alpha"));
    assert!(mk("").matches_release_channel("release"));
}
