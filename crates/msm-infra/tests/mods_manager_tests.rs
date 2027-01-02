use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;

use msm_infra::mods::{
    DependencyKind, LocalModScanner, ModDependencyPlanner, ModDependencyRef, ModIndexPersistence,
    ModListExportFormat, ModListExporter,
};
use zip::ZipArchive;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

mod common;

fn write_jar(path: &PathBuf, entry_name: &str, content: &str) {
    let mut w = ZipWriter::new(File::create(path).unwrap());
    w.start_file(entry_name, SimpleFileOptions::default())
        .unwrap();
    w.write_all(content.as_bytes()).unwrap();
    w.finish().unwrap();
}

#[test]
fn scans_jars_toggles_enabled_and_exports_four_formats() {
    let temp = common::TempTestDir::new("msm_mods", "scan");
    let root = temp.path();
    let mods_dir = root.join("mods");
    fs::create_dir_all(&mods_dir).unwrap();

    write_jar(
        &mods_dir.join("fabric-api.jar"),
        "fabric.mod.json",
        r#"{"id":"fabric-api","name":"Fabric <API>","version":"0.100.0"}"#,
    );
    write_jar(
        &mods_dir.join("paper-plugin.jar.disabled"),
        "paper-plugin.yml",
        "name: Essentials\nversion: 2.20.1\n",
    );

    let scanned = LocalModScanner::scan_directory(&mods_dir).unwrap();
    assert_eq!(scanned.len(), 2);
    assert!(scanned.iter().any(|m| m.id == "fabric-api" && m.enabled));
    assert!(scanned.iter().any(|m| m.id == "Essentials" && !m.enabled));

    let disabled_path = LocalModScanner::toggle_enabled(&mods_dir.join("fabric-api.jar")).unwrap();
    assert!(disabled_path.to_string_lossy().ends_with(".jar.disabled"));

    let out_txt = root.join("mods.txt");
    let out_json = root.join("mods.json");
    let out_html = root.join("mods.html");
    let out_xlsx = root.join("mods.xlsx");
    ModListExporter::export_with_loader(
        &scanned,
        ModListExportFormat::Txt,
        &out_txt,
        msm_domain::LoaderKind::Unknown,
    )
    .unwrap();
    ModListExporter::export_with_loader(
        &scanned,
        ModListExportFormat::Json,
        &out_json,
        msm_domain::LoaderKind::Unknown,
    )
    .unwrap();
    ModListExporter::export_with_loader(
        &scanned,
        ModListExportFormat::Html,
        &out_html,
        msm_domain::LoaderKind::Unknown,
    )
    .unwrap();
    ModListExporter::export_with_loader(
        &scanned,
        ModListExportFormat::Xlsx,
        &out_xlsx,
        msm_domain::LoaderKind::Unknown,
    )
    .unwrap();

    let txt = fs::read_to_string(&out_txt).unwrap();
    assert!(txt.contains("# Mod List"));
    assert!(txt.contains("[Enabled] Fabric <API> (0.100.0)"));
    assert!(
        fs::read_to_string(&out_json)
            .unwrap()
            .contains("Essentials")
    );
    let html = fs::read_to_string(&out_html).unwrap();
    assert!(html.contains("Fabric &lt;API&gt;"));
    assert!(!html.contains("<API>"));

    let mut xlsx = ZipArchive::new(File::open(&out_xlsx).unwrap()).unwrap();
    assert!(xlsx.by_name("xl/worksheets/sheet1.xml").is_ok());
}

