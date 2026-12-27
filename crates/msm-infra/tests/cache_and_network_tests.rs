use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use msm_core::{
    CoreResult, ProcessInspectorPort, ProcessResourceSnapshot, ProcessStartTimeStatus,
    RunningServerRegistryPort, TrackedServerProcess,
};
use msm_domain::LoaderKind;
use msm_infra::config::RunningServerRegistry;
use msm_infra::loaders::java_requirement::{
    MinecraftJavaRequirementService, parse_java_major_from_version_json,
    parse_manifest_release_urls,
};
use msm_infra::loaders::parsers::{
    derive_mc_version_from_neoforge, filter_neoforge_for_mc, is_neoforge_compatible,
    neoforge_mc_versions, parse_fabric_game_versions, parse_fabric_loader_versions,
    parse_forge_loader_entries, parse_forge_mc_versions, parse_maven_metadata_release,
    parse_neoforge_versions, parse_paper_builds, parse_paper_fill_v3_builds, parse_paper_versions,
    select_neoforge_compact_entries,
};
use msm_infra::loaders::version_cache::{
    CachedLoaderVersion, compare_version_desc, consolidate_all_legacy_loader_caches,
    format_loader_version_display, has_official_server_jar, is_official_release_version,
    mc_versions_cache_path, read_loader_build_entries_memory, read_loader_build_entries_stale,
    read_mc_versions_cache, strip_loader_version_label, unified_loader_builds_cache_path,
    write_loader_build_entries_memory, write_mc_versions_cache,
};
use msm_infra::mods::modrinth::{
    DependencyKind, build_modrinth_search_facets, detect_major_version_jump,
    effective_loaders_for_query, parse_modrinth_search_hits, parse_modrinth_versions,
};
use msm_infra::network::{NetworkFilterMode, mask_address, mask_ipv4};
use msm_infra::servers::inspector::detect_minecraft_version;
use msm_infra::servers::{
    MrpackPackageReader, ServerInspector, calculate_directory_size_bytes, format_size_bytes,
};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

mod common;

fn make_temp_dir(label: &str) -> PathBuf {
    common::make_temp_dir("msm_cache_net", label)
}

