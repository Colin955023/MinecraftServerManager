use msm_domain::LoaderKind;
use msm_infra::java::parse_winget_list_has_update;
use msm_infra::loaders::{
    CachedLoaderVersion, derive_mc_version_from_neoforge, filter_neoforge_for_mc,
    has_official_server_jar, is_neoforge_compatible, is_official_release_version,
    neoforge_mc_versions, parse_fabric_game_versions, parse_fabric_loader_versions,
    parse_forge_loader_entries, parse_forge_mc_versions, parse_maven_metadata_release,
    parse_neoforge_versions, parse_paper_builds, parse_paper_fill_v3_builds, parse_paper_versions,
    read_loader_build_entries_stale, read_mc_versions_cache, strip_loader_version_label,
    write_loader_build_entries_memory, write_mc_versions_cache,
};

#[test]
fn parses_paper_and_fabric_versions_latest_first() {
    let paper_json = r#"{"versions":["1.20.4","1.21.1","1.21.4"]}"#;
    assert_eq!(
        parse_paper_versions(paper_json).expect("paper"),
        vec!["1.21.4", "1.21.1", "1.20.4"]
    );
    let builds_json = r#"{"builds":[100,101,102]}"#;
    assert_eq!(
        parse_paper_builds(builds_json).expect("builds"),
        vec!["102", "101", "100"]
    );
    let fabric_game = r#"[{"version":"1.21.4","stable":true},{"version":"25w01a","stable":false},{"version":"1.21.1","stable":true}]"#;
    assert_eq!(
        parse_fabric_game_versions(fabric_game).expect("fabric game"),
        vec!["1.21.4", "1.21.1"]
    );
    let fabric_loader = r#"[{"loader":{"version":"0.16.10","stable":true}},{"loader":{"version":"0.16.11-beta","stable":false}}]"#;
    assert_eq!(
        parse_fabric_loader_versions(fabric_loader).expect("fabric loader"),
        vec!["0.16.10"]
    );
}

#[test]
fn parses_forge_neoforge_and_maven_metadata() {
    let forge_json = r#"{"promos":{"1.20.1-recommended":"47.3.0","1.20.1-latest":"47.3.22","1.21.4-latest":"54.0.10"}}"#;
    assert_eq!(
        parse_forge_mc_versions(forge_json).expect("forge mc"),
        vec!["1.21.4", "1.20.1"]
    );
    assert_eq!(
        parse_forge_loader_entries(forge_json, "1.20.1")
            .expect("forge ver")
            .into_iter()
            .map(|e| e.version)
            .collect::<Vec<_>>(),
        vec!["47.3.0", "47.3.22"]
    );
    let nf_all = vec![
        "21.4.25".to_owned(),
        "21.4.12".to_owned(),
        "21.1.72".to_owned(),
    ];
    assert_eq!(neoforge_mc_versions(&nf_all), vec!["1.21.4", "1.21.1"]);
    assert_eq!(
        filter_neoforge_for_mc(&nf_all, "1.21.4"),
        vec!["21.4.25", "21.4.12"]
    );
    let xml = "<metadata><versioning><release>0.12.1</release></versioning></metadata>";
    assert_eq!(parse_maven_metadata_release(xml).as_deref(), Some("0.12.1"));
}

#[test]
fn parses_winget_list_updates_zh_and_en() {
    let en_out = "\
Name                    Id                    Version    Available  Source
---------------------------------------------------------------------------
Microsoft Build of JDK  Microsoft.OpenJDK.21  21.0.5.10  21.0.6.7   winget
";
    assert!(parse_winget_list_has_update(en_out, "Microsoft.OpenJDK.21"));

    let zh_out = "\
名稱                    識別碼                版本       可用       來源
-------------------------------------------------------------------------
Microsoft Build of JDK  Microsoft.OpenJDK.21  21.0.6.7              winget
";
    assert!(!parse_winget_list_has_update(
        zh_out,
        "Microsoft.OpenJDK.21"
    ));
}