#[test]
fn modcache_and_dependency_planner_work() {
    let temp = common::TempTestDir::new("msm_mods", "cache");
    let root = temp.path();
    let mut cache = ModIndexPersistence::open(root).unwrap();
    let mut meta = BTreeMap::new();
    meta.insert("name".to_owned(), "Sodium".to_owned());
    cache.put_metadata("sodium.jar", meta, 1024, 999);
    cache.put_hash("sodium.jar", "sha512", "abc", 1024, 999);
    cache.save().unwrap();

    let mut reloaded = ModIndexPersistence::open(root).unwrap();
    assert_eq!(
        reloaded.get_hash("sodium.jar", "sha512", 1024, 999),
        Some("abc")
    );
    assert!(
        reloaded
            .get_hash("sodium.jar", "sha512", 2048, 999)
            .is_none()
    );
    reloaded.cleanup_stale(&[]);
    assert!(reloaded.get_metadata("sodium.jar", 1024, 999).is_none());

    let plan = ModDependencyPlanner::plan(
        &["bad-mod".to_owned()],
        &[
            ModDependencyRef {
                project_id: "fabric-api".to_owned(),
                version_id: None,
                dependency_type: DependencyKind::Required,
            },
            ModDependencyRef {
                project_id: "modmenu".to_owned(),
                version_id: None,
                dependency_type: DependencyKind::Optional,
            },
            ModDependencyRef {
                project_id: "bad-mod".to_owned(),
                version_id: None,
                dependency_type: DependencyKind::Incompatible,
            },
        ],
    );
    assert_eq!(plan.required_to_install, vec!["fabric-api"]);
    assert_eq!(plan.optional_suggestions, vec!["modmenu"]);
    assert_eq!(plan.conflicts, vec!["bad-mod"]);
}

#[test]
fn scanner_resolves_forge_jar_version_ignores_dependencies_and_nested_yaml() {
    let temp = common::TempTestDir::new("msm_mods", "toml_yaml");
    let root = temp.path();

    let forge_jar = root.join("create-1.21.jar");
    {
        let f = fs::File::create(&forge_jar).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("META-INF/MANIFEST.MF", opts).unwrap();
        w.write_all(
            b"Manifest-Version: 1.0
Implementation-Version: 6.0.4
",
        )
        .unwrap();
        w.start_file("META-INF/mods.toml", opts).unwrap();
        w.write_all(
            r#"
modLoader="javafml"
loaderVersion="[52,)"
[[mods]]
modId="create" # 主模組 ID
version="${file.jarVersion}" # 由 MANIFEST.MF 取代
displayName="Create"
[[dependencies.create]]
modId="Forge"
version="[52,)"
"#
            .as_bytes(),
        )
        .unwrap();
        w.finish().unwrap();
    }

    let paper_jar = root.join("essentials.jar");
    {
        let f = fs::File::create(&paper_jar).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("plugin.yml", opts).unwrap();
        w.write_all(
            r#"
commands:
  name: nested-should-be-ignored
  version: 0.0.0
name: EssentialsX # 外掛名稱
version: "2.21.0" # 正式版
"#
            .as_bytes(),
        )
        .unwrap();
        w.finish().unwrap();
    }

    let items = LocalModScanner::scan_directory(root).unwrap();
    let forge = items
        .iter()
        .find(|m| m.file_name == "create-1.21.jar")
        .unwrap();
    assert_eq!(forge.id, "create");
    assert_eq!(forge.name, "Create");
    assert_eq!(forge.version, "6.0.4");
    assert_eq!(forge.loader_hint, "Forge");

    let paper = items
        .iter()
        .find(|m| m.file_name == "essentials.jar")
        .unwrap();
    assert_eq!(paper.name, "EssentialsX");
    assert_eq!(paper.version, "2.21.0");
    assert_eq!(paper.loader_hint, "Paper");
}

#[test]
fn modrinth_effective_loaders_unifies_quilt_with_fabric() {
    assert_eq!(
        msm_infra::mods::modrinth::effective_loaders_for_query("quilt"),
        vec!["quilt", "fabric"]
    );
    assert_eq!(
        msm_infra::mods::modrinth::effective_loaders_for_query("Quilt"),
        vec!["quilt", "fabric"]
    );
    assert_eq!(
        msm_infra::mods::modrinth::effective_loaders_for_query("forge"),
        vec!["forge"]
    );
}

