use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use msm_core::{
    CoreResult, ProcessInspectorPort, ProcessResourceSnapshot, ProcessStartTimeStatus,
    RunningServerRegistryPort, ServerRegistryPort,
};
use msm_domain::{LoaderKind, ServerName};
use msm_infra::{
    RunningServerRegistry, ServerPropertiesStore, ServerRegistryStore, SettingsManager,
    StartScriptWriter, UserSettings,
};

mod common;

fn make_temp_dir(label: &str) -> PathBuf {
    common::make_temp_dir("msm_cfg", label)
}

struct FakeInspector {
    ticks: i64,
}

impl ProcessInspectorPort for FakeInspector {
    fn query_start_time(&self, pid: u32) -> ProcessStartTimeStatus {
        if pid == 4242 {
            ProcessStartTimeStatus::Found(self.ticks)
        } else {
            ProcessStartTimeStatus::NotFound
        }
    }

    fn query_resources(&self, _pid: u32) -> CoreResult<ProcessResourceSnapshot> {
        Ok(ProcessResourceSnapshot::default())
    }

    fn kill_process_tree(
        &self,
        _pid: u32,
        _expected_start_ticks: i64,
        _tolerance_ticks: i64,
    ) -> CoreResult<bool> {
        Ok(true)
    }
}