#[test]
fn parses_paper_fill_v3_and_caches_versions() {
    let v3_proj = r#"{"versions":{"1.21":["1.21.4","1.21.1","1.21.5-rc1"],"1.20":["1.20.6"]}}"#;
    assert_eq!(
        parse_paper_versions(v3_proj).expect("v3 versions"),
        vec!["1.21.4", "1.21.1", "1.20.6"]
    );
    assert!(is_official_release_version("1.21.4"));
    assert!(!is_official_release_version("25w01a"));
    assert!(has_official_server_jar("1.2.5"));
    assert!(!has_official_server_jar("1.2.4"));

    let v3_builds = r#"[
        {"id":100,"channel":"STABLE","downloads":{"server:application":{"url":"https://fill-data.papermc.io/paper-100.jar","checksums":{"sha256":"abc"}}}},
        {"id":101,"channel":"EXPERIMENTAL","downloads":{"server:application":{"url":"https://fill-data.papermc.io/paper-101.jar"}}},
        {"id":102,"channel":"STABLE","downloads":{}}
    ]"#;
    let parsed = parse_paper_fill_v3_builds(v3_builds).expect("v3 builds");
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].build_id, "100");
    assert_eq!(parsed[0].sha256.as_deref(), Some("abc"));
    assert_eq!(parse_paper_builds(v3_builds).expect("ids"), vec!["100"]);
    assert_eq!(
        parse_neoforge_versions(r#"{"versions":["21.4.1","21.4.2"]}"#).unwrap(),
        vec!["21.4.2", "21.4.1"]
    );

    let temp = std::env::temp_dir().join(format!(
        "msm_ver_cache_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let entries = vec![CachedLoaderVersion {
        version: "1.21.4".to_owned(),
        url: None,
        stable: true,
        build: Some("100".to_owned()),
        sha256: Some("abc".to_owned()),
        minecraft_version: Some("1.21.4".to_owned()),
        java_major: Some(21),
        channel: None,
    }];
    write_mc_versions_cache(&temp, LoaderKind::Paper, &entries);
    let read_back = read_mc_versions_cache(&temp, LoaderKind::Paper, false).expect("cached");
    assert_eq!(read_back.len(), 1);
    assert_eq!(read_back[0].version, "1.21.4");
    let _ = std::fs::remove_dir_all(&temp);
}

#[test]
fn neoforge_derivation_filtering_and_label_stripping_match_cs_semantics() {
    assert!(!is_neoforge_compatible("1.20"));
    assert!(!is_neoforge_compatible("1.19.4"));
    assert!(is_neoforge_compatible("1.20.1"));
    assert!(is_neoforge_compatible("1.21.4"));
    assert!(is_neoforge_compatible("26.1"));
    assert!(is_neoforge_compatible("26.1.2"));

    assert_eq!(
        derive_mc_version_from_neoforge("47.1.106").as_deref(),
        Some("1.20.1")
    );
    assert_eq!(
        derive_mc_version_from_neoforge("20.6.119").as_deref(),
        Some("1.20.6")
    );
    assert_eq!(
        derive_mc_version_from_neoforge("21.4.12-beta").as_deref(),
        Some("1.21.4")
    );
    assert_eq!(
        derive_mc_version_from_neoforge("21.0.50").as_deref(),
        Some("1.21")
    );
    assert_eq!(
        derive_mc_version_from_neoforge("26.1.0.5").as_deref(),
        Some("26.1")
    );
    assert_eq!(
        derive_mc_version_from_neoforge("26.1.2.36").as_deref(),
        Some("26.1.2")
    );
    assert_eq!(derive_mc_version_from_neoforge("19.0.1"), None);

    let all = vec![
        "47.1.106".to_owned(),
        "47.1.99".to_owned(),
        "21.4.25".to_owned(),
        "21.4.12-beta".to_owned(),
        "26.1.0.5".to_owned(),
        "26.1.2.36".to_owned(),
        "26.1.2.10".to_owned(),
    ];
    assert_eq!(
        neoforge_mc_versions(&all),
        vec!["26.1.2", "26.1", "1.21.4", "1.20.1"]
    );
    assert_eq!(
        filter_neoforge_for_mc(&all, "1.20.1"),
        vec!["47.1.106", "47.1.99"]
    );
    assert!(filter_neoforge_for_mc(&all, "1.20").is_empty());
    assert_eq!(filter_neoforge_for_mc(&all, "26.1"), vec!["26.1.0.5"]);
    assert_eq!(
        filter_neoforge_for_mc(&all, "26.1.2"),
        vec!["26.1.2.36", "26.1.2.10"]
    );

    assert_eq!(strip_loader_version_label("21.4.12（穩定）"), "21.4.12");
    assert_eq!(strip_loader_version_label("47.2.0（建議／最新）"), "47.2.0");
    assert_eq!(strip_loader_version_label("26.1.2.36"), "26.1.2.36");
}