#[test]
fn version_cache_helpers_roundtrip_and_filtering() {
    assert_eq!(compare_version_desc("1.21.4", "1.20.1"), Ordering::Less);
    assert_eq!(compare_version_desc("100", "20"), Ordering::Less);
    assert!(is_official_release_version("1.21.4"));
    assert!(is_official_release_version("26.1"));
    assert!(!is_official_release_version("24w44a"));
    assert!(!is_official_release_version("1.21.4-rc1"));
    assert!(!is_official_release_version(""));
    assert!(!has_official_server_jar("1.2.4"));
    assert!(has_official_server_jar("1.2.5"));
    assert!(has_official_server_jar("1.21.4"));
    assert!(has_official_server_jar("26.1"));

    let entry = CachedLoaderVersion {
        version: "47.2.0".to_owned(),
        url: None,
        stable: true,
        build: None,
        sha256: None,
        minecraft_version: Some("1.20.1".to_owned()),
        java_major: Some(17),
        channel: Some("recommended".to_owned()),
    };
    let display = format_loader_version_display(&entry);
    assert_eq!(display, "47.2.0（建議）");
    assert_eq!(strip_loader_version_label(&display), "47.2.0");
    assert_eq!(strip_loader_version_label(" 0.16.10 "), "0.16.10");

    let dir = make_temp_dir("vc_roundtrip");
    write_mc_versions_cache(
        &dir,
        LoaderKind::Paper,
        &[
            CachedLoaderVersion {
                version: "1.20.4".to_owned(),
                url: None,
                stable: true,
                build: None,
                sha256: None,
                minecraft_version: None,
                java_major: None,
                channel: None,
            },
            entry.clone(),
            entry,
        ],
    );
    assert!(mc_versions_cache_path(&dir, LoaderKind::Paper).is_file());
    let loaded = read_mc_versions_cache(&dir, LoaderKind::Paper, false).expect("fresh cache");
    assert_eq!(loaded.len(), 2);

    // Fabric 跨 MC 版本通用快取
    let make_entry = |ver: &str| CachedLoaderVersion {
        version: ver.to_owned(),
        url: None,
        stable: true,
        build: None,
        sha256: None,
        minecraft_version: None,
        java_major: None,
        channel: None,
    };
    write_loader_build_entries_memory(
        &dir,
        LoaderKind::Fabric,
        "1.21.4",
        &[make_entry("0.16.9"), make_entry("0.16.10")],
    );
    let fab: Vec<String> = read_loader_build_entries_memory(&dir, LoaderKind::Fabric, "1.20.1")
        .expect("universal fabric cache hit")
        .into_iter()
        .map(|e| e.version)
        .collect();
    assert_eq!(fab, vec!["0.16.10", "0.16.9"]);

    // Paper 依 MC 版本分開快取
    write_loader_build_entries_memory(&dir, LoaderKind::Paper, "1.21.4", &[make_entry("120")]);
    assert!(read_loader_build_entries_memory(&dir, LoaderKind::Paper, "1.20.1").is_none());
    let stale = read_loader_build_entries_stale(&dir, LoaderKind::Paper, "1.21.4")
        .expect("stale paper cache");
    assert_eq!(stale[0].version, "120");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn version_cache_migration_consolidates_legacy_files_and_flattens_fabric() {
    let dir = make_temp_dir("vc_migrate");
    // 形式 A：舊版 schema v2 單一載入器合併檔（Fabric）
    let legacy_fabric = serde_json::json!({
        "schema_version": 2,
        "loader": "fabric",
        "by_mc_version": {
            "1.20.1": {
                "updated_at_epoch_secs": 1_700_000_000u64,
                "versions": [
                    { "version": "0.15.11", "stable": true, "minecraft_version": "1.20.1" },
                    { "version": "0.16.5", "stable": true, "minecraft_version": "1.20.1" }
                ]
            }
        }
    });
    let legacy_a = dir.join("fabric_builds_cache.json");
    fs::write(&legacy_a, serde_json::to_vec(&legacy_fabric).unwrap()).unwrap();

    // 形式 B：更早期分散檔 loader_builds_paper_1.21.4.json
    let legacy_b = dir.join("loader_builds_paper_1.21.4.json");
    fs::write(
        &legacy_b,
        r#"[{"version":"101","stable":true},{"version":"105","stable":true}]"#,
    )
    .unwrap();

    consolidate_all_legacy_loader_caches(&dir);
    let unified_path = unified_loader_builds_cache_path(&dir);
    assert!(unified_path.is_file());
    assert!(!legacy_a.exists());
    assert!(!legacy_b.exists());

    let text = fs::read_to_string(&unified_path).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let fab_vers = json["universal"]["fabric"]["versions"]
        .as_array()
        .expect("fabric flattened to universal");
    assert_eq!(fab_vers.len(), 2);
    assert!(fab_vers[0]["minecraft_version"].is_null());
    let paper_vers = json["by_mc_version"]["paper"]["1.21.4"]["versions"]
        .as_array()
        .expect("paper bucket preserved");
    assert_eq!(paper_vers[0]["version"].as_str(), Some("105"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn network_filter_and_masking_helpers_behave_safely() {
    assert_eq!(NetworkFilterMode::from_index(0), NetworkFilterMode::Auto);
    assert_eq!(NetworkFilterMode::from_index(1), NetworkFilterMode::VpnOnly);
    assert_eq!(
        NetworkFilterMode::from_index(2),
        NetworkFilterMode::PublicOnly
    );
    assert_eq!(NetworkFilterMode::from_index(3), NetworkFilterMode::LanOnly);
    assert_eq!(NetworkFilterMode::from_index(99), NetworkFilterMode::Auto);
    assert_eq!(mask_ipv4("203.0.113.42"), "•••.•••.•••.42");
    assert_eq!(mask_ipv4("not-an-ip"), "•••.•••.•••.•••");
    assert_eq!(mask_address(" 192.168.1.9 "), "•••.•••.•••.9");
    assert_eq!(mask_address("abc"), "••••");
    assert_eq!(mask_address("play.example.com"), "••••.com");
}

#[test]
fn mrpack_manifest_validation_and_override_extraction_edge_cases() {
    assert!(MrpackPackageReader::parse_manifest_json("not json").is_err());
    assert!(MrpackPackageReader::parse_manifest_json(r#"{"formatVersion":2}"#).is_err());
    assert!(
        MrpackPackageReader::parse_manifest_json(
            r#"{"formatVersion":1,"game":"other","dependencies":{"minecraft":"1.21.4"}}"#
        )
        .is_err()
    );
    assert!(
        MrpackPackageReader::parse_manifest_json(
            r#"{"formatVersion":1,"game":"minecraft","dependencies":{}}"#
        )
        .is_err()
    );

    let sha = "a".repeat(128);
    let untrusted = format!(
        r#"{{"formatVersion":1,"game":"minecraft","dependencies":{{"minecraft":"1.21.4"}},"files":[{{"path":"mods/a.jar","hashes":{{"sha512":"{sha}"}},"downloads":["https://evil.example/a.jar"]}}]}}"#
    );
    assert!(MrpackPackageReader::parse_manifest_json(&untrusted).is_err());

    let bad_sha = r#"{"formatVersion":1,"game":"minecraft","dependencies":{"minecraft":"1.21.4"},"files":[{"path":"mods/a.jar","hashes":{"sha512":"1234"},"downloads":["https://cdn.modrinth.com/a.jar"]}]}"#;
    assert!(MrpackPackageReader::parse_manifest_json(bad_sha).is_err());

    let valid_with_client_only = format!(
        r#"{{"formatVersion":1,"game":"minecraft","name":"Pack","dependencies":{{"minecraft":"1.21.4","fabric-loader":"0.16.0"}},"files":[{{"path":"mods/client.jar","env":{{"server":"unsupported"}},"hashes":{{"sha512":"{sha}"}},"downloads":["https://cdn.modrinth.com/c.jar"]}},{{"path":"mods/srv.jar","hashes":{{"sha512":"{sha}"}},"downloads":["https://cdn.modrinth.com/s.jar"],"fileSize":42}}]}}"#
    );
    let manifest = MrpackPackageReader::parse_manifest_json(&valid_with_client_only).unwrap();
    assert_eq!(manifest.files.len(), 1);
    assert_eq!(manifest.files[0].path, "mods/srv.jar");

    // overrides 與 server-overrides 解壓縮 + 原子覆蓋既有檔案
    let dir = make_temp_dir("mrpack_ext");
    let mrpack_path = dir.join("pack.mrpack");
    let srv_dir = dir.join("srv");
    fs::create_dir_all(srv_dir.join("config")).unwrap();
    fs::write(srv_dir.join("config/a.txt"), b"old").unwrap();
    {
        let mut zip = ZipWriter::new(File::create(&mrpack_path).unwrap());
        let opts = SimpleFileOptions::default();
        zip.start_file("modrinth.index.json", opts).unwrap();
        zip.write_all(valid_with_client_only.as_bytes()).unwrap();
        zip.start_file("overrides/config/a.txt", opts).unwrap();
        zip.write_all(b"new-a").unwrap();
        zip.start_file("server-overrides/config/b.txt", opts)
            .unwrap();
        zip.write_all(b"new-b").unwrap();
        zip.finish().unwrap();
    }
    let count = MrpackPackageReader::extract_overrides(&mrpack_path, &srv_dir).unwrap();
    assert_eq!(count, 2);
    assert_eq!(
        fs::read_to_string(srv_dir.join("config/a.txt")).unwrap(),
        "new-a"
    );
    assert_eq!(
        fs::read_to_string(srv_dir.join("config/b.txt")).unwrap(),
        "new-b"
    );

    // 拒絕覆寫受保護核心 JAR
    let bad_pack = dir.join("bad.mrpack");
    {
        let mut zip = ZipWriter::new(File::create(&bad_pack).unwrap());
        let opts = SimpleFileOptions::default();
        zip.start_file("modrinth.index.json", opts).unwrap();
        zip.write_all(valid_with_client_only.as_bytes()).unwrap();
        zip.start_file("overrides/fabric-server-launch.jar", opts)
            .unwrap();
        zip.write_all(b"evil").unwrap();
        zip.finish().unwrap();
    }
    assert!(MrpackPackageReader::extract_overrides(&bad_pack, &srv_dir).is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn java_requirement_parsing_and_cache_persistence() {
    assert_eq!(
        parse_java_major_from_version_json(r#"{"javaVersion":{"majorVersion":21}}"#).unwrap(),
        21
    );
    assert_eq!(parse_java_major_from_version_json(r#"{}"#).unwrap(), 8);
    assert!(parse_java_major_from_version_json("bad").is_err());

    let manifest = r#"{"versions":[{"id":"1.21.4","type":"release","url":"https://piston-meta.mojang.com/v1/a.json"},{"id":"25w02a","type":"snapshot","url":"https://piston-meta.mojang.com/v1/b.json"}]}"#;
    let urls = parse_manifest_release_urls(manifest).unwrap();
    assert_eq!(urls.len(), 1);
    assert!(urls.contains_key("1.21.4"));

    let dir = make_temp_dir("java_req");
    let svc = MinecraftJavaRequirementService::new(&dir);
    assert_eq!(
        svc.record_from_version_json("1.20.4", r#"{"javaVersion":{"majorVersion":17}}"#)
            .unwrap(),
        17
    );
    assert_eq!(svc.get_cached_only("1.20.4"), Some(17));
    assert_eq!(svc.load_cache().unwrap().get("1.20.4"), Some(&17));
    assert!(svc.get_cached_only("").is_none());
    assert!(svc.resolve_required_major("").is_err());

    // 舊版格式 + UTF-8 BOM 向下相容解析與無效版本過濾
    let mut bom_payload = vec![0xEF, 0xBB, 0xBF];
    bom_payload.extend_from_slice(br#"{"requirements":{"1.20.1":"17","1.16.5":8,"legacy":7}}"#);
    let java_req_cache_path = dir.join(msm_infra::loaders::JAVA_REQUIREMENTS_CACHE_FILE);
    fs::write(&java_req_cache_path, bom_payload).unwrap();
    let migrated = svc.load_cache().unwrap();
    assert_eq!(migrated.get("1.20.1"), Some(&17));
    assert_eq!(migrated.get("1.16.5"), Some(&8));
    assert!(!migrated.contains_key("legacy"));

    // 快取檔刪除後應清空行程內狀態
    fs::remove_file(&java_req_cache_path).unwrap();
    assert!(svc.load_cache().unwrap().is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn modrinth_parsers_facets_and_major_jump_detection() {
    assert!(parse_modrinth_search_hits("not-json").is_err());
    assert!(parse_modrinth_search_hits(r#"{}"#).is_err());
    let hits = parse_modrinth_search_hits(
        r#"{"hits":[
            {"slug":"no-id"},
            {"project_id":"AANobbMI","slug":"sodium","title":"Sodium","description":"Fast","author":"jellysquid3","downloads":123,"server_side":"unsupported"},
            {"project_id":"only-id"}
        ]}"#,
    )
    .unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].project_id, "AANobbMI");
    assert_eq!(hits[0].downloads, 123);
    assert_eq!(hits[1].title, "only-id");
    assert_eq!(hits[1].slug, "only-id");

    assert!(parse_modrinth_versions("not-json").is_err());
    let versions = parse_modrinth_versions(
        r#"[
            {"id":"skip-empty","files":[]},
            {
                "id":"v1","project_id":"p1","version_number":"1.0.0","name":"Release 1.0",
                "game_versions":["1.21.4"],"loaders":["fabric"],
                "files":[{"filename":"mod.jar","url":"https://cdn.modrinth.com/mod.jar","hashes":{"sha512":"abcd"},"size":512,"primary":true}],
                "dependencies":[
                    {"project_id":"d1","version_id":" dv1 ","dependency_type":"required"},
                    {"project_id":"d2","dependency_type":"optional"},
                    {"project_id":"d3","dependency_type":"incompatible"},
                    {"project_id":"d4","dependency_type":"embedded"},
                    {"project_id":"d5","dependency_type":"unknown"}
                ]
            }
        ]"#,
    )
    .unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].files[0].sha512.as_deref(), Some("abcd"));
    assert_eq!(versions[0].dependencies.len(), 4);
    assert_eq!(
        versions[0].dependencies[0].version_id.as_deref(),
        Some("dv1")
    );
    assert!(matches!(
        versions[0].dependencies[0].dependency_type,
        DependencyKind::Required
    ));
    assert!(matches!(
        versions[0].dependencies[1].dependency_type,
        DependencyKind::Optional
    ));
    assert!(matches!(
        versions[0].dependencies[2].dependency_type,
        DependencyKind::Incompatible
    ));
    assert!(matches!(
        versions[0].dependencies[3].dependency_type,
        DependencyKind::Embedded
    ));

    assert_eq!(
        effective_loaders_for_query("Quilt"),
        vec!["quilt", "fabric"]
    );
    assert_eq!(effective_loaders_for_query("fabric"), vec!["fabric"]);
    assert_eq!(effective_loaders_for_query("forge"), vec!["forge"]);
    assert_eq!(effective_loaders_for_query("neoforge"), vec!["neoforge"]);
    assert_eq!(effective_loaders_for_query("paper"), vec!["paper"]);
    assert_eq!(effective_loaders_for_query("spigot"), vec!["spigot"]);
    assert_eq!(effective_loaders_for_query("purpur"), vec!["purpur"]);
    assert_eq!(effective_loaders_for_query("velocity"), vec!["velocity"]);
    assert_eq!(effective_loaders_for_query("waterfall"), vec!["waterfall"]);
    assert_eq!(
        effective_loaders_for_query("bungeecord"),
        vec!["bungeecord"]
    );
    assert!(effective_loaders_for_query("").is_empty());
    assert!(effective_loaders_for_query("customloader").is_empty());

    let mod_facets = build_modrinth_search_facets("quilt", "1.21.4", "mod");
    assert!(mod_facets.contains(r#"["categories:quilt","categories:fabric"]"#));
    assert!(mod_facets.contains(r#"["versions:1.21.4"]"#));
    assert!(mod_facets.contains(r#"["environment!=client_only"]"#));
    let plugin_facets = build_modrinth_search_facets("custom", "1.21.4", "plugin");
    assert!(plugin_facets.contains(r#"["categories:custom"]"#));
    assert!(!plugin_facets.contains("environment!=client_only"));

    assert!(detect_major_version_jump(
        "mc1.20.1-1.2.3",
        "mc1.20.1-2.0.0"
    ));
    assert!(detect_major_version_jump(
        "1.20.1-forge-3.0.0",
        "1.20.1-forge-4.0.0"
    ));
    assert!(!detect_major_version_jump("v1.2.0", "v1.9.0"));
    assert!(!detect_major_version_jump("alpha", "2.0.0"));
}

#[test]
fn loader_json_and_maven_xml_parsers_cover_all_five_loaders() {
    // Paper（Fill v3 群組與舊版陣列）
    let paper_v3 = r#"{"versions":{"1.21":["1.21.4","1.21.1","1.21.4-rc1"],"1.20":["1.20.6"]}}"#;
    assert_eq!(
        parse_paper_versions(paper_v3).unwrap(),
        vec!["1.21.4", "1.21.1", "1.20.6"]
    );
    let paper_v2 = r#"{"versions":["1.20.4","1.20.1","1.20.4"]}"#;
    assert_eq!(
        parse_paper_versions(paper_v2).unwrap(),
        vec!["1.20.4", "1.20.1"]
    );
    assert!(parse_paper_versions(r#"{"versions":42}"#).is_err());

    let fill_builds = r#"[
        {"id":10,"channel":"EXPERIMENTAL","downloads":{"server:application":{"url":"https://fill-data.papermc.io/10.jar"}}},
        {"id":12,"channel":"STABLE","downloads":{"server:default":{"url":"https://fill-data.papermc.io/12.jar","checksums":{"sha256":"abc"}}}},
        {"id":15,"channel":"STABLE","downloads":{"server:application":{"url":"https://fill-data.papermc.io/15.jar","checksums":{"sha256":"def"}}}},
        {"id":16,"channel":"STABLE","downloads":{}}
    ]"#;
    let parsed_fill = parse_paper_fill_v3_builds(fill_builds).unwrap();
    assert_eq!(parsed_fill.len(), 2);
    assert_eq!(parsed_fill[0].build_id, "15");
    assert_eq!(parsed_fill[0].sha256.as_deref(), Some("def"));
    assert_eq!(parse_paper_builds(fill_builds).unwrap(), vec!["15", "12"]);
    assert_eq!(
        parse_paper_builds(r#"{"builds":[100,101,"102"]}"#).unwrap(),
        vec!["102", "101", "100"]
    );

    // Fabric / Quilt
    let fab_games = r#"[{"version":"1.21.4","stable":true},{"version":"25w02a","stable":false},{"version":"1.20.1","stable":true}]"#;
    assert_eq!(
        parse_fabric_game_versions(fab_games).unwrap(),
        vec!["1.21.4", "1.20.1"]
    );
    let fab_loaders = r#"[
        {"loader":{"version":"0.16.10","stable":true}},
        {"loader":{"version":"0.17.0-beta.1","stable":false}},
        {"version":"0.16.9","stable":true}
    ]"#;
    assert_eq!(
        parse_fabric_loader_versions(fab_loaders).unwrap(),
        vec!["0.16.10", "0.16.9"]
    );
    let fab_unstable_only = r#"[{"version":"0.17.0-beta.1","stable":false}]"#;
    assert_eq!(
        parse_fabric_loader_versions(fab_unstable_only).unwrap(),
        vec!["0.17.0-beta.1"]
    );

    // Forge promotions & Maven XML
    let forge_promos = r#"{"promos":{"1.20.1-recommended":"47.3.0","1.20.1-latest":"47.3.0","1.21.4-recommended":"54.0.0","1.21.4-latest":"54.0.10","1.19.4-recommended":"45.1.0","1.18.2-latest":"40.2.21"}}"#;
    assert_eq!(
        parse_forge_mc_versions(forge_promos).unwrap(),
        vec!["1.21.4", "1.20.1", "1.19.4", "1.18.2"]
    );
    let e_same = parse_forge_loader_entries(forge_promos, "1.20.1").unwrap();
    assert_eq!(e_same[0].version, "47.3.0");
    assert_eq!(e_same[0].channel.as_deref(), Some("recommended+latest"));
    let e_diff = parse_forge_loader_entries(forge_promos, "1.21.4").unwrap();
    assert_eq!(e_diff.len(), 2);
    assert_eq!(e_diff[0].channel.as_deref(), Some("recommended"));
    assert_eq!(e_diff[1].channel.as_deref(), Some("latest"));
    assert_eq!(
        parse_forge_loader_entries(forge_promos, "1.19.4").unwrap()[0]
            .channel
            .as_deref(),
        Some("recommended")
    );
    assert_eq!(
        parse_forge_loader_entries(forge_promos, "1.18.2").unwrap()[0]
            .channel
            .as_deref(),
        Some("latest")
    );
    assert!(
        parse_forge_loader_entries(forge_promos, "1.12.2")
            .unwrap()
            .is_empty()
    );

    let maven_xml = "<metadata><versioning><release>1.21.4-54.0.10</release><versions><version>1.20.1-47.3.0</version><version>1.20.1-47.3.1-beta</version><version>1.21.4-54.0.1</version><version>1.21.4-54.0.2</version><version>1.21.4-54.0.3</version><version>1.21.4-54.0.4</version><version>1.21.4-54.0.5</version></versions></versioning></metadata>";
    assert_eq!(
        parse_maven_metadata_release(maven_xml).as_deref(),
        Some("1.21.4-54.0.10")
    );

    // NeoForge
    let neo = parse_neoforge_versions(
        r#"{"versions":["47.1.106","20.4.230","21.0.140","21.1.100","21.1.101-beta","21.1.102-beta","21.1.103-beta","21.1.104-beta","26.1.0.1"]}"#,
    )
    .unwrap();
    assert_eq!(neo[0], "26.1.0.1");
    assert!(is_neoforge_compatible("1.20.1"));
    assert!(is_neoforge_compatible("26.1"));
    assert!(!is_neoforge_compatible("1.20"));
    assert!(!is_neoforge_compatible(""));
    assert_eq!(
        derive_mc_version_from_neoforge("47.1.106").as_deref(),
        Some("1.20.1")
    );
    assert_eq!(
        derive_mc_version_from_neoforge("21.0.140").as_deref(),
        Some("1.21")
    );
    assert_eq!(
        derive_mc_version_from_neoforge("21.1.100").as_deref(),
        Some("1.21.1")
    );
    assert_eq!(
        derive_mc_version_from_neoforge("26.1.0.1").as_deref(),
        Some("26.1")
    );
    assert!(derive_mc_version_from_neoforge("bad").is_none());
    assert_eq!(
        neoforge_mc_versions(&neo),
        vec!["26.1", "1.21.1", "1.21", "1.20.4", "1.20.1"]
    );
    assert!(filter_neoforge_for_mc(&neo, "1.19.4").is_empty());
    let compact = select_neoforge_compact_entries(&neo, "1.21.1");
    assert_eq!(compact.len(), 4);
    assert_eq!(compact[0].version, "21.1.100");
    assert_eq!(compact[0].channel.as_deref(), Some("stable"));
    assert_eq!(compact[1].channel.as_deref(), Some("prerelease"));
}

#[test]
fn server_inspector_detects_loaders_versions_sizes_and_scans_root() {
    assert_eq!(format_size_bytes(512), "512 B");
    assert_eq!(format_size_bytes(2048), "2.0 KB");
    assert_eq!(format_size_bytes(3 * 1024 * 1024), "3.0 MB");
    assert_eq!(format_size_bytes(2 * 1024 * 1024 * 1024), "2.00 GB");

    let root = make_temp_dir("srv_inspect");

    // 1. Paper server.jar（內含 META-INF/main-class -> paperclip）與 logs/latest.log 版本推斷
    let paper_dir = root.join("PaperSrv");
    fs::create_dir_all(paper_dir.join("logs")).unwrap();
    {
        let mut zip = ZipWriter::new(File::create(paper_dir.join("server.jar")).unwrap());
        let opts = SimpleFileOptions::default();
        zip.start_file("META-INF/main-class", opts).unwrap();
        zip.write_all(b"io.papermc.paperclip.Main").unwrap();
        zip.finish().unwrap();
    }
    fs::write(
        paper_dir.join("logs/latest.log"),
        "[12:00:00 INFO]: Starting minecraft server version 1.21.4\n",
    )
    .unwrap();
    let paper_info = ServerInspector::inspect_directory(&paper_dir);
    assert_eq!(paper_info.loader_type, LoaderKind::Paper);
    assert_eq!(paper_info.minecraft_version.as_deref(), Some("1.21.4"));
    assert!(calculate_directory_size_bytes(&paper_dir) > 0);

    // 2. Paper versions/paper-1.20.6.jar 與 bukkit.yml 特徵
    let paper_alt = root.join("PaperAlt");
    fs::create_dir_all(paper_alt.join("versions/1.20.6")).unwrap();
    fs::write(paper_alt.join("versions/1.20.6/paper-1.20.6.jar"), b"stub").unwrap();
    fs::write(paper_alt.join("bukkit.yml"), b"settings: {}").unwrap();
    assert_eq!(
        ServerInspector::inspect_directory(&paper_alt).loader_type,
        LoaderKind::Paper
    );
    assert_eq!(
        detect_minecraft_version(&paper_alt).as_deref(),
        Some("1.20.6")
    );

    // 3. libraries/net/minecraftforge/forge/<ver> 版本推斷 + 其他 JAR 名稱辨識
    let forge_dir = root.join("ForgeSrv");
    fs::create_dir_all(forge_dir.join("libraries/net/minecraftforge/forge/1.20.1-47.2.0")).unwrap();
    assert_eq!(
        detect_minecraft_version(&forge_dir).as_deref(),
        Some("1.20.1")
    );
    assert_eq!(
        ServerInspector::inspect_directory(&forge_dir).loader_type,
        LoaderKind::Forge
    );

    let fabric_dir = root.join("FabricSrv");
    fs::create_dir_all(&fabric_dir).unwrap();
    fs::write(fabric_dir.join("fabric-server-launch.jar"), b"stub").unwrap();
    assert_eq!(
        ServerInspector::inspect_directory(&fabric_dir).loader_type,
        LoaderKind::Fabric
    );

    let quilt_dir = root.join("QuiltSrv");
    fs::create_dir_all(&quilt_dir).unwrap();
    fs::write(quilt_dir.join("quilt-server-launch.jar"), b"stub").unwrap();
    assert_eq!(
        ServerInspector::inspect_directory(&quilt_dir).loader_type,
        LoaderKind::Quilt
    );

    let vanilla_dir = root.join("VanillaSrv");
    fs::create_dir_all(&vanilla_dir).unwrap();
    fs::write(vanilla_dir.join("server.jar"), b"plain").unwrap();
    assert_eq!(
        ServerInspector::inspect_directory(&vanilla_dir).loader_type,
        LoaderKind::Vanilla
    );

    // 無效目錄與隱藏資料夾應略過
    fs::create_dir_all(root.join("EmptyFolder")).unwrap();
    fs::create_dir_all(root.join(".hidden")).unwrap();
    fs::create_dir_all(root.join("bad name!")).unwrap();

    // 首次掃描補登有效伺服器，二次掃描辨識為已納管
    let first = ServerInspector::scan_servers_root(&root).unwrap();
    assert_eq!(first.already_managed, 0);
    assert!(first.newly_added.contains(&"PaperSrv".to_owned()));
    assert!(first.newly_added.contains(&"VanillaSrv".to_owned()));
    assert!(first.skipped.iter().any(|s| s.contains("EmptyFolder")));
    assert!(first.skipped.iter().any(|s| s.contains("bad name!")));

    let second = ServerInspector::scan_servers_root(&root).unwrap();
    assert_eq!(second.already_managed, first.newly_added.len());
    assert!(second.newly_added.is_empty());

    assert!(
        ServerInspector::scan_servers_root(&root.join("nonexistent"))
            .unwrap()
            .newly_added
            .is_empty()
    );
    let _ = fs::remove_dir_all(&root);
}

struct FakeProcessInspector {
    statuses: Mutex<HashMap<u32, ProcessStartTimeStatus>>,
    killed: Mutex<Vec<u32>>,
}

impl FakeProcessInspector {
    fn new(entries: Vec<(u32, ProcessStartTimeStatus)>) -> Self {
        Self {
            statuses: Mutex::new(entries.into_iter().collect()),
            killed: Mutex::new(Vec::new()),
        }
    }
}

impl ProcessInspectorPort for FakeProcessInspector {
    fn query_start_time(&self, pid: u32) -> ProcessStartTimeStatus {
        self.statuses
            .lock()
            .unwrap()
            .get(&pid)
            .cloned()
            .unwrap_or(ProcessStartTimeStatus::NotFound)
    }

    fn query_resources(&self, _pid: u32) -> CoreResult<ProcessResourceSnapshot> {
        Ok(ProcessResourceSnapshot::default())
    }

    fn kill_process_tree(
        &self,
        pid: u32,
        _expected_start_ticks: i64,
        _tolerance_ticks: i64,
    ) -> CoreResult<bool> {
        self.killed.lock().unwrap().push(pid);
        Ok(true)
    }
}

#[test]
fn running_server_registry_tracks_orphans_and_termination() {
    let dir = make_temp_dir("run_reg");
    let inspector = Arc::new(FakeProcessInspector::new(vec![
        (100, ProcessStartTimeStatus::Found(50_000_000)),
        (200, ProcessStartTimeStatus::Found(80_000_000)),
        (300, ProcessStartTimeStatus::AccessDenied),
    ]));
    let reg = RunningServerRegistry::new(&dir, inspector.clone());
    assert!(reg.find_orphans().unwrap().is_empty());

    // 記錄執行中行程並切換 live_backup_active 旗標
    reg.record("Alpha", 100).unwrap();
    reg.record("MissingPid", 999).unwrap();
    reg.set_live_backup_active("Alpha", true).unwrap();
    reg.set_live_backup_active("Alpha", true).unwrap();
    reg.set_live_backup_active("NoSuch", true).unwrap();
    let reg_path = dir.join(RunningServerRegistry::FILE_NAME);
    assert!(reg_path.is_file());

    // 模擬另一次啟動：寫入存活、已退出與存取被拒三筆遺留紀錄
    let seeded = [
        TrackedServerProcess {
            server_name: "Alpha".to_owned(),
            pid: 100,
            start_time_utc_ticks: 50_000_000,
            live_backup_active: false,
        },
        TrackedServerProcess {
            server_name: "AliveOrphan".to_owned(),
            pid: 200,
            start_time_utc_ticks: 80_000_000,
            live_backup_active: false,
        },
        TrackedServerProcess {
            server_name: "DeniedOrphan".to_owned(),
            pid: 300,
            start_time_utc_ticks: 10_000_000,
            live_backup_active: false,
        },
        TrackedServerProcess {
            server_name: "StalePid".to_owned(),
            pid: 200,
            start_time_utc_ticks: 1_000_000,
            live_backup_active: false,
        },
        TrackedServerProcess {
            server_name: "DeadOrphan".to_owned(),
            pid: 400,
            start_time_utc_ticks: 1_000_000,
            live_backup_active: false,
        },
    ];
    let payload: Vec<_> = seeded
        .iter()
        .map(|p| {
            serde_json::json!({
                "ServerName": p.server_name,
                "Pid": p.pid,
                "StartTimeUtcTicks": p.start_time_utc_ticks,
                "LiveBackupActive": p.live_backup_active
            })
        })
        .collect();
    fs::write(&reg_path, serde_json::to_vec(&payload).unwrap()).unwrap();

    // 以全新登記實例跨實例切換 live_backup_active，並掃描孤兒行程
    let fresh_reg = RunningServerRegistry::new(&dir, inspector.clone());
    fresh_reg
        .set_live_backup_active("AliveOrphan", true)
        .unwrap();
    let orphans = fresh_reg.find_orphans().unwrap();
    assert!(
        orphans
            .iter()
            .find(|o| o.server_name == "AliveOrphan")
            .unwrap()
            .live_backup_active
    );
    let names: Vec<_> = orphans.iter().map(|o| o.server_name.as_str()).collect();
    assert!(names.contains(&"Alpha"));
    assert!(names.contains(&"AliveOrphan"));
    assert!(names.contains(&"DeniedOrphan"));
    assert!(!names.contains(&"StalePid"));
    assert!(!names.contains(&"DeadOrphan"));

    // 終止存活孤兒與不存在行程，並移除本會話記錄
    let alive = orphans
        .iter()
        .find(|o| o.server_name == "AliveOrphan")
        .unwrap();
    assert!(fresh_reg.terminate(alive).unwrap());
    assert!(
        fresh_reg
            .terminate(&TrackedServerProcess {
                server_name: "Gone".to_owned(),
                pid: 400,
                start_time_utc_ticks: 1,
                live_backup_active: false,
            })
            .unwrap()
    );
    assert_eq!(*inspector.killed.lock().unwrap(), vec![200]);

    reg.remove("Alpha").unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn running_registry_preserves_corrupt_file_and_refuses_overwrite() {
    let dir = make_temp_dir("corrupt_running");
    let inspector = Arc::new(FakeProcessInspector::new(vec![(
        999,
        ProcessStartTimeStatus::Found(100),
    )]));
    let reg = RunningServerRegistry::new(&dir, inspector);
    fs::write(
        dir.join(RunningServerRegistry::FILE_NAME),
        b"{not valid json",
    )
    .unwrap();

    let res = reg.find_orphans();
    assert!(res.is_err());
    let has_bad = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().contains(".bad"));
    assert!(has_bad, "損毀的 running_servers.json 應備份為 .bad");
    assert!(
        reg.record("NewSrv", 999).is_err(),
        "讀取損毀時不可覆寫既有 running_servers.json"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mask_address_handles_ipv4_short_and_long_values() {
    use msm_infra::network::mask_address;
    assert_eq!(mask_address("ab"), "••••");
    assert_eq!(mask_address("1234"), "••••");
    assert_eq!(mask_address("2001:db8::abcd"), "••••abcd");
    assert!(mask_address("203.0.113.42").ends_with(".42"));
}
