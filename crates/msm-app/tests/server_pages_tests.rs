use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use msm_app::server_pages::{
    ImportServerFormInput, ImportSourceKind, create_backup_with_mode, delete_server,
    import_server_with_progress, list_server_backup_entries, list_servers_with_size_cache,
    load_properties_text, relocate_servers_root, restore_server_backup, save_properties_text,
    update_server_settings,
};
use msm_domain::{LoaderKind, MinecraftVersion, ServerName};
use msm_infra::SafeScriptValidator;
use msm_infra::loaders::{CreateServerRequest, ServerCreationWorkflow};

mod common;

fn make_temp_dir(label: &str) -> PathBuf {
    common::make_temp_dir("msm_server_pages", label)
}

#[test]
fn create_manage_properties_backup_restore_and_delete_flow() {
    let root_base = make_temp_dir("flow");
    let user_data_dir = root_base.join("userdata");
    let servers_root = root_base.join("servers");
    fs::create_dir_all(&user_data_dir).expect("create userdata");

    // 阻擋危險 JVM 參數
    let blocked = SafeScriptValidator::validate_jvm_args(&["-javaagent:evil.jar".to_owned()]);
    assert!(blocked.is_err());

    // 正常建立 Paper 伺服器
    let created = ServerCreationWorkflow::initialize_server(
        &servers_root,
        CreateServerRequest {
            name: ServerName::parse("Alpha").expect("name"),
            minecraft_version: MinecraftVersion::parse("1.21.4").expect("mc"),
            loader_type: LoaderKind::Paper,
            loader_version: "100".to_owned(),
            memory_max_mb: 4096,
            memory_min_mb: Some(2048),
            jvm_args: Vec::new(),
            backup_path: String::new(),
            java_path: String::new(),
            java_major: None,
            launch_target: "server.jar".to_owned(),
            accept_eula: true,
        },
    )
    .expect("create server");
    assert!(created.server_dir.join("eula.txt").is_file());

    // 清單查詢
    let empty_cache = HashMap::new();
    let list =
        list_servers_with_size_cache(&user_data_dir, &servers_root, &empty_cache).expect("list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "Alpha");
    assert_eq!(list[0].loader_display, "Paper");

    // 更新記憶體與 JVM 參數
    let external_backup_dir = user_data_dir.parent().unwrap().join("external_backups");
    std::fs::create_dir_all(&external_backup_dir).expect("create external backup dir");
    // 嚴禁將備份路徑設於程式資料目錄內
    let forbidden_err = update_server_settings(&msm_app::server_pages::UpdateServerSettingsInput {
        servers_root: &servers_root,
        user_data_dir: &user_data_dir,
        server_name: "Alpha",
        memory_max_text: "6144",
        memory_min_text: "2048",
        jvm_args_text: "-XX:+UseG1GC",
        backup_path: &user_data_dir.join("backups").to_string_lossy(),
        java_path: "",
    });
    assert!(
        forbidden_err.is_err(),
        "backup inside user_data_dir must be rejected"
    );

    let updated = update_server_settings(&msm_app::server_pages::UpdateServerSettingsInput {
        servers_root: &servers_root,
        user_data_dir: &user_data_dir,
        server_name: "Alpha",
        memory_max_text: "6144",
        memory_min_text: "2048",
        jvm_args_text: "-XX:+UseG1GC",
        backup_path: &external_backup_dir.to_string_lossy(),
        java_path: "",
    })
    .expect("update settings");
    assert_eq!(updated.memory_max_mb(), 6144);
    assert_eq!(updated.jvm_args(), &["-XX:+UseG1GC"]);

    // 編輯 server.properties（先驗證無效埠號被拒絕，再寫入有效設定）
    assert!(save_properties_text(&created.server_dir, "server-port=99999\n").is_err());
    let saved_count =
        save_properties_text(&created.server_dir, "server-port=25570\nmotd=Rust Server\n")
            .expect("save valid properties");
    assert_eq!(saved_count, 2);
    let loaded = load_properties_text(&created.server_dir).expect("load properties");
    assert!(loaded.contains("server-port=25570"));

    // 離線備份、修改後還原
    let marker = created.server_dir.join("world_marker.txt");
    fs::write(&marker, "before").expect("write marker");
    let backup = create_backup_with_mode(
        &servers_root,
        &user_data_dir,
        "Alpha",
        5,
        msm_core::BackupMode::Offline,
    )
    .expect("create offline backup");
    let backups =
        list_server_backup_entries(&servers_root, &user_data_dir, "Alpha").expect("list backups");
    assert_eq!(
        backups
            .iter()
            .map(|e| e.file_name.as_str())
            .collect::<Vec<_>>(),
        vec![backup.file_name.as_str()]
    );

    fs::write(&marker, "after").expect("overwrite marker");
    restore_server_backup(&servers_root, &user_data_dir, "Alpha", &backup.file_name)
        .expect("restore backup");
    assert_eq!(fs::read_to_string(&marker).expect("read marker"), "before");

    // 資料夾匯入
    let external_src = root_base.join("external_src");
    fs::create_dir_all(&external_src).expect("create external src");
    fs::write(external_src.join("server.jar"), b"fake").expect("write fake jar");
    let imported = import_server_with_progress(
        &servers_root,
        &ImportServerFormInput {
            source_kind: ImportSourceKind::Directory,
            source_path: external_src.display().to_string(),
            name: "Imported".to_owned(),
            minecraft_version: "1.21.4".to_owned(),
            loader_override_index: 2,
            transfer_mode: msm_infra::servers::ImportTransferMode::Copy,
        },
        |_, _| {},
    )
    .expect("import directory");
    assert_eq!(imported.server_name, "Imported");

    // 根目錄遷移（目標非 servers 結尾時應自動建立並使用 servers 子資料夾）
    let chosen_root = root_base.join("servers_moved");
    let new_root = chosen_root.join("servers");
    let moved_count =
        relocate_servers_root(&user_data_dir, &servers_root, &chosen_root).expect("relocate root");
    assert_eq!(moved_count, 2);
    assert_eq!(
        list_servers_with_size_cache(&user_data_dir, &new_root, &empty_cache)
            .expect("list moved")
            .len(),
        2
    );

    assert_eq!(msm_app::server_pages::suggested_max_memory_mb(8192), 4096);
    assert_eq!(msm_app::server_pages::suggested_max_memory_mb(16384), 8192);
    assert_eq!(msm_app::server_pages::suggested_max_memory_mb(32768), 16384);
    assert_eq!(msm_app::server_pages::suggested_max_memory_mb(1024), 1024);

    // 刪除伺服器並連同資料夾刪除
    delete_server(&new_root, "Imported", true).expect("delete imported");
    assert!(!new_root.join("Imported").exists());
    assert_eq!(
        list_servers_with_size_cache(&user_data_dir, &new_root, &empty_cache)
            .expect("list remaining")
            .len(),
        1
    );

    let _ = fs::remove_dir_all(&root_base);
}

#[test]
fn format_system_time_ymd_hm_matches_expected_pattern() {
    let epoch_text = msm_win32::format_system_time_ymd_hm(std::time::UNIX_EPOCH);
    let bytes = epoch_text.as_bytes();
    assert_eq!(bytes.len(), 16, "unexpected format: {epoch_text}");
    assert_eq!(bytes[4], b'/', "unexpected format: {epoch_text}");
    assert_eq!(bytes[7], b'/', "unexpected format: {epoch_text}");
    assert_eq!(bytes[10], b' ', "unexpected format: {epoch_text}");
    assert_eq!(bytes[13], b':', "unexpected format: {epoch_text}");
    assert!(
        epoch_text.starts_with("1970/01/01") || epoch_text.starts_with("1969/12/31"),
        "epoch date out of range: {epoch_text}"
    );

    // 2026-12-25 13:46:40 UTC（對齊共用資料夾截圖時間戳，絕不可變成 5347 年）
    let sample = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_798_206_400);
    let sample_text = msm_win32::format_system_time_ymd_hm(sample);
    assert!(
        sample_text.starts_with("2026/12/25") || sample_text.starts_with("2026/12/26"),
        "sample date out of range (UNIX_TO_FILETIME_SECS regression?): {sample_text}"
    );
}