#[test]
fn scanner_parses_inline_commented_mods_header_and_top_level_authors() {
    let temp = common::TempTestDir::new("msm_mods", "inline_comment");
    let root = temp.path();
    let jar = root.join("fastfurnace.jar");
    write_jar(
        &jar,
        "META-INF/mods.toml",
        r#"
modLoader="javafml" #mandatory
authors="Shadows_of_Fire" #optional
[[mods]] #mandatory
modId="fastfurnace" #mandatory
version="8.0.2" #mandatory
displayName="FastFurnace" #mandatory
description='''Furnacing things faster, performance-wise'''
"#,
    );
    let items = LocalModScanner::scan_directory(root).unwrap();
    let ff = items
        .iter()
        .find(|m| m.file_name == "fastfurnace.jar")
        .unwrap();
    assert_eq!(ff.id, "fastfurnace");
    assert_eq!(ff.authors, "Shadows_of_Fire");
    assert_eq!(ff.description, "Furnacing things faster, performance-wise");

    {
        use std::os::windows::fs::MetadataExt;
        let attrs = fs::metadata(root.join(".modcache"))
            .unwrap()
            .file_attributes();
        assert_ne!(attrs & 0x2, 0, ".modcache 必須具有 Windows 隱藏屬性");
    }
}

#[test]
fn parse_modrinth_versions_preserves_pinned_dependency_version_id() {
    let json = r#"[
      {
        "id": "v1",
        "project_id": "proj-a",
        "version_number": "1.0.0",
        "name": "A 1.0.0",
        "game_versions": ["1.21"],
        "loaders": ["fabric"],
        "files": [{"url": "https://cdn.modrinth.com/a.jar", "filename": "a.jar", "primary": true, "size": 10}],
        "dependencies": [
          {"project_id": "dep-b", "version_id": "ver-pin-42", "dependency_type": "required"}
        ]
      }
    ]"#;
    let parsed = msm_infra::mods::parse_modrinth_versions(json).expect("parse versions");
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].dependencies.len(), 1);
    assert_eq!(
        parsed[0].dependencies[0].version_id.as_deref(),
        Some("ver-pin-42")
    );
}

#[test]
fn parse_mod_list_file_handles_json_and_txt_exports() {
    let dir = common::TempTestDir::new("msm_mods", "parse_list");
    let mods = vec![
        msm_infra::mods::InstalledModInfo {
            file_name: "sodium.jar.disabled".to_owned(),
            path: dir.path().join("sodium.jar.disabled"),
            enabled: false,
            id: "sodium".to_owned(),
            name: "Sodium".to_owned(),
            version: "0.6.0".to_owned(),
            loader_hint: "Fabric".to_owned(),
            file_size: 1024,
            authors: "jellysquid3".to_owned(),
            description: "Rendering engine".to_owned(),
            minecraft_version: "1.21".to_owned(),
            modified_time: "2026-12-29 12:00".to_owned(),
            embedded_ids: Vec::new(),
        },
        msm_infra::mods::InstalledModInfo {
            file_name: "lithium.jar".to_owned(),
            path: dir.path().join("lithium.jar"),
            enabled: true,
            id: "-".to_owned(),
            name: "Lithium".to_owned(),
            version: "0.14.0".to_owned(),
            loader_hint: "Fabric".to_owned(),
            file_size: 2048,
            authors: "jellysquid3".to_owned(),
            description: "Physics".to_owned(),
            minecraft_version: "1.21".to_owned(),
            modified_time: "2026-12-29 12:00".to_owned(),
            embedded_ids: Vec::new(),
        },
    ];
    let exported_json = dir.path().join("exported.json");
    ModListExporter::export_with_loader(
        &mods,
        ModListExportFormat::Json,
        &exported_json,
        msm_domain::LoaderKind::Fabric,
    )
    .expect("export json");
    let parsed_export = msm_infra::mods::parse_mod_list_file(&exported_json).expect("parse export");
    assert_eq!(parsed_export, vec!["sodium", "Lithium"]);

    let custom_json = dir.path().join("custom.json");
    fs::write(
        &custom_json,
        r#"[
          {"id": "Unknown", "name": "Iris", "filename": "iris.jar.disabled"},
          "sodium.disabled",
          "fabric-api.jar"
        ]"#,
    )
    .expect("write custom json");
    let parsed_custom = msm_infra::mods::parse_mod_list_file(&custom_json).expect("parse custom");
    assert_eq!(parsed_custom, vec!["Iris", "sodium", "fabric-api"]);

    let txt_path = dir.path().join("mods.txt");
    fs::write(
        &txt_path,
        "# 模組清單\r\n\r\n[啟用] Sodium (0.6.0) - by jellysquid3\r\n[停用] Lithium.disabled\r\n",
    )
    .expect("write txt");
    let parsed_txt = msm_infra::mods::parse_mod_list_file(&txt_path).expect("parse txt");
    assert_eq!(parsed_txt, vec!["Sodium", "Lithium"]);
}

