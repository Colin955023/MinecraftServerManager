use std::fs;
use std::path::PathBuf;

use msm_core::ServerRegistryPort;
use msm_domain::{LoaderKind, MinecraftVersion, ServerName};
use msm_infra::ServerRegistryStore;
use msm_infra::loaders::{
    CreateServerRequest, MinecraftJavaRequirementService, ServerCreationWorkflow,
    ServerIntegrityService, allowed_hosts_for_loader, parse_java_major_from_version_json,
    parse_manifest_release_urls,
};

mod common;

fn make_temp_dir(label: &str) -> PathBuf {
    common::make_temp_dir("msm_loaders", label)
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

    // 拒絕含路徑穿越或斜線的上游版本字串
    let evil_fabric =
        r#"[{"version":"../evil","stable":true},{"version":"0.16.10","stable":true}]"#;
    assert_eq!(
        msm_infra::loaders::parse_fabric_loader_versions(evil_fabric).unwrap(),
        vec!["0.16.10"]
    );
    assert_eq!(
        msm_infra::loaders::parse_maven_metadata_release(
            "<metadata><versioning><release>../bad/1.0</release><latest>0.25.0</latest></versioning></metadata>"
        )
        .as_deref(),
        Some("0.25.0")
    );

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
        assert!(loader.descriptor().supports_creation);
        assert!(!allowed_hosts_for_loader(loader).is_empty());
    }
    assert!(!LoaderKind::Unknown.descriptor().supports_creation);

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

#[test]
fn forge_strict_integrity_and_paper_priority_detection() {
    let root = make_temp_dir("strict_forge");
    let forge_dir = root.join("ForgeStrict");
    let ver_dir = forge_dir.join("libraries/net/minecraftforge/forge/1.20.1-47.3.0");
    let mc_lib_dir = forge_dir.join("libraries/net/minecraft/server/1.20.1");
    fs::create_dir_all(&ver_dir).unwrap();
    fs::create_dir_all(&mc_lib_dir).unwrap();
    let req_jar = forge_dir.join("libraries/org/example/core.jar");
    fs::create_dir_all(req_jar.parent().unwrap()).unwrap();
    fs::write(&req_jar, b"jar").unwrap();
    fs::write(
        ver_dir.join("win_args.txt"),
        "-cp libraries/org/example/core.jar\n",
    )
    .unwrap();
    fs::write(forge_dir.join("user_jvm_args.txt"), "-Xmx4G\n").unwrap();
    fs::write(forge_dir.join("start_server.bat"), "@echo off\n").unwrap();
    fs::write(forge_dir.join("eula.txt"), "eula=true\n").unwrap();

    // 完整時必須通過
    assert!(ServerIntegrityService::inspect(&forge_dir, LoaderKind::Forge).is_valid);

    // 缺少任一必要檔案或引用 JAR 必須判定無效
    fs::remove_file(forge_dir.join("user_jvm_args.txt")).unwrap();
    assert!(!ServerIntegrityService::inspect(&forge_dir, LoaderKind::Forge).is_valid);
    fs::write(forge_dir.join("user_jvm_args.txt"), "-Xmx4G\n").unwrap();

    fs::remove_file(&req_jar).unwrap();
    assert!(!ServerIntegrityService::inspect(&forge_dir, LoaderKind::Forge).is_valid);
    fs::write(&req_jar, b"jar").unwrap();

    fs::remove_file(forge_dir.join("eula.txt")).unwrap();
    assert!(!ServerIntegrityService::inspect(&forge_dir, LoaderKind::Forge).is_valid);

    // Paper 優先權：同時含 server.jar 與 paper-*.jar 必須偵測為 Paper
    let paper_dir = root.join("PaperWithServerJar");
    fs::create_dir_all(&paper_dir).unwrap();
    fs::write(paper_dir.join("server.jar"), b"jar").unwrap();
    fs::write(paper_dir.join("paper-26.2-12.jar"), b"jar").unwrap();
    let detected = msm_infra::servers::ServerInspector::inspect_directory(&paper_dir);
    assert_eq!(detected.loader_type, LoaderKind::Paper);

    // Paper 以 server.jar 命名且無根目錄 paper-*.jar 時，透過 libraries/io/papermc 仍必偵測為 Paper
    let paper_bundled = root.join("PaperBundled");
    fs::create_dir_all(paper_bundled.join("libraries/io/papermc/paper")).unwrap();
    fs::write(paper_bundled.join("server.jar"), b"jar").unwrap();
    let detected_bundled = msm_infra::servers::ServerInspector::inspect_directory(&paper_bundled);
    assert_eq!(detected_bundled.loader_type, LoaderKind::Paper);

    // EULA 內容檢查
    assert!(!msm_infra::loaders::is_eula_accepted(&paper_bundled));
    fs::write(paper_bundled.join("eula.txt"), "#comment\neula=false\n").unwrap();
    assert!(!msm_infra::loaders::is_eula_accepted(&paper_bundled));
    fs::write(paper_bundled.join("eula.txt"), "eula=true\r\n").unwrap();
    assert!(msm_infra::loaders::is_eula_accepted(&paper_bundled));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn forge_win_args_windows_drive_colon_classpath_is_not_split() {
    let root = make_temp_dir("win_args_colon");
    let forge_dir = root.join("ForgeAbsCp");
    let ver_dir = forge_dir.join("libraries/net/minecraftforge/forge/1.20.1-47.3.0");
    let mc_lib_dir = forge_dir.join("libraries/net/minecraft/server/1.20.1");
    fs::create_dir_all(&ver_dir).unwrap();
    fs::create_dir_all(&mc_lib_dir).unwrap();
    let jar_a = forge_dir.join("libraries/a.jar");
    let jar_b = forge_dir.join("libraries/b.jar");
    fs::create_dir_all(jar_a.parent().unwrap()).unwrap();
    fs::write(&jar_a, b"a").unwrap();
    fs::write(&jar_b, b"b").unwrap();
    let cp = format!("\"{}\";\"{}\"", jar_a.display(), jar_b.display());
    fs::write(ver_dir.join("win_args.txt"), format!("-cp {cp}\n")).unwrap();
    fs::write(forge_dir.join("user_jvm_args.txt"), "-Xmx4G\n").unwrap();
    fs::write(forge_dir.join("start_server.bat"), "@echo off\n").unwrap();
    fs::write(forge_dir.join("eula.txt"), "eula=true\n").unwrap();

    let report = ServerIntegrityService::inspect(&forge_dir, LoaderKind::Forge);
    assert!(report.is_valid, "missing: {:?}", report.missing_items);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn inspector_detects_year_based_mc_version_and_properties_falls_back_latin1() {
    let root = make_temp_dir("mc26_and_latin1");
    let paper_dir = root.join("Paper26");
    fs::create_dir_all(&paper_dir).unwrap();
    fs::write(paper_dir.join("paper-26.2-12.jar"), b"jar").unwrap();
    let info = msm_infra::servers::ServerInspector::inspect_directory(&paper_dir);
    assert_eq!(info.minecraft_version.as_deref(), Some("26.2"));

    fs::write(paper_dir.join("server.properties"), b"motd=caf\xe9\n").unwrap();
    let props = msm_infra::ServerPropertiesStore::load(&paper_dir).unwrap();
    assert_eq!(props.get("motd").map(String::as_str), Some("café"));

    let _ = fs::remove_dir_all(&root);
}