#[test]
fn format_init_failure_tail_handles_empty_line_limit_and_utf8_truncation() {
    use std::collections::VecDeque;

    let empty = VecDeque::new();
    assert_eq!(
        msm_app::server_pages::format_init_failure_tail(&empty, 30, 4096),
        "（無主控台輸出）"
    );

    let mut lines = VecDeque::new();
    for i in 1..=5 {
        lines.push_back(format!("第 {i} 行錯誤訊息"));
    }
    let limited = msm_app::server_pages::format_init_failure_tail(&lines, 2, 4096);
    assert!(!limited.contains("第 3 行"));
    assert!(limited.contains("第 4 行錯誤訊息"));
    assert!(limited.contains("第 5 行錯誤訊息"));

    let truncated = msm_app::server_pages::format_init_failure_tail(&lines, 5, 25);
    assert!(truncated.starts_with("...(已截斷前段)\n"));
    assert!(truncated.contains("錯誤訊息"));
}

#[test]
fn parse_memory_pair_validates_bounds_and_formats() {
    use msm_app::server_pages::parse_memory_pair;

    assert_eq!(
        parse_memory_pair("4096", "2048").unwrap(),
        (4096, Some(2048))
    );
    assert_eq!(parse_memory_pair(" 4096 ", "  ").unwrap(), (4096, None));
    assert!(parse_memory_pair("0", "").is_err());
    assert!(parse_memory_pair("abc", "").is_err());
    assert!(parse_memory_pair("4096", "0").is_err());
    assert!(parse_memory_pair("4096", "xyz").is_err());
    assert!(parse_memory_pair("2048", "4096").is_err());
}