#[test]
fn user_settings_round_trip_and_corrupt_backup() {
    let root = make_temp_dir("settings");
    let manager = SettingsManager::new(&root);
    let legacy_json = r##"{
  "servers_root": "D:\\MC",
  "auto_update_enabled": false,
  "window_preferences": {
    "main_window": { "width": 1280, "height": 720, "x": 10, "y": 20, "maximized": true },
    "theme_mode": "dark",
    "custom_accent_color": "#0078D4"
  },
  "auto_backup_before_start": true,
  "backup_retention_count": 5,
  "sound_effects_enabled": false
}"##;
    let settings_path = root.join(SettingsManager::FILE_NAME);
    fs::write(&settings_path, legacy_json).unwrap();

    let loaded = manager.load().unwrap();
    assert_eq!(loaded.servers_root, "D:\\MC");
    assert!(!loaded.auto_update_enabled);
    assert_eq!(loaded.window_preferences.main_window.width, 1280);
    assert_eq!(loaded.window_preferences.theme_mode, "dark");
    assert_eq!(loaded.backup_retention_count, 5);
    assert_eq!(loaded.sound_effects_enabled, Some(false));

    manager.save(&loaded).unwrap();
    assert_eq!(manager.load().unwrap(), loaded);

    fs::write(&settings_path, "{broken").unwrap();
    let fallback = manager.load().unwrap();
    assert_eq!(fallback, UserSettings::default());
    assert!(root.join("user_settings.json.bad").exists());
    assert!(msm_infra::config::take_settings_load_warning().is_some());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn server_registry_reads_camel_case_json_and_protects_corrupt_file() {
    let root = make_temp_dir("servers");
    let store = ServerRegistryStore::new(&root);
    let legacy = r#"{
  "Survival": {
    "name": "Survival",
    "minecraftVersion": "1.21.4",
    "loaderType": "Paper",
    "loaderVersion": "100",
    "memoryMaxMb": 4096,
    "memoryMinMb": 2048,
    "path": "C:\\Servers\\Survival",
    "jvmArgs": ["-XX:+UseG1GC"],
    "backupPath": "C:\\Backups",
    "backupIntervalHours": 6
  }
}"#;
    fs::write(store.file_path(), legacy).unwrap();

    let found = store
        .find(&ServerName::parse("survival").unwrap())
        .unwrap()
        .expect("應不分大小寫找到 Survival");
    assert_eq!(found.memory_max_mb(), 4096);
    assert_eq!(found.backup_interval_hours(), 6);

    let updated = msm_domain::ServerConfig::new(msm_domain::ServerConfigParams {
        name: found.name().clone(),
        minecraft_version: found.minecraft_version().clone(),
        loader_type: found.loader_type(),
        loader_version: found.loader_version().to_owned(),
        memory_max_mb: found.memory_max_mb(),
        memory_min_mb: found.memory_min_mb(),
        path: found.path().to_owned(),
        jvm_args: found.jvm_args().to_vec(),
        backup_path: "D:\\Backups".to_owned(),
        java_path: found.java_path().to_owned(),
        backup_interval_hours: found.backup_interval_hours(),
    })
    .unwrap();
    store.set(&updated).unwrap();
    let reloaded = store
        .find(&ServerName::parse("Survival").unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(reloaded.backup_path(), "D:\\Backups");
    let raw = fs::read_to_string(store.file_path()).unwrap();
    assert!(raw.contains("\"minecraftVersion\""));
    assert!(!raw.contains("\"javaPath\""));

    fs::write(store.file_path(), "not-json").unwrap();
    let _ = store.get_all().unwrap();
    assert!(root.join("servers.json.bad").exists());
    assert!(store.take_last_warning().is_some());
    assert!(
        store.set(&updated).is_err(),
        "損毀檔雖已備份 .bad，未手動修復前仍須拒絕自動覆寫"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn server_registry_preserves_registration_order_on_insert_and_inplace_update() {
    let root = make_temp_dir("order");
    let store = ServerRegistryStore::new(&root);
    let make_cfg = |name: &str, mem: u32| {
        msm_domain::ServerConfig::new(msm_domain::ServerConfigParams {
            name: ServerName::parse(name).unwrap(),
            minecraft_version: msm_domain::MinecraftVersion::parse("1.21.4").unwrap(),
            loader_type: LoaderKind::Paper,
            loader_version: "100".to_owned(),
            memory_max_mb: mem,
            memory_min_mb: Some(1024),
            path: root.join(name).to_string_lossy().into_owned(),
            jvm_args: Vec::new(),
            backup_path: String::new(),
            java_path: String::new(),
            backup_interval_hours: 0,
        })
        .unwrap()
    };

    store.set(&make_cfg("Zebra", 4096)).unwrap();
    store.set(&make_cfg("Alpha", 4096)).unwrap();
    store.set(&make_cfg("Middle", 4096)).unwrap();
    store.set(&make_cfg("Zebra", 6144)).unwrap();

    let names: Vec<String> = store
        .get_all()
        .unwrap()
        .into_iter()
        .map(|c| c.name().as_str().to_owned())
        .collect();
    assert_eq!(names, vec!["Zebra", "Alpha", "Middle"]);
    assert_eq!(
        store.find_by_str("zebra").unwrap().unwrap().memory_max_mb(),
        6144
    );

    let sample = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_735_689_600);
    let expected = msm_win32::time_format::unix_secs_to_local_datetime(1_735_689_600);
    let formatted = msm_infra::logging::format_system_time_local(sample, false);
    assert!(formatted.starts_with(&format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.",
        expected.year,
        expected.month,
        expected.day,
        expected.hour,
        expected.minute,
        expected.second
    )));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn running_server_registry_detects_orphans_with_pascal_case_json() {
    let root = make_temp_dir("running");
    let inspector = Arc::new(FakeInspector {
        ticks: 638_000_000_000_000_000,
    });
    let registry = RunningServerRegistry::new(&root, inspector);
    let legacy = r#"[
  { "ServerName": "Alpha", "Pid": 4242, "StartTimeUtcTicks": 638000000000000000, "LiveBackupActive": true },
  { "ServerName": "Dead", "Pid": 9999, "StartTimeUtcTicks": 100, "LiveBackupActive": false }
]"#;
    let registry_path = root.join(RunningServerRegistry::FILE_NAME);
    fs::write(&registry_path, legacy).unwrap();

    let orphans = registry.find_orphans().unwrap();
    assert_eq!(orphans.len(), 1);
    assert_eq!(orphans[0].server_name, "Alpha");
    assert!(orphans[0].live_backup_active);

    let saved = fs::read_to_string(&registry_path).unwrap();
    assert!(saved.contains("\"ServerName\""));
    assert!(!saved.contains("\"Dead\""));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn properties_store_and_start_scripts_validate_and_write() {
    let root = make_temp_dir("scripts");
    let mut props = BTreeMap::new();
    props.insert("server-port".to_owned(), "25565".to_owned());
    props.insert("online-mode".to_owned(), "true".to_owned());
    ServerPropertiesStore::save(&root, &props, true).unwrap();
    let loaded = ServerPropertiesStore::load(&root).unwrap();
    assert_eq!(loaded.get("server-port").map(String::as_str), Some("25565"));

    props.insert("server-port".to_owned(), "99999".to_owned());
    assert!(ServerPropertiesStore::save(&root, &props, true).is_err());

    StartScriptWriter::write_start_bat(
        &root,
        &msm_infra::config::StartScriptParams {
            launch_target: "paper.jar",
            memory_max_mb: 4096,
            memory_min_mb: 2048,
            java_path: "C:\\Program Files\\Java\\jdk-21\\bin\\java.exe",
            jvm_args: &[],
            loader: LoaderKind::Paper,
            java_major: Some(21),
        },
    )
    .unwrap();
    let bat = fs::read_to_string(root.join("start_server.bat")).unwrap();
    assert!(bat.contains("chcp 65001 > nul"));
    assert!(bat.contains("-jar \"paper.jar\" --nogui %*"));

    assert!(
        StartScriptWriter::write_user_jvm_args(
            &root,
            4096,
            Some(2048),
            &["-javaagent:evil.jar".to_owned()],
            LoaderKind::Forge,
            Some(21),
        )
        .is_err()
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn validate_launch_target_allows_forge_shim_and_win_args_within_server_dir() {
    let dir = std::env::temp_dir().join(format!(
        "msm-argfile-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let args_dir = dir.join("libraries/net/minecraftforge/forge/26.4.1-68.0.1");
    std::fs::create_dir_all(&args_dir).unwrap();
    std::fs::write(dir.join("forge-26.4.1-68.0.1-shim.jar"), b"jar").unwrap();
    std::fs::write(
        args_dir.join("win_args.txt"),
        "-Djava.net.preferIPv6Addresses=system -jar forge-26.4.1-68.0.1-shim.jar\n",
    )
    .unwrap();

    let res = msm_infra::config::SafeScriptValidator::validate_launch_target(
        &dir,
        "@libraries/net/minecraftforge/forge/26.4.1-68.0.1/win_args.txt",
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        res.is_ok(),
        "預期官方 win_args.txt 相對路徑通過驗證，實際：{res:?}"
    );
}
