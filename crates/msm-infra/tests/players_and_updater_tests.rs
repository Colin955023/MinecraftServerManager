use std::fs;

use msm_infra::java::IMAGE_FILE_MACHINE_AMD64;
use msm_infra::servers::{
    ServerBannedIpEntry, ServerBannedPlayerEntry, ServerOperatorEntry, ServerPlayerConfigBundle,
    ServerPlayerConfigStore, ServerWhitelistEntry,
};
use msm_infra::updater::{AppUpdateService, GitHubReleaseTrustPolicy};

mod common;

fn synthetic_pe(machine: u16) -> Vec<u8> {
    let mut bytes = vec![0u8; 0x90];
    bytes[0] = b'M';
    bytes[1] = b'Z';
    bytes[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    bytes[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
    bytes
}

#[test]
fn player_config_store_round_trips_and_preserves_corrupt_files() {
    let temp = common::TempTestDir::new("msm_upd", "players");
    let root = temp.path();
    let bundle = ServerPlayerConfigBundle {
        user_cache: Vec::new(),
        operators: vec![ServerOperatorEntry {
            uuid: "u-1".to_owned(),
            name: "Alex".to_owned(),
            level: 4,
            bypasses_player_limit: true,
        }],
        whitelist: vec![ServerWhitelistEntry {
            uuid: "u-2".to_owned(),
            name: "Steve".to_owned(),
        }],
        banned_players: vec![ServerBannedPlayerEntry {
            uuid: "u-3".to_owned(),
            name: "Griefer".to_owned(),
            created: "2026-01-01".to_owned(),
            source: "Server".to_owned(),
            expires: "forever".to_owned(),
            reason: "bad".to_owned(),
        }],
        banned_ips: vec![ServerBannedIpEntry {
            ip: "198.51.100.10".to_owned(),
            created: "2026-01-01".to_owned(),
            source: "Server".to_owned(),
            expires: "forever".to_owned(),
            reason: "spam".to_owned(),
        }],
    };
    ServerPlayerConfigStore::save_bundle(root, &bundle).unwrap();
    let loaded = ServerPlayerConfigStore::load_bundle(root).unwrap();
    assert_eq!(loaded.operators.len(), 1);
    assert_eq!(loaded.whitelist[0].name, "Steve");
    assert_eq!(loaded.banned_ips[0].ip, "198.51.100.10");

    fs::write(root.join("ops.json"), "{broken").unwrap();
    assert!(ServerPlayerConfigStore::load_bundle(root).is_err());
    assert!(root.join("ops.json.bad").exists());
}

#[test]
fn github_updater_enforces_immutable_trust_sha256_and_pe_validation() {
    let ok_url = "https://github.com/Colin955023/MinecraftServerManager/releases/download/v3.0.0/MinecraftServerManager.exe";
    assert!(GitHubReleaseTrustPolicy::is_trusted_asset_url(
        ok_url, "v3.0.0"
    ));
    assert!(GitHubReleaseTrustPolicy::is_trusted_asset_url(
        ok_url, "3.0.0"
    ));
    assert!(!GitHubReleaseTrustPolicy::is_trusted_asset_url(
        &format!("{ok_url}?x=1"),
        "v3.0.0"
    ));
    assert!(!GitHubReleaseTrustPolicy::is_trusted_asset_url(
        ok_url, "v2.9.0"
    ));
    assert!(!GitHubReleaseTrustPolicy::is_trusted_asset_url(
        "https://evil.example/Colin955023/MinecraftServerManager/releases/download/v3.0.0/MinecraftServerManager.exe",
        "v3.0.0"
    ));

    let release_json = r#"{
  "tag_name": "v3.0.0",
  "immutable": true,
  "assets": [
    {
      "name": "MinecraftServerManager.exe",
      "browser_download_url": "https://github.com/Colin955023/MinecraftServerManager/releases/download/v3.0.0/MinecraftServerManager.exe",
      "size": 100
    },
    {
      "name": "MinecraftServerManager.exe.sha256",
      "browser_download_url": "https://github.com/Colin955023/MinecraftServerManager/releases/download/v3.0.0/MinecraftServerManager.exe.sha256",
      "size": 90
    }
  ]
}"#;
    let info = AppUpdateService::check_release_json_for_language("2.3.3", release_json, false)
        .unwrap()
        .expect("應偵測到可用新版本");
    assert_eq!(info.tag_name, "v3.0.0");
    assert!(
        AppUpdateService::check_release_json_for_language("3.0.0", release_json, false)
            .unwrap()
            .is_none()
    );

    let mutable_json = release_json.replace("\"immutable\": true", "\"immutable\": false");
    assert!(
        AppUpdateService::check_release_json_for_language("2.3.3", &mutable_json, false).is_err()
    );

    let sha = AppUpdateService::parse_sha256_text(&format!(
        "{}  MinecraftServerManager.exe\n",
        "a".repeat(64)
    ))
    .unwrap();
    assert_eq!(sha.len(), 64);

    let temp = common::TempTestDir::new("msm_upd", "exe");
    let root = temp.path();
    let target_exe = root.join("MinecraftServerManager.exe");
    let old_pe = synthetic_pe(IMAGE_FILE_MACHINE_AMD64);
    fs::write(&target_exe, &old_pe).unwrap();

    let not_pe = b"not-a-pe-binary";
    let not_pe_path = root.join("not_pe.exe");
    fs::write(&not_pe_path, not_pe).unwrap();
    assert!(
        AppUpdateService::apply_verified_executable_from_path(&target_exe, &not_pe_path).is_err()
    );
    assert_eq!(fs::read(&target_exe).unwrap(), old_pe);

    let mut new_pe = synthetic_pe(IMAGE_FILE_MACHINE_AMD64);
    new_pe.push(0x90);
    let new_pe_path = root.join("new_pe.exe");
    fs::write(&new_pe_path, &new_pe).unwrap();
    AppUpdateService::apply_verified_executable_from_path(&target_exe, &new_pe_path).unwrap();
    assert_eq!(fs::read(&target_exe).unwrap(), new_pe);
}

#[test]
fn cleanup_stale_backup_removes_leftover_old_executable() {
    let temp = common::TempTestDir::new("msm_upd", "cleanup_old");
    let root = temp.path();
    let exe = root.join("MinecraftServerManager.exe");
    let old = AppUpdateService::stale_backup_path(&exe);
    fs::write(&exe, b"new").unwrap();
    fs::write(&old, b"old").unwrap();
    assert!(old.is_file());

    AppUpdateService::cleanup_stale_backup(&exe);
    assert!(!old.exists());
    assert!(exe.is_file());
}

#[test]
fn trusted_asset_redirect_hosts_includes_release_assets() {
    let hosts = msm_infra::updater::TRUSTED_ASSET_REDIRECT_HOSTS;
    assert!(hosts.contains(&"github.com"));
    assert!(hosts.contains(&"objects.githubusercontent.com"));
    assert!(hosts.contains(&"release-assets.githubusercontent.com"));
}

#[test]
fn release_page_trust_policy_and_null_release_fields_are_handled_safely() {
    use msm_infra::updater::{DEFAULT_RELEASE_PAGE_URL, clean_release_notes_for_language};

    assert!(GitHubReleaseTrustPolicy::is_trusted_release_page_url(
        "https://github.com/Colin955023/MinecraftServerManager/releases"
    ));
    assert!(GitHubReleaseTrustPolicy::is_trusted_release_page_url(
        "https://github.com/Colin955023/MinecraftServerManager/releases/tag/v3.0.0"
    ));
    assert!(GitHubReleaseTrustPolicy::is_trusted_release_page_url(
        "https://GITHUB.COM/colin955023/minecraftservermanager/RELEASES/tag/v3.0.0"
    ));
    for bad in [
        "http://github.com/Colin955023/MinecraftServerManager/releases",
        "https://evil.example/Colin955023/MinecraftServerManager/releases",
        "https://user:pass@github.com/Colin955023/MinecraftServerManager/releases",
        "https://github.com/other/MinecraftServerManager/releases",
        "https://github.com/Colin955023/MinecraftServerManager/releases-evil",
        "https://github.com/Colin955023/MinecraftServerManager/releases?redirect=https://evil.example",
        "https://github.com/Colin955023/MinecraftServerManager/releases#frag",
    ] {
        assert!(
            !GitHubReleaseTrustPolicy::is_trusted_release_page_url(bad),
            "should reject untrusted release page URL: {bad}"
        );
    }

    assert_eq!(
        clean_release_notes_for_language("  \r\n===\r\n  ", false),
        "（無更新紀錄）"
    );
    assert_eq!(
        clean_release_notes_for_language("\r\n===\r\n修正 A\r\n\r\n修正 B\r\n===\r\n", false),
        "修正 A\n\n修正 B"
    );

    let null_fields_json = r#"{
  "tag_name": "v3.1.0",
  "body": null,
  "html_url": null,
  "immutable": true,
  "assets": [
    {
      "name": "MinecraftServerManager.exe",
      "browser_download_url": "https://github.com/Colin955023/MinecraftServerManager/releases/download/v3.1.0/MinecraftServerManager.exe",
      "size": 100
    },
    {
      "name": "MinecraftServerManager.exe.sha256",
      "browser_download_url": "https://github.com/Colin955023/MinecraftServerManager/releases/download/v3.1.0/MinecraftServerManager.exe.sha256",
      "size": 90
    }
  ]
}"#;
    let info = AppUpdateService::check_release_json_for_language("3.0.0", null_fields_json, false)
        .expect("null body/html_url should deserialize")
        .expect("update should be available");
    assert_eq!(info.release_notes, "（無更新紀錄）");
    assert_eq!(info.release_page_url, DEFAULT_RELEASE_PAGE_URL);
}

