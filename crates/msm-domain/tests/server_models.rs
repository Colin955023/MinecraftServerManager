use msm_domain::{
    LoaderDescriptor, LoaderKind, LoaderLayout, MinecraftVersion, ServerConfig, ServerConfigParams,
    ServerDefaults, ServerName, is_windows_device_name,
};

#[test]
fn server_name_accepts_valid_names() {
    let ok = ServerName::parse("生存伺服器_1.21").expect("應接受合法中文與底線名稱");
    assert_eq!(ok.as_str(), "生存伺服器_1.21");
}

#[test]
fn server_name_rejects_reserved_devices_and_internal_paths() {
    for bad in [
        "",
        "  leading",
        "trailing  ",
        ".",
        "..",
        "abc.",
        "abc ",
        "a/b",
        "a\\b",
        "a:b",
        "CON",
        "con.txt",
        "PRN",
        "AUX",
        "NUL",
        "CLOCK$",
        "COM1",
        "COM¹",
        "LPT2",
        "LPT²",
        ".issues",
        "servers.json",
        "servers_config.json",
        ".msm-tmp",
    ] {
        assert!(
            ServerName::parse(bad).is_err(),
            "預期拒絕不合法名稱：{bad:?}"
        );
    }
    assert!(is_windows_device_name("CON.tar"));
    assert!(is_windows_device_name("com¹"));
    assert!(is_windows_device_name("LPT9 "));
    assert!(!is_windows_device_name("COM0"));
    assert!(!is_windows_device_name("MyServer"));
}

#[test]
fn server_name_enforces_max_length() {
    let long_name = "a".repeat(ServerName::DEFAULT_MAX_LENGTH + 1);
    assert!(ServerName::parse(&long_name).is_err());
    let ok_name = "a".repeat(ServerName::DEFAULT_MAX_LENGTH);
    assert!(ServerName::parse(&ok_name).is_ok());
}

#[test]
fn loader_parsing_descriptors_and_layout() {
    assert_eq!(LoaderKind::parse("  Paper "), Some(LoaderKind::Paper));
    assert_eq!(LoaderKind::parse("nope"), None);
    assert_eq!(
        LoaderKind::parse_or_default("bad", LoaderKind::Fabric),
        LoaderKind::Fabric
    );
    assert_eq!(
        LoaderKind::parse_modrinth_id("neoforge"),
        Some(LoaderKind::NeoForge)
    );
    assert_eq!(LoaderKind::parse_modrinth_id("datapack"), None);
    assert_eq!(LoaderKind::parse_modrinth_id("unknown"), None);

    assert_eq!(LoaderKind::Paper.content_term(), "外掛");
    assert_eq!(
        ServerDefaults::content_dir_for(LoaderKind::Paper),
        "plugins"
    );
    assert_eq!(ServerDefaults::content_dir_for(LoaderKind::Fabric), "mods");

    assert_eq!(LoaderDescriptor::CREATABLE_LOADERS.len(), 5);
    assert_eq!(
        LoaderDescriptor::by_mrpack_key("fabric-loader").map(|d| d.kind),
        Some(LoaderKind::Fabric)
    );
    assert!(LoaderDescriptor::by_mrpack_key("vanilla").is_none());

    let forge_layout = LoaderKind::Forge.layout();
    assert!(forge_layout.is_launch_jar_name("forge-1.20.1.jar"));
    assert!(!forge_layout.is_launch_jar_name("forge-1.20.1-installer.jar"));
    assert!(LoaderLayout::is_shim_jar("forge-1.20.1-shim.jar"));
    assert!(LoaderLayout::is_vanilla_server_jar_name("server.jar"));
    assert!(LoaderLayout::is_vanilla_server_jar_name(
        "minecraft_server.1.21.jar"
    ));
    assert_eq!(
        forge_layout.library_relative_path(),
        "libraries/net/minecraftforge/forge"
    );
}

#[test]
fn minecraft_version_rejects_empty_and_unknown() {
    assert!(MinecraftVersion::parse("").is_err());
    assert!(MinecraftVersion::parse("  unknown  ").is_err());
    let v = MinecraftVersion::parse(" 1.21.4 ").expect("應去除空白");
    assert_eq!(v.as_str(), "1.21.4");
}

#[test]
fn server_config_validates_invariants_and_immutable_updates() {
    let base = ServerConfigParams {
        name: ServerName::parse("Demo").expect("名稱合法"),
        minecraft_version: MinecraftVersion::parse("1.21.4").expect("版本合法"),
        loader_type: LoaderKind::Paper,
        loader_version: "123".to_owned(),
        memory_max_mb: 2048,
        memory_min_mb: None,
        path: "C:\\servers\\Demo".to_owned(),
        jvm_args: vec!["-XX:+UseG1GC".to_owned()],
        backup_path: "".to_owned(),
        java_path: "  C:\\Java\\bin\\java.exe  ".to_owned(),
        backup_interval_hours: 6,
    };

    let cfg = ServerConfig::new(base.clone()).expect("合法設定");
    assert_eq!(cfg.effective_min_memory_mb(), 1024);
    assert_eq!(cfg.java_path(), "C:\\Java\\bin\\java.exe");
    assert!(cfg.has_custom_java());
    assert!(!cfg.has_backup_path());
    assert!(cfg.is_scheduled_backup_enabled());
    assert_eq!(cfg.content_dir_name(), "plugins");

    let updated = cfg.with_memory(512, None).expect("調小上限仍合法");
    assert_eq!(updated.effective_min_memory_mb(), 512);
    assert!(updated.with_memory(512, Some(1024)).is_err());
    assert!(updated.with_memory(0, None).is_err());
    assert!(updated.with_backup_interval(5).is_err());

    let invalid_interval = ServerConfigParams {
        backup_interval_hours: 7,
        ..base
    };
    assert!(ServerConfig::new(invalid_interval).is_err());
}