#[test]
fn rebuild_start_scripts_and_eula_toggle_persist_correctly() {
    use msm_app::server_pages::{rebuild_server_start_scripts, set_server_eula_accepted};
    use msm_domain::{LoaderKind, MinecraftVersion, ServerConfig, ServerConfigParams, ServerName};
    use msm_infra::ServerRegistryStore;
    use msm_infra::loaders::is_eula_accepted;

    let root = common::make_temp_dir("msm_server_pages", "rebuild_eula");
    let user_dir = root.join("user_data");
    let srv_dir = root.join("PaperSrv");
    std::fs::create_dir_all(&user_dir).unwrap();
    std::fs::create_dir_all(&srv_dir).unwrap();
    std::fs::write(srv_dir.join("paper-1.21.4-130.jar"), b"jar").unwrap();

    let cfg = ServerConfig::new(ServerConfigParams {
        name: ServerName::parse("PaperSrv").unwrap(),
        minecraft_version: MinecraftVersion::parse("1.21.4").unwrap(),
        loader_type: LoaderKind::Paper,
        loader_version: "130".to_owned(),
        memory_max_mb: 4096,
        memory_min_mb: Some(1024),
        path: srv_dir.to_string_lossy().into_owned(),
        jvm_args: Vec::new(),
        backup_path: String::new(),
        java_path: "java.exe".to_owned(),
        backup_interval_hours: 0,
    })
    .unwrap();
    ServerRegistryStore::new(&root).set(&cfg).unwrap();

    assert!(!srv_dir.join("start_server.bat").exists());
    let target = rebuild_server_start_scripts(&root, &user_dir, "PaperSrv").unwrap();
    assert_eq!(target, "paper-1.21.4-130.jar");
    let bat = std::fs::read_to_string(srv_dir.join("start_server.bat")).unwrap();
    assert!(bat.contains("paper-1.21.4-130.jar"));
    assert!(bat.contains("-Xmx4096M"));

    assert!(!is_eula_accepted(&srv_dir));
    set_server_eula_accepted(&root, "PaperSrv", true).unwrap();
    assert!(is_eula_accepted(&srv_dir));
    set_server_eula_accepted(&root, "PaperSrv", false).unwrap();
    assert!(!is_eula_accepted(&srv_dir));

    let _ = std::fs::remove_dir_all(&root);
}