#[test]
fn select_release_notes_for_language_extracts_matching_section_or_falls_back() {
    use msm_infra::updater::select_release_notes_for_language;

    let mut zh_lines = String::from("### 繁體中文\n");
    for i in 1..=18 {
        zh_lines.push_str(&format!("- 修正項目 {i}\n"));
    }
    let bilingual = format!("{zh_lines}\n### English\n- Fix A\n- Add B\n");
    assert_eq!(
        select_release_notes_for_language(&bilingual, true),
        "- Fix A\n- Add B"
    );

    let payload = serde_json::json!({
        "tag_name": "v3.1.0",
        "body": bilingual,
        "html_url": "https://github.com/Colin955023/MinecraftServerManager/releases/tag/v3.1.0",
        "immutable": true,
        "assets": [
            {
                "name": "MinecraftServerManager.exe",
                "browser_download_url": "https://github.com/Colin955023/MinecraftServerManager/releases/download/v3.1.0/MinecraftServerManager.exe",
                "size": 100
            },
            {
                "name": "MinecraftServerManager.exe.sha256",
                "browser_download_url": "https://github.com/Colin955023/MinecraftServerManager/releases/download/v3.1.0/MinecraftServerManager.exe.sha256",
                "size": 90
            }
        ]
    });
    let info_en =
        AppUpdateService::check_release_json_for_language("3.0.0", &payload.to_string(), true)
            .expect("parse en")
            .expect("update available");
    assert_eq!(info_en.release_notes, "- Fix A\n- Add B");

    let legacy = "### 重大更新\n- 舊版單語內容";
    assert_eq!(select_release_notes_for_language(legacy, true), legacy);
    assert_eq!(select_release_notes_for_language(legacy, false), legacy);
}
