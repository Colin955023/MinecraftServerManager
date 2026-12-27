use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use msm_core::ServerRegistryPort;
use msm_domain::{LoaderKind, MinecraftVersion, ServerName};
use msm_infra::ServerRegistryStore;
use msm_infra::loaders::{
    CreateServerRequest, MinecraftJavaRequirementService, ServerCreationWorkflow,
    ServerIntegrityService, allowed_hosts_for_loader, is_eula_accepted,
    parse_java_major_from_version_json, parse_manifest_release_urls, set_eula_accepted,
};
use msm_infra::servers::ServerInspector;

mod common;

fn make_temp_dir(label: &str) -> PathBuf {
    common::make_temp_dir("msm_loaders", label)
}

fn write_test_jar(path: &Path, entries: &[(&str, &str)]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let file = fs::File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    for (name, body) in entries {
        zip.start_file(*name, opts).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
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

    // 未放核心 JAR 時完整性檢查必須報錯，放好合法 JAR 後必須通過
    let missing = ServerIntegrityService::inspect(&result.server_dir, LoaderKind::Paper);
    assert!(!missing.is_valid);
    write_test_jar(
        &result.server_dir.join("paper-1.21.4-130.jar"),
        &[(
            "META-INF/MANIFEST.MF",
            "Manifest-Version: 1.0\r\nMain-Class: io.papermc.paperclip.Main\r\n",
        )],
    );
    let ok = ServerIntegrityService::inspect(&result.server_dir, LoaderKind::Paper);
    assert!(ok.is_valid, "missing: {:?}", ok.missing_items);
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

    // 缺少 user_jvm_args.txt / eula.txt / start_server.bat 改為警告，不再令結構完整性無效
    fs::remove_file(forge_dir.join("user_jvm_args.txt")).unwrap();
    let warn_jvm = ServerIntegrityService::inspect(&forge_dir, LoaderKind::Forge);
    assert!(warn_jvm.is_valid);
    assert!(
        warn_jvm
            .warnings
            .iter()
            .any(|w| w.contains("user_jvm_args.txt"))
    );
    fs::write(forge_dir.join("user_jvm_args.txt"), "-Xmx4G\n").unwrap();

    // 缺少 win_args.txt 參照 JAR 仍必須判定結構無效
    fs::remove_file(&req_jar).unwrap();
    assert!(!ServerIntegrityService::inspect(&forge_dir, LoaderKind::Forge).is_valid);
    fs::write(&req_jar, b"jar").unwrap();

    fs::remove_file(forge_dir.join("eula.txt")).unwrap();
    let warn_eula = ServerIntegrityService::inspect(&forge_dir, LoaderKind::Forge);
    assert!(warn_eula.is_valid);
    assert!(warn_eula.warnings.iter().any(|w| w.contains("eula.txt")));

    // set_eula_accepted 原子保留註解更新
    fs::write(
        forge_dir.join("eula.txt"),
        "# Mojang EULA\r\neula=false\r\n",
    )
    .unwrap();
    assert!(!is_eula_accepted(&forge_dir));
    set_eula_accepted(&forge_dir, true).unwrap();
    assert!(is_eula_accepted(&forge_dir));
    let updated_eula = fs::read_to_string(forge_dir.join("eula.txt")).unwrap();
    assert!(updated_eula.contains("# Mojang EULA"));
    assert!(updated_eula.contains("eula=true"));

    // Paper 優先權：同時含 server.jar 與 paper-*.jar 必須偵測為 Paper
    let paper_dir = root.join("PaperWithServerJar");
    fs::create_dir_all(&paper_dir).unwrap();
    fs::write(paper_dir.join("server.jar"), b"jar").unwrap();
    fs::write(paper_dir.join("paper-26.2-12.jar"), b"jar").unwrap();
    let detected = ServerInspector::inspect_directory(&paper_dir);
    assert_eq!(detected.loader_type, LoaderKind::Paper);

    // Paper 以 server.jar 命名且無根目錄 paper-*.jar 時，透過 libraries/io/papermc 仍必偵測為 Paper
    let paper_bundled = root.join("PaperBundled");
    fs::create_dir_all(paper_bundled.join("libraries/io/papermc/paper")).unwrap();
    fs::write(paper_bundled.join("server.jar"), b"jar").unwrap();
    let detected_bundled = ServerInspector::inspect_directory(&paper_bundled);
    assert_eq!(detected_bundled.loader_type, LoaderKind::Paper);

    // EULA 內容檢查
    assert!(!is_eula_accepted(&paper_bundled));
    fs::write(paper_bundled.join("eula.txt"), "#comment\neula=false\n").unwrap();
    assert!(!is_eula_accepted(&paper_bundled));
    fs::write(paper_bundled.join("eula.txt"), "eula=true\r\n").unwrap();
    assert!(is_eula_accepted(&paper_bundled));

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

#[test]
fn integrity_checker_supports_all_six_server_types_across_eras() {
    let root = make_temp_dir("six_loaders_eras");

    // 1. Vanilla < 1.18 fat JAR & 1.18+ bundler（未解壓 -> 警告但有效；已解壓缺檔 -> 無效）
    let van_legacy = root.join("Vanilla112");
    write_test_jar(
        &van_legacy.join("minecraft_server.1.12.2.jar"),
        &[(
            "META-INF/MANIFEST.MF",
            "Manifest-Version: 1.0\r\nMain-Class: net.minecraft.server.MinecraftServer\r\n",
        )],
    );
    let r = ServerIntegrityService::inspect(&van_legacy, LoaderKind::Vanilla);
    assert!(r.is_valid, "{:?}", r.missing_items);

    let van_bundler = root.join("Vanilla26");
    write_test_jar(
        &van_bundler.join("server.jar"),
        &[
            (
                "META-INF/MANIFEST.MF",
                "Manifest-Version: 1.0\r\nMain-Class: net.minecraft.bundler.Main\r\n",
            ),
            (
                "META-INF/versions.list",
                "abc\t26.1\t26.1/server-26.1.jar\n",
            ),
            ("META-INF/libraries.list", "def\tlib\torg/example/lib.jar\n"),
        ],
    );
    let unextracted = ServerIntegrityService::inspect(&van_bundler, LoaderKind::Vanilla);
    assert!(unextracted.is_valid);
    assert!(
        unextracted
            .warnings
            .iter()
            .any(|w| w.contains("尚未首次啟動解壓"))
    );
    fs::create_dir_all(van_bundler.join("versions/26.1")).unwrap();
    fs::write(van_bundler.join("versions/26.1/server-26.1.jar"), b"x").unwrap();
    let partial = ServerIntegrityService::inspect(&van_bundler, LoaderKind::Vanilla);
    assert!(!partial.is_valid);
    fs::create_dir_all(van_bundler.join("libraries/org/example")).unwrap();
    fs::write(van_bundler.join("libraries/org/example/lib.jar"), b"x").unwrap();
    assert!(ServerIntegrityService::inspect(&van_bundler, LoaderKind::Vanilla).is_valid);

    // 2. Paper 26.1+ 目錄標記偵測 + Paper bundler download-context 檢查
    let paper26 = root.join("Paper26World");
    fs::create_dir_all(paper26.join("world/dimensions/minecraft/overworld")).unwrap();
    fs::write(
        paper26.join("world/dimensions/minecraft/overworld/paper-world.yml"),
        "_version: 28\n",
    )
    .unwrap();
    write_test_jar(
        &paper26.join("server.jar"),
        &[
            (
                "META-INF/MANIFEST.MF",
                "Manifest-Version: 1.0\r\nMain-Class: io.papermc.paperclip.Main\r\n",
            ),
            ("META-INF/versions.list", "abc\t26.1\t26.1/paper-26.1.jar\n"),
            (
                "META-INF/download-context",
                "abc\thttps://example.invalid\tmojang_26.1.jar\n",
            ),
        ],
    );
    assert_eq!(
        ServerInspector::inspect_directory(&paper26).loader_type,
        LoaderKind::Paper
    );
    assert!(ServerIntegrityService::inspect(&paper26, LoaderKind::Paper).is_valid);
    fs::create_dir_all(paper26.join("versions/26.1")).unwrap();
    fs::write(paper26.join("versions/26.1/paper-26.1.jar"), b"x").unwrap();
    assert!(!ServerIntegrityService::inspect(&paper26, LoaderKind::Paper).is_valid);
    fs::create_dir_all(paper26.join("cache")).unwrap();
    fs::write(paper26.join("cache/mojang_26.1.jar"), b"x").unwrap();
    assert!(ServerIntegrityService::inspect(&paper26, LoaderKind::Paper).is_valid);

    // 3. Fabric 執行檔啟動器（未解壓 -> 偵測為 Fabric 且有效＋警告；已解壓驗 ../../libraries）
    let fab_exec = root.join("FabricExec");
    write_test_jar(
        &fab_exec.join("server.jar"),
        &[
            (
                "META-INF/MANIFEST.MF",
                "Manifest-Version: 1.0\r\nMain-Class: net.fabricmc.installer.ServerLauncher\r\n",
            ),
            (
                "install.properties",
                "game-version=1.21.4\nfabric-loader-version=0.16.10\n",
            ),
        ],
    );
    assert_eq!(
        ServerInspector::inspect_directory(&fab_exec).loader_type,
        LoaderKind::Fabric
    );
    let fab_unrun = ServerIntegrityService::inspect(&fab_exec, LoaderKind::Fabric);
    assert!(fab_unrun.is_valid);
    assert!(
        fab_unrun
            .warnings
            .iter()
            .any(|w| w.contains("尚未首次啟動解壓"))
    );
    write_test_jar(&fab_exec.join(".fabric/server/1.21.4-server.jar"), &[]);
    write_test_jar(
        &fab_exec.join(".fabric/server/fabric-loader-server-0.16.10-minecraft-1.21.4.jar"),
        &[(
            "META-INF/MANIFEST.MF",
            "Manifest-Version: 1.0\r\nMain-Class: net.fabricmc.loader.impl.launch.server.FabricServerLauncher\r\nClass-Path: ../../libraries/net/fabricmc/fabric-loader/0.16.10/fabric-loader-0.16.10.jar\r\n",
        )],
    );
    assert!(!ServerIntegrityService::inspect(&fab_exec, LoaderKind::Fabric).is_valid);
    fs::create_dir_all(fab_exec.join("libraries/net/fabricmc/fabric-loader/0.16.10")).unwrap();
    fs::write(
        fab_exec.join("libraries/net/fabricmc/fabric-loader/0.16.10/fabric-loader-0.16.10.jar"),
        b"x",
    )
    .unwrap();
    assert!(ServerIntegrityService::inspect(&fab_exec, LoaderKind::Fabric).is_valid);

    // 4. Quilt 手動安裝器（含 MANIFEST Class-Path 路徑逃逸阻擋）
    let quilt = root.join("QuiltSrv");
    fs::create_dir_all(quilt.join("libraries/org/quiltmc/quilt-loader/0.26.0")).unwrap();
    fs::write(
        quilt.join("libraries/org/quiltmc/quilt-loader/0.26.0/quilt-loader-0.26.0.jar"),
        b"x",
    )
    .unwrap();
    write_test_jar(&quilt.join("custom-vanilla.jar"), &[]);
    fs::write(
        quilt.join("quilt-server-launcher.properties"),
        "serverJar=custom-vanilla.jar\n",
    )
    .unwrap();
    write_test_jar(
        &quilt.join("quilt-server-launch.jar"),
        &[(
            "META-INF/MANIFEST.MF",
            "Manifest-Version: 1.0\r\nMain-Class: org.quiltmc.loader.impl.launch.server.QuiltServerLauncher\r\nClass-Path: libraries/org/quiltmc/quilt-loader/0.26.0/quilt-loader-0.26.0.jar\r\n",
        )],
    );
    assert!(ServerIntegrityService::inspect(&quilt, LoaderKind::Quilt).is_valid);
    write_test_jar(
        &quilt.join("quilt-server-launch.jar"),
        &[(
            "META-INF/MANIFEST.MF",
            "Manifest-Version: 1.0\r\nMain-Class: org.quiltmc.loader.impl.launch.server.QuiltServerLauncher\r\nClass-Path: ../escape.jar\r\n",
        )],
    );
    assert!(!ServerIntegrityService::inspect(&quilt, LoaderKind::Quilt).is_valid);

    // 5. Forge 1.12.2 舊版 universal JAR & 1.20.3 shim-only
    let forge_legacy = root.join("Forge112");
    fs::create_dir_all(forge_legacy.join("libraries")).unwrap();
    write_test_jar(
        &forge_legacy.join("forge-1.12.2-14.23.5.2860.jar"),
        &[(
            "META-INF/MANIFEST.MF",
            "Manifest-Version: 1.0\r\nMain-Class: net.minecraft.launchwrapper.Launch\r\n",
        )],
    );
    write_test_jar(&forge_legacy.join("minecraft_server.1.12.2.jar"), &[]);
    assert!(ServerIntegrityService::inspect(&forge_legacy, LoaderKind::Forge).is_valid);

    let forge_shim = root.join("ForgeShim1203");
    fs::create_dir_all(forge_shim.join("libraries/net/minecraftforge/forge/1.20.3-49.0.2"))
        .unwrap();
    write_test_jar(
        &forge_shim.join("forge-1.20.3-49.0.2-shim.jar"),
        &[(
            "META-INF/MANIFEST.MF",
            "Manifest-Version: 1.0\r\nMain-Class: net.minecraftforge.bootstrap.ForgeBootstrap\r\n",
        )],
    );
    assert_eq!(
        ServerInspector::inspect_directory(&forge_shim).loader_type,
        LoaderKind::Forge
    );
    assert!(ServerIntegrityService::inspect(&forge_shim, LoaderKind::Forge).is_valid);

    // Forge win_args.txt 的 -DignoreList=... 結尾含 -shim.jar 不可誤判為缺檔
    let forge_dflag = root.join("ForgeDFlagShim");
    fs::create_dir_all(forge_dflag.join("libraries/net/minecraftforge/forge/1.20.4-49.0.30"))
        .unwrap();
    fs::create_dir_all(forge_dflag.join("libraries/net/minecraft/server/1.20.4")).unwrap();
    fs::write(
        forge_dflag.join("libraries/net/minecraftforge/forge/1.20.4-49.0.30/win_args.txt"),
        "-DignoreList=foo,forge-1.20.4-49.0.30-shim.jar\n",
    )
    .unwrap();
    assert!(ServerIntegrityService::inspect(&forge_dflag, LoaderKind::Forge).is_valid);

    // 6. NeoForge 1.20.1 (net/neoforged/forge) & 26.x (net/neoforged/neoforge + 並存 server.jar)
    let neo_1201 = root.join("NeoForge1201");
    fs::create_dir_all(neo_1201.join("libraries/net/neoforged/forge/1.20.1-47.1.106")).unwrap();
    fs::create_dir_all(neo_1201.join("libraries/net/minecraft/server/1.20.1")).unwrap();
    fs::write(
        neo_1201.join("libraries/net/neoforged/forge/1.20.1-47.1.106/win_args.txt"),
        "-DignoreList=bootstraplauncher\n",
    )
    .unwrap();
    assert_eq!(
        ServerInspector::inspect_directory(&neo_1201).loader_type,
        LoaderKind::NeoForge
    );
    assert!(ServerIntegrityService::inspect(&neo_1201, LoaderKind::NeoForge).is_valid);

    let neo_26 = root.join("NeoForge26");
    fs::create_dir_all(neo_26.join("libraries/net/neoforged/neoforge/26.1.2.99")).unwrap();
    fs::create_dir_all(neo_26.join("libraries/net/minecraft/server/26.1.2")).unwrap();
    fs::write(
        neo_26.join("libraries/net/neoforged/neoforge/26.1.2.99/win_args.txt"),
        "-DignoreList=bootstraplauncher\n",
    )
    .unwrap();
    write_test_jar(&neo_26.join("server.jar"), &[]);
    assert_eq!(
        ServerInspector::inspect_directory(&neo_26).loader_type,
        LoaderKind::NeoForge
    );
    assert!(ServerIntegrityService::inspect(&neo_26, LoaderKind::NeoForge).is_valid);

    let _ = fs::remove_dir_all(&root);
}