#[test]
fn stale_loader_build_cache_returns_disk_entries() {
    let temp = std::env::temp_dir().join(format!(
        "msm_stale_builds_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let entries = vec![CachedLoaderVersion {
        version: "21.4.25".to_owned(),
        url: None,
        stable: true,
        build: None,
        sha256: None,
        minecraft_version: Some("1.21.4".to_owned()),
        java_major: None,
        channel: Some("stable".to_owned()),
    }];
    write_loader_build_entries_memory(&temp, LoaderKind::NeoForge, "1.21.4", &entries);
    let stale = read_loader_build_entries_stale(&temp, LoaderKind::NeoForge, "1.21.4")
        .expect("should read persisted loader build entries");
    assert_eq!(stale.len(), 1);
    assert_eq!(stale[0].version, "21.4.25");
    let _ = std::fs::remove_dir_all(&temp);
}

#[test]
fn java_req_get_cached_only_reloads_when_file_appears_later() {
    let temp = std::env::temp_dir().join(format!(
        "msm_java_req_reload_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&temp).unwrap();
    let svc = msm_infra::loaders::MinecraftJavaRequirementService::new(&temp);
    // 初次檔案不存在，快取應為空且不應卡死在「已載入空表」
    assert_eq!(svc.get_cached_only("1.21.4"), None);
    // 之後寫入官方快取檔，get_cached_only 必須偵測到變更並回傳正確主版本
    std::fs::write(
        temp.join(msm_infra::loaders::JAVA_REQUIREMENTS_CACHE_FILE),
        r#"{"1.21.4":21,"1.16.5":8}"#,
    )
    .unwrap();
    assert_eq!(svc.get_cached_only("1.21.4"), Some(21));
    assert_eq!(svc.get_cached_only("1.16.5"), Some(8));
    let _ = std::fs::remove_dir_all(&temp);
}

#[test]
fn installer_progress_estimator_advances_monotonically() {
    let mut est = msm_infra::loaders::installer::InstallerProgressEstimator::new();
    assert_eq!(est.current(), 30);
    assert!(est.feed_output("Downloading library foo.jar") > 30);
    assert!(est.feed_output("Processing data 50%") >= 50);
    assert!(est.feed_output("Patching server jar") >= 85);
    assert_eq!(est.feed_output("Successfully installed server"), 98);
    // 後續一般輸出不應倒退
    assert!(est.feed_output("Done") >= 92);
}

#[test]
fn installer_cache_cleanup_keeps_latest_two_and_removes_part_files() {
    let dir = std::env::temp_dir().join(format!(
        "msm-inst-cache-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let f1 = dir.join("forge-1.20.1-47.1.0-installer.jar");
    let f2 = dir.join("forge-1.20.1-47.2.0-installer.jar");
    let f3 = dir.join("forge-1.20.1-47.3.0-installer.jar");
    let f3_part = dir.join("forge-1.20.1-47.3.0-installer.jar.part");
    std::fs::write(&f1, b"1").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&f2, b"2").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&f3, b"3").unwrap();
    std::fs::write(&f3_part, b"part").unwrap();

    msm_infra::loaders::installer::cleanup_old_cached_installers(
        &dir,
        msm_domain::LoaderKind::Forge,
        &f3,
    );
    assert!(f3.is_file());
    assert!(f2.is_file());
    assert!(!f1.is_file());
    assert!(!f3_part.is_file());
    let _ = std::fs::remove_dir_all(&dir);
}
