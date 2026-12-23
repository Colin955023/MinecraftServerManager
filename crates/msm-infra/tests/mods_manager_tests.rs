use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use msm_infra::mods::{
    DependencyKind, LocalModScanner, ModDependencyPlanner, ModDependencyRef, ModIndexPersistence,
    ModListExportFormat, ModListExporter,
};
use zip::ZipArchive;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("msm_mods_{label}_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_jar(path: &PathBuf, entry_name: &str, content: &str) {
    let mut w = ZipWriter::new(File::create(path).unwrap());
    w.start_file(entry_name, SimpleFileOptions::default())
        .unwrap();
    w.write_all(content.as_bytes()).unwrap();
    w.finish().unwrap();
}

#[test]
fn scans_jars_toggles_enabled_and_exports_four_formats() {
    let root = make_temp_dir("scan");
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

    // 4 格式匯出驗證（含 HTML 轉義與合法 XLSX ZIP 結構）
    let out_txt = root.join("mods.txt");
    let out_json = root.join("mods.json");
    let out_html = root.join("mods.html");
    let out_xlsx = root.join("mods.xlsx");
    ModListExporter::export(&scanned, ModListExportFormat::Txt, &out_txt).unwrap();
    ModListExporter::export(&scanned, ModListExportFormat::Json, &out_json).unwrap();
    ModListExporter::export(&scanned, ModListExportFormat::Html, &out_html).unwrap();
    ModListExporter::export(&scanned, ModListExportFormat::Xlsx, &out_xlsx).unwrap();

    let txt = fs::read_to_string(&out_txt).unwrap();
    assert!(txt.contains("# 模組清單"));
    assert!(txt.contains("[啟用] Fabric <API> (0.100.0)"));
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

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn modcache_and_dependency_planner_work() {
    let root = make_temp_dir("cache");
    let mut cache = ModIndexPersistence::open(&root).unwrap();
    let mut meta = BTreeMap::new();
    meta.insert("name".to_owned(), "Sodium".to_owned());
    cache.put_metadata("sodium.jar", meta, 1024, 999);
    cache.put_hash("sodium.jar", "sha512", "abc", 1024, 999);
    cache.save().unwrap();

    let mut reloaded = ModIndexPersistence::open(&root).unwrap();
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
                dependency_type: DependencyKind::Required,
            },
            ModDependencyRef {
                project_id: "modmenu".to_owned(),
                dependency_type: DependencyKind::Optional,
            },
            ModDependencyRef {
                project_id: "bad-mod".to_owned(),
                dependency_type: DependencyKind::Incompatible,
            },
        ],
    );
    assert_eq!(plan.required_to_install, vec!["fabric-api"]);
    assert_eq!(plan.optional_suggestions, vec!["modmenu"]);
    assert_eq!(plan.conflicts, vec!["bad-mod"]);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn scanner_resolves_forge_jar_version_ignores_dependencies_and_nested_yaml() {
    let root = make_temp_dir("toml_yaml");

    // Forge mods.toml 使用 ${file.jarVersion} 並含 [[dependencies]] 與行尾註解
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

    // Paper plugin.yml 含巢狀 commands.name 與行尾註解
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

    let items = LocalModScanner::scan_directory(&root).unwrap();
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

    let _ = fs::remove_dir_all(&root);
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