#[test]
fn scanner_extracts_forge_minecraft_version_range_from_dependencies() {
    let temp = common::TempTestDir::new("msm_mods", "forge_mc_ver");
    let root = temp.path();
    let jar_path = root.join("sample-forge.jar");
    let toml = r#"
[[mods]]
modId="samplemod"
version="1.2.3"
displayName="Sample Mod"
authors="Tester"
description="Test mod"

[[dependencies.samplemod]]
modId="forge"
mandatory=true
versionRange="[47,)"

[[dependencies.samplemod]]
modId="minecraft"
mandatory=true
versionRange="[1.20.1,1.21)"
"#;
    write_jar(&jar_path, "META-INF/mods.toml", toml);

    let items = LocalModScanner::scan_directory(root).expect("scan forge jar");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].minecraft_version, "[1.20.1,1.21)");
}

#[test]
fn scanner_handles_fabric_array_mc_version_and_toml_multiline_brackets() {
    let temp = common::TempTestDir::new("msm_mods", "fabric_arr_toml_ml");
    let root = temp.path();
    let fabric_jar = root.join("fabric-arr.jar");
    let fabric_json = r#"{
        "schemaVersion": 1,
        "id": "arrmod",
        "name": "Arr Mod",
        "version": "1.0.0",
        "depends": { "minecraft": ["1.20.1", "1.20.2"] }
    }"#;
    write_jar(&fabric_jar, "fabric.mod.json", fabric_json);

    let forge_jar = root.join("forge-ml.jar");
    let forge_toml = r#"
[[mods]]
modId="mlmod"
version="2.0.0"
displayName="ML Mod"
description='''
Example header
[[dependencies.mlmod]]
modId="minecraft"
versionRange="[0.0.0,)"
'''

[[dependencies.mlmod]]
modId="minecraft"
mandatory=true
versionRange="[1.20.1,1.21)"
"#;
    write_jar(&forge_jar, "META-INF/mods.toml", forge_toml);

    let items = LocalModScanner::scan_directory(root).expect("scan jars");
    let fabric = items
        .iter()
        .find(|m| m.id == "arrmod")
        .expect("fabric item");
    assert_eq!(fabric.minecraft_version, "1.20.1 || 1.20.2");
    let forge = items.iter().find(|m| m.id == "mlmod").expect("forge item");
    assert_eq!(forge.minecraft_version, "[1.20.1,1.21)");
}

#[test]
fn recursive_dep_resolution_respects_max_nodes_and_cancel() {
    let client = msm_infra::mods::ModrinthClient::new().expect("create modrinth client");
    let root_ver = msm_infra::mods::ModrinthVersionInfo {
        id: "ver-root".to_owned(),
        project_id: "root-proj".to_owned(),
        name: "Root".to_owned(),
        version_number: "1.0.0".to_owned(),
        version_type: "release".to_owned(),
        game_versions: vec!["1.21.4".to_owned()],
        loaders: vec!["fabric".to_owned()],
        files: Vec::new(),
        dependencies: vec![msm_infra::mods::ModDependencyRef {
            project_id: "dep-a".to_owned(),
            version_id: None,
            dependency_type: msm_infra::mods::DependencyKind::Required,
        }],
    };
    let mut visited = std::collections::HashSet::new();
    let bounded = client.resolve_required_dependencies_recursive_bounded(
        &msm_infra::mods::DependencyResolutionRequest {
            root_project_id: "root-proj",
            root_version: &root_ver,
            loader_slug: "fabric",
            mc_version: "1.21.4",
            max_depth: 3,
            max_nodes: 0,
        },
        &mut visited,
        &|| false,
    );
    assert!(bounded.is_empty());
    assert!(visited.contains("root-proj"));

    let mut visited_cancel = std::collections::HashSet::new();
    let cancelled = client.resolve_required_dependencies_recursive_bounded(
        &msm_infra::mods::DependencyResolutionRequest {
            root_project_id: "root-proj",
            root_version: &root_ver,
            loader_slug: "fabric",
            mc_version: "1.21.4",
            max_depth: 3,
            max_nodes: 64,
        },
        &mut visited_cancel,
        &|| true,
    );
    assert!(cancelled.is_empty());
}

