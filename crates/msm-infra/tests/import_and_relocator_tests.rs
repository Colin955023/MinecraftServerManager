use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;

use msm_core::ServerRegistryPort;
use msm_domain::{LoaderKind, MinecraftVersion, ServerName};
use msm_infra::servers::{MrpackPackageReader, ServerImportWorkflow, ServersRootRelocator};
use msm_infra::{ServerRegistryStore, SettingsManager};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

mod common;

fn make_temp_dir(label: &str) -> PathBuf {
    common::make_temp_dir("msm_servers", label)
}

#[test]
fn imports_directory_and_nested_zip_and_relocates_root() {
    let root = make_temp_dir("import");
    let src_dir = root.join("raw_server");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(src_dir.join("paper-1.21.4-100.jar"), b"jar").unwrap();
    fs::write(
        src_dir.join("start_server.bat"),
        b"java -Xms1024M -Xmx3072M -jar paper-1.21.4-100.jar",
    )
    .unwrap();

    let servers_root = root.join("servers_a");
    let imported = ServerImportWorkflow::import_from_directory_with_progress(
        &servers_root,
        &src_dir,
        ServerName::parse("Alpha").unwrap(),
        Some(MinecraftVersion::parse("1.21.4").unwrap()),
        None,
        msm_infra::servers::ImportTransferMode::Copy,
        |_, _| {},
    )
    .unwrap();
    assert_eq!(imported.config.loader_type(), LoaderKind::Paper);
    assert_eq!(imported.config.memory_max_mb(), 3072);

    // 單層巢狀 ZIP 匯入
    let zip_path = root.join("nested.zip");
    {
        let mut w = ZipWriter::new(File::create(&zip_path).unwrap());
        w.start_file(
            "MyPack/fabric-server-launch.jar",
            SimpleFileOptions::default(),
        )
        .unwrap();
        w.write_all(b"fabric").unwrap();
        w.finish().unwrap();
    }
    let imported_zip = ServerImportWorkflow::import_from_zip_with_progress(
        &servers_root,
        &zip_path,
        ServerName::parse("Beta").unwrap(),
        Some(MinecraftVersion::parse("1.21.4").unwrap()),
        None,
        msm_infra::servers::ImportTransferMode::Copy,
        |_, _| {},
    )
    .unwrap();
    assert_eq!(imported_zip.config.loader_type(), LoaderKind::Fabric);
    assert!(
        imported_zip
            .server_dir
            .join("fabric-server-launch.jar")
            .is_file()
    );

    // 禁止遷移至原目錄子目錄
    assert!(
        ServersRootRelocator::validate_target(&servers_root, &servers_root.join("sub")).is_err()
    );

    // 若目標非 servers 結尾，應自動補上 servers 子資料夾
    let chosen_root = root.join("relocated_target");
    let expected_root = chosen_root.join("servers");
    let data_dir = root.join("userdata");
    fs::create_dir_all(&data_dir).unwrap();
    let count = ServersRootRelocator::relocate(&data_dir, &servers_root, &chosen_root).unwrap();
    assert_eq!(count, 2);
    assert!(expected_root.join("Alpha/paper-1.21.4-100.jar").is_file());
    assert!(
        ServerRegistryStore::new(&expected_root)
            .find(&ServerName::parse("Alpha").unwrap())
            .unwrap()
            .is_some()
    );
    assert_eq!(
        SettingsManager::new(&data_dir).load().unwrap().servers_root,
        expected_root.to_string_lossy()
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn mrpack_reader_validates_manifest_and_blocks_protected_overrides() {
    let sha512 = "a".repeat(128);
    let valid_json = format!(
        r#"{{
  "formatVersion": 1,
  "game": "minecraft",
  "name": "TestPack",
  "dependencies": {{ "minecraft": "1.21.4", "fabric-loader": "0.16.10" }},
  "files": [{{
    "path": "mods/foo.jar",
    "hashes": {{ "sha512": "{sha512}" }},
    "downloads": ["https://cdn.modrinth.com/data/foo.jar"],
    "fileSize": 123
  }}]
}}"#
    );
    let parsed = MrpackPackageReader::parse_manifest_json(&valid_json).unwrap();
    assert_eq!(parsed.loader_type, LoaderKind::Fabric);
    assert_eq!(parsed.files.len(), 1);

    let root = make_temp_dir("mrpack");
    let bad_pack = root.join("bad.mrpack");
    {
        let mut w = ZipWriter::new(File::create(&bad_pack).unwrap());
        w.start_file("modrinth.index.json", SimpleFileOptions::default())
            .unwrap();
        w.write_all(valid_json.as_bytes()).unwrap();
        w.start_file("overrides/start_server.bat", SimpleFileOptions::default())
            .unwrap();
        w.write_all(b"calc.exe").unwrap();
        w.finish().unwrap();
    }
    assert!(MrpackPackageReader::inspect(&bad_pack).is_err());

    // 多位元組 UTF-8 成員名稱不可在 overrides 前綴切片時 panic
    let utf8_pack = root.join("utf8.mrpack");
    {
        let mut w = ZipWriter::new(File::create(&utf8_pack).unwrap());
        w.start_file("modrinth.index.json", SimpleFileOptions::default())
            .unwrap();
        w.write_all(valid_json.as_bytes()).unwrap();
        w.start_file("模組測試文件/設定.txt", SimpleFileOptions::default())
            .unwrap();
        w.write_all(b"ok").unwrap();
        w.finish().unwrap();
    }
    assert!(MrpackPackageReader::inspect(&utf8_pack).is_ok());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn mrpack_extract_overrides_rejects_case_collision_and_relocator_keeps_corrupt_json() {
    let sha512 = "a".repeat(128);
    let valid_json = format!(
        r#"{{
  "formatVersion": 1,
  "game": "minecraft",
  "name": "CollisionPack",
  "dependencies": {{ "minecraft": "1.21.4", "fabric-loader": "0.16.10" }},
  "files": [{{
    "path": "mods/foo.jar",
    "hashes": {{ "sha512": "{sha512}" }},
    "downloads": ["https://cdn.modrinth.com/data/foo.jar"],
    "fileSize": 123
  }}]
}}"#
    );
    let root = make_temp_dir("mrpack_collision");
    let collision_pack = root.join("col.mrpack");
    {
        let mut w = ZipWriter::new(File::create(&collision_pack).unwrap());
        w.start_file("modrinth.index.json", SimpleFileOptions::default())
            .unwrap();
        w.write_all(valid_json.as_bytes()).unwrap();
        w.start_file("overrides/config/Foo.cfg", SimpleFileOptions::default())
            .unwrap();
        w.write_all(b"1").unwrap();
        w.start_file("overrides/config/foo.cfg", SimpleFileOptions::default())
            .unwrap();
        w.write_all(b"2").unwrap();
        w.finish().unwrap();
    }
    let out_dir = root.join("out");
    fs::create_dir_all(&out_dir).unwrap();
    assert!(MrpackPackageReader::extract_overrides(&collision_pack, &out_dir).is_err());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn relocate_retains_old_servers_json_when_invalid_entry_exists() {
    let root = make_temp_dir("reloc_invalid_json");
    let user_dir = root.join("user");
    let old_root = root.join("old/servers");
    let new_root = root.join("new/servers");
    fs::create_dir_all(&user_dir).unwrap();
    fs::create_dir_all(&old_root).unwrap();
    fs::write(
        old_root.join("servers.json"),
        r#"{ "BadEntry": { "broken": true } }"#,
    )
    .unwrap();

    let count = ServersRootRelocator::relocate(&user_dir, &old_root, &new_root).unwrap();
    assert_eq!(count, 0);
    assert!(
        old_root.join("servers.json").is_file(),
        "舊 servers.json 含未遷移或無法解析條目時必須保留"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn relocate_deletes_old_root_when_only_registry_remains() {
    let base = std::env::temp_dir().join(format!(
        "msm-reloc-clean-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let user_dir = base.join("user");
    let old_root = base.join("old/servers");
    let new_root = base.join("new/servers");
    std::fs::create_dir_all(&user_dir).unwrap();
    std::fs::create_dir_all(&old_root).unwrap();
    std::fs::write(old_root.join("servers.json"), "{}").unwrap();

    let count = msm_infra::servers::ServersRootRelocator::relocate(&user_dir, &old_root, &new_root)
        .unwrap();
    assert_eq!(count, 0);
    assert!(
        !old_root.exists(),
        "僅剩 servers.json 時應移除原 servers 目錄"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn relocate_preserves_old_root_when_unregistered_file_remains() {
    let base = std::env::temp_dir().join(format!(
        "msm-reloc-keep-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let user_dir = base.join("user");
    let old_root = base.join("old/servers");
    let new_root = base.join("new/servers");
    std::fs::create_dir_all(&user_dir).unwrap();
    std::fs::create_dir_all(&old_root).unwrap();
    std::fs::write(old_root.join("servers.json"), "{}").unwrap();
    std::fs::write(old_root.join("custom.txt"), "keep").unwrap();

    let _ = msm_infra::servers::ServersRootRelocator::relocate(&user_dir, &old_root, &new_root)
        .unwrap();
    assert!(old_root.exists(), "仍有未登記檔案時應保留原 servers 目錄");
    assert!(old_root.join("custom.txt").is_file());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn relocate_reads_settings_before_moving_dirs() {
    let base = std::env::temp_dir().join(format!(
        "msm-reloc-order-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let user_dir = base.join("user");
    let old_root = base.join("old/servers");
    let new_root = base.join("new/servers");
    std::fs::create_dir_all(&user_dir).unwrap();
    std::fs::create_dir_all(&old_root).unwrap();
    // 建立同名目錄使 user_settings.json 無法讀取，驗證遷移不會提前搬走伺服器
    std::fs::create_dir_all(user_dir.join("user_settings.json")).unwrap();
    let srv_dir = old_root.join("MySrv");
    std::fs::create_dir_all(&srv_dir).unwrap();
    std::fs::write(old_root.join("servers.json"), "{}").unwrap();

    let res = msm_infra::servers::ServersRootRelocator::relocate(&user_dir, &old_root, &new_root);
    assert!(res.is_err());
    assert!(srv_dir.is_dir(), "設定檔讀取失敗時不應搬移原伺服器目錄");
    let _ = std::fs::remove_dir_all(&base);
}
