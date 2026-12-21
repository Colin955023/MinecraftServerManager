use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use msm_core::HashAlgorithm;
use msm_infra::http::compute_hex_digest;
use msm_infra::java::IMAGE_FILE_MACHINE_AMD64;
use msm_infra::servers::{
    ServerBannedIpEntry, ServerBannedPlayerEntry, ServerOperatorEntry, ServerPlayerConfigBundle,
    ServerPlayerConfigStore, ServerWhitelistEntry,
};
use msm_infra::updater::{AppUpdateService, GitHubReleaseTrustPolicy};

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("msm_upd_{label}_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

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
    let root = make_temp_dir("players");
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
    ServerPlayerConfigStore::save_bundle(&root, &bundle).unwrap();
    let loaded = ServerPlayerConfigStore::load_bundle(&root).unwrap();
    assert_eq!(loaded.operators.len(), 1);
    assert_eq!(loaded.whitelist[0].name, "Steve");
    assert_eq!(loaded.banned_ips[0].ip, "198.51.100.10");

    // 損毀 ops.json 應另存 .bad 並回傳錯誤
    fs::write(root.join("ops.json"), "{broken").unwrap();
    assert!(ServerPlayerConfigStore::load_bundle(&root).is_err());
    assert!(root.join("ops.json.bad").exists());

    let _ = fs::remove_dir_all(&root);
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
    let info = AppUpdateService::check_release_json("2.3.3", release_json, true)
        .unwrap()
        .expect("應偵測到可用新版本");
    assert_eq!(info.tag_name, "v3.0.0");
    assert!(
        AppUpdateService::check_release_json("3.0.0", release_json, true)
            .unwrap()
            .is_none()
    );

    let mutable_json = release_json.replace("\"immutable\": true", "\"immutable\": false");
    assert!(AppUpdateService::check_release_json("2.3.3", &mutable_json, true).is_err());

    let sha = AppUpdateService::parse_sha256_text(&format!(
        "{}  MinecraftServerManager.exe\n",
        "a".repeat(64)
    ))
    .unwrap();
    assert_eq!(sha.len(), 64);

    // 驗證真實 PE + SHA-256 替換成功，非 PE 內容拒絕且保留原檔
    let root = make_temp_dir("exe");
    let target_exe = root.join("MinecraftServerManager.exe");
    let old_pe = synthetic_pe(IMAGE_FILE_MACHINE_AMD64);
    fs::write(&target_exe, &old_pe).unwrap();

    let not_pe = b"not-a-pe-binary";
    let not_pe_sha = compute_hex_digest(HashAlgorithm::Sha256, not_pe);
    assert!(
        AppUpdateService::apply_verified_executable(&target_exe, not_pe, &not_pe_sha, 4096)
            .is_err()
    );
    assert_eq!(fs::read(&target_exe).unwrap(), old_pe);

    let mut new_pe = synthetic_pe(IMAGE_FILE_MACHINE_AMD64);
    new_pe.push(0x90);
    let new_sha = compute_hex_digest(HashAlgorithm::Sha256, &new_pe);
    AppUpdateService::apply_verified_executable(&target_exe, &new_pe, &new_sha, 4096).unwrap();
    assert_eq!(fs::read(&target_exe).unwrap(), new_pe);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cleanup_stale_backup_removes_leftover_old_executable() {
    let root = make_temp_dir("cleanup_old");
    let exe = root.join("MinecraftServerManager.exe");
    let old = AppUpdateService::stale_backup_path(&exe);
    fs::write(&exe, b"new").unwrap();
    fs::write(&old, b"old").unwrap();
    assert!(old.is_file());

    AppUpdateService::cleanup_stale_backup(&exe);
    assert!(!old.exists());
    assert!(exe.is_file());

    let _ = fs::remove_dir_all(&root);
}