#[test]
fn scanner_extracts_jarjar_embedded_ids_and_modrinth_facets_and_major_jump() {
    use msm_infra::mods::{
        build_modrinth_search_facets, detect_major_version_jump, parse_modrinth_search_hits,
    };
    use std::io::Write as _;

    let temp = common::TempTestDir::new("msm_mods", "jarjar_embed");
    let root = temp.path();
    let jar_path = root.join("create-mock.jar");
    let file = fs::File::create(&jar_path).expect("create jar");
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file("META-INF/mods.toml", opts)
        .expect("start mods.toml");
    zip.write_all(
        b"[[mods]]\nmodId=\"create\"\nversion=\"6.0.8\"\ndisplayName=\"Create\"\ndescription=\"Test\"\n",
    )
    .expect("write mods.toml");
    zip.start_file("META-INF/jarjar/metadata.json", opts)
        .expect("start jarjar metadata");
    zip.write_all(
        br#"{
            "jars": [
                { "identifier": { "group": "com.simibubi", "artifact": "flywheel" } },
                { "identifier": { "group": "io.github", "artifact": "MixinExtras" } }
            ]
        }"#,
    )
    .expect("write jarjar metadata");
    zip.finish().expect("finish jar");

    let items = LocalModScanner::scan_directory(root).expect("scan jar");
    assert_eq!(items.len(), 1);
    assert!(items[0].embedded_ids.contains(&"flywheel".to_owned()));
    assert!(items[0].embedded_ids.contains(&"mixinextras".to_owned()));

    let facets = build_modrinth_search_facets("quilt", "1.20.1", "mod");
    assert!(facets.contains("\"categories:quilt\""));
    assert!(facets.contains("\"categories:fabric\""));
    assert!(facets.contains("\"environment!=client_only\""));
    assert!(facets.contains("\"environment!=singleplayer_only\""));

    assert!(detect_major_version_jump("0.5.1.j", "6.0.8"));
    assert!(detect_major_version_jump("1.9.6", "2.2.0"));
    assert!(!detect_major_version_jump("1.20.1-1.2.5", "1.20.1-1.3.3"));
    assert!(!detect_major_version_jump("2.1.2.7", "2.1.6"));

    let hits = parse_modrinth_search_hits(
        r#"{"hits":[{"project_id":"abc","slug":"test","title":"Test","description":"Desc","server_side":"unsupported"}]}"#,
    )
    .expect("parse hits");
    assert_eq!(hits[0].server_side, "unsupported");
}

#[test]
fn scanning_empty_directory_does_not_create_modcache() {
    let temp = common::TempTestDir::new("msm_mods", "empty_no_cache");
    let root = temp.path();
    let items = LocalModScanner::scan_directory(root).expect("scan empty dir");
    assert!(items.is_empty());
    assert!(!root.join(".modcache").exists());
}

#[test]
fn normalize_display_mc_version_cleans_fabric_trailing_dash_and_falls_back() {
    use msm_infra::mods::exporter::normalize_display_mc_version;

    assert_eq!(
        normalize_display_mc_version("", "3.0.6+mc1.21", "appleskin-fabric-mc1.21-3.0.6.jar"),
        "1.21"
    );
    assert_eq!(
        normalize_display_mc_version("", "3.0.6", "appleskin-fabric-mc1.21.4-3.0.6.jar"),
        "1.21.4"
    );
    assert_eq!(
        normalize_display_mc_version(">=1.21- <1.21.1-", "0.102.0+1.21", "fabric-api.jar"),
        ">=1.21 <1.21.1"
    );
    assert_eq!(
        normalize_display_mc_version("1.21-rc1", "1.0.0", "mod.jar"),
        "1.21-rc1"
    );
    assert_eq!(
        normalize_display_mc_version("1.21 || 1.21.1", "0.15.2", "lithium.jar"),
        "1.21 || 1.21.1"
    );
    assert_eq!(
        normalize_display_mc_version("", "2.1.10", "some-library-2.1.10.jar"),
        ""
    );
}
