use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use msm_core::ServerRegistryPort;
use msm_domain::{LoaderKind, MinecraftVersion, ServerName};
use msm_infra::ServerRegistryStore;
use msm_infra::loaders::{
    CreateServerRequest, MinecraftJavaRequirementService, ServerCreationWorkflow,
    ServerIntegrityService, allowed_hosts_for_loader, is_creatable_loader,
    parse_java_major_from_version_json, parse_manifest_release_urls,
};

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("msm_loaders_{label}_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn mojang_json_java_requirement_defaults_to_java_8_when_omitted() {
    let legacy_json = r#"{ "id": "1.12.2", "type": "release" }"#;
    assert_eq!(parse_java_major_from_version_json(legacy_json).unwrap(), 8);

    let mc120 = r#"{ "id": "1.20.4", "javaVersion": { "majorVersion": 17 } }"#;
    assert_eq!(parse_java_major_from_version_json(mc120).unwrap(), 17);

    let mc121 = r#"{ "id": "1.21.4", "javaVersion": { "majorVersion": 21 } }"#;
    assert_eq!(parse_java_major_from_version_json(mc121).unwrap(), 21);

    let manifest = r#"{
      "versions": [
        { "id": "24w10a", "type": "snapshot", "url": "https://piston-meta.mojang.com/s.json" },
        { "id": "1.21.4", "type": "release", "url": "https://piston-meta.mojang.com/r.json" }
      ]
    }"#;
    let releases = parse_manifest_release_urls(manifest).unwrap();
    assert_eq!(releases.len(), 1);
    assert!(releases.contains_key("1.21.4"));

    let root = make_temp_dir("java_req");
    let svc = MinecraftJavaRequirementService::new(&root);
    assert_eq!(svc.record_from_version_json("1.21.4", mc121).unwrap(), 21);
    assert_eq!(svc.get_cached("1.21.4"), Some(21));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn five_loaders_allowlists_and_creation_workflow_work() {
    for loader in [
        LoaderKind::Paper,
        LoaderKind::Fabric,
        LoaderKind::Quilt,
        LoaderKind::Forge,
        LoaderKind::NeoForge,
    ] {
        assert!(is_creatable_loader(loader));
        assert!(!allowed_hosts_for_loader(loader).is_empty());
    }
    assert!(!is_creatable_loader(LoaderKind::Unknown));

    let root = make_temp_dir("create");
    let result = ServerCreationWorkflow::initialize_server(
        &root,
        CreateServerRequest {
            name: ServerName::parse("PaperMain").unwrap(),
            minecraft_version: MinecraftVersion::parse("1.21.4").unwrap(),
            loader_type: LoaderKind::Paper,
            loader_version: "130".to_owned(),
            memory_max_mb: 4096,
            memory_min_mb: Some(2048),
            jvm_args: Vec::new(),
            backup_path: String::new(),
            java_path: String::new(),
            java_major: Some(21),
            launch_target: "paper-1.21.4-130.jar".to_owned(),
            accept_eula: true,
        },
    )
    .unwrap();

    assert!(result.server_dir.join("plugins").is_dir());
    assert!(result.server_dir.join("start_server.bat").is_file());
    assert_eq!(
        fs::read_to_string(result.server_dir.join("eula.txt")).unwrap(),
        "eula=true\r\n"
    );

    // 未放核心 JAR 時完整性檢查必須報錯，放好後必須通過
    let missing = ServerIntegrityService::inspect(&result.server_dir, LoaderKind::Paper);
    assert!(!missing.is_valid);
    fs::write(result.server_dir.join("paper-1.21.4-130.jar"), b"jar").unwrap();
    let ok = ServerIntegrityService::inspect(&result.server_dir, LoaderKind::Paper);
    assert!(ok.is_valid);
    assert_eq!(ok.launch_target.as_deref(), Some("paper-1.21.4-130.jar"));

    let store = ServerRegistryStore::new(&root);
    assert!(
        store
            .find(&ServerName::parse("PaperMain").unwrap())
            .unwrap()
            .is_some()
    );

    let _ = fs::remove_dir_all(&root);
}
