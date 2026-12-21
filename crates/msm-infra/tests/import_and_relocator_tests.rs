use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use msm_core::ServerRegistryPort;
use msm_domain::{LoaderKind, MinecraftVersion, ServerName};
use msm_infra::servers::{MrpackPackageReader, ServerImportWorkflow, ServersRootRelocator};
use msm_infra::{ServerRegistryStore, SettingsManager};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("msm_servers_{label}_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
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
    let imported = ServerImportWorkflow::import_from_directory(
        &servers_root,
        &src_dir,
        ServerName::parse("Alpha").unwrap(),
        Some(MinecraftVersion::parse("1.21.4").unwrap()),
        None,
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
    let imported_zip = ServerImportWorkflow::import_from_zip(
        &servers_root,
        &zip_path,
        ServerName::parse("Beta").unwrap(),
        Some(MinecraftVersion::parse("1.21.4").unwrap()),
        None,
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

    let _ = fs::remove_dir_all(&root);
}
