use std::fs;

use msm_app::mods_page::{
    ModInstallQueue, QueueItemStatus, delete_server_mod, export_server_mods_to_file,
    resolve_enabled_local_project_tokens, resolved_update_target_filename, scan_server_mods,
    toggle_server_mod,
};
use msm_domain::{LoaderKind, MinecraftVersion, ServerName};
use msm_infra::loaders::{CreateServerRequest, ServerCreationWorkflow};
use msm_infra::mods::{DependencyKind, ModDependencyPlanner, ModDependencyRef};

mod common;

#[test]
fn scan_toggle_delete_export_and_queue_flow() {
    let temp = common::TempTestDir::new("msm_mods_page", "flow");
    let base = temp.path().to_path_buf();
    let servers_root = base.join("servers");
    let export_dir = base.join("exports");

    // 建立 Fabric 伺服器（使用 mods/ 目錄）
    let created = ServerCreationWorkflow::initialize_server(
        &servers_root,
        CreateServerRequest {
            name: ServerName::parse("FabricModded").expect("name"),
            minecraft_version: MinecraftVersion::parse("1.21.4").expect("mc"),
            loader_type: LoaderKind::Fabric,
            loader_version: "0.16.0".to_owned(),
            memory_max_mb: 4096,
            memory_min_mb: Some(1024),
            jvm_args: Vec::new(),
            backup_path: String::new(),
            java_path: String::new(),
            java_major: None,
            launch_target: "server.jar".to_owned(),
            accept_eula: true,
        },
    )
    .expect("create fabric server");

    let mods_dir = created.server_dir.join("mods");
    fs::write(mods_dir.join("sodium.jar"), b"fake-sodium").expect("write sodium.jar");
    fs::write(mods_dir.join("lithium.jar.disabled"), b"fake-lithium")
        .expect("write lithium.jar.disabled");

    // 掃描與篩選
    let (target, all_mods) =
        scan_server_mods(&servers_root, "FabricModded", "").expect("scan all mods");
    assert_eq!(target.content_dir_name, "mods");
    assert_eq!(all_mods.len(), 2);

    let (_, filtered) =
        scan_server_mods(&servers_root, "FabricModded", "sod").expect("scan filtered mods");
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].file_name, "sodium.jar");

    // 阻擋路徑穿越
    assert!(toggle_server_mod(&mods_dir, "../evil.jar").is_err());
    assert!(delete_server_mod(&mods_dir, "../evil.jar").is_err());

    // 切換停用／啟用
    let disabled_path = toggle_server_mod(&mods_dir, "sodium.jar").expect("disable sodium");
    assert_eq!(
        disabled_path.file_name().and_then(|s| s.to_str()),
        Some("sodium.jar.disabled")
    );
    let enabled_path = toggle_server_mod(&mods_dir, "sodium.jar.disabled").expect("enable sodium");
    assert_eq!(
        enabled_path.file_name().and_then(|s| s.to_str()),
        Some("sodium.jar")
    );

    // 4 格式匯出
    fs::create_dir_all(&export_dir).expect("create export dir");
    for fmt in 0..=3 {
        let out_file = export_dir.join(format!("FabricModded_mods_{fmt}.out"));
        let out = export_server_mods_to_file(&servers_root, "FabricModded", fmt, &out_file)
            .expect("export format");
        assert!(out.is_file());
        assert!(fs::metadata(&out).expect("meta").len() > 0);
    }

    // 安裝佇列：本機 JAR 去重與批次安裝 + 相依規劃
    let external_jar = base.join("iris.jar");
    fs::write(&external_jar, b"fake-iris").expect("write iris.jar");

    let mut queue = ModInstallQueue::new();
    let id1 = queue
        .enqueue_local_jar(&external_jar)
        .expect("enqueue first");
    let id2 = queue
        .enqueue_local_jar(&external_jar)
        .expect("enqueue duplicate");
    assert_eq!(id1, id2);
    assert_eq!(
        queue
            .items()
            .iter()
            .filter(|i| i.status == QueueItemStatus::Pending)
            .count(),
        1
    );

    let plan = ModDependencyPlanner::plan(
        &["sodium".to_owned()],
        &[
            ModDependencyRef {
                project_id: "fabric-api".to_owned(),
                version_id: None,
                dependency_type: DependencyKind::Required,
            },
            ModDependencyRef {
                project_id: "sodium".to_owned(),
                version_id: None,
                dependency_type: DependencyKind::Required,
            },
        ],
    );
    assert_eq!(plan.required_to_install, vec!["fabric-api"]);

    let snap: Vec<(u64, String)> = queue
        .items()
        .iter()
        .filter(|i| i.status == QueueItemStatus::Pending)
        .map(|i| (i.id, i.source_path.clone()))
        .collect();
    let (installed, outcomes) =
        ModInstallQueue::process_pending_snapshot(&snap, &mods_dir).expect("process queue");
    queue.apply_item_outcomes(&outcomes);
    assert_eq!(installed, 1);
    assert!(mods_dir.join("iris.jar").is_file());
    assert_eq!(queue.items()[0].status, QueueItemStatus::Completed);

    queue.clear_finished();
    assert!(queue.items().is_empty());

    // 刪除模組
    delete_server_mod(&mods_dir, "iris.jar").expect("delete iris.jar");
    assert!(!mods_dir.join("iris.jar").exists());
}

#[test]
fn update_target_filename_preserves_disabled_suffix() {
    assert_eq!(
        resolved_update_target_filename("sodium-0.5.jar.disabled", "sodium-0.6.jar"),
        "sodium-0.6.jar.disabled"
    );
    assert_eq!(
        resolved_update_target_filename("sodium-0.5.jar.disabled", "sodium-0.6.jar.disabled"),
        "sodium-0.6.jar.disabled"
    );
    assert_eq!(
        resolved_update_target_filename("sodium-0.5.jar", "sodium-0.6.jar"),
        "sodium-0.6.jar"
    );
}

#[test]
fn enabled_local_project_tokens_include_embedded_ids_only_for_enabled_mods() {
    let temp = common::TempTestDir::new("msm_mods_page", "embedded_tokens");
    let dir = temp.path().to_path_buf();
    let enabled_item = msm_infra::mods::InstalledModInfo {
        file_name: "create.jar".to_owned(),
        path: dir.join("create.jar"),
        enabled: true,
        id: "create".to_owned(),
        name: "Create".to_owned(),
        version: "6.0.8".to_owned(),
        loader_hint: "Forge".to_owned(),
        file_size: 100,
        authors: String::new(),
        description: String::new(),
        minecraft_version: "1.20.1".to_owned(),
        modified_time: String::new(),
        embedded_ids: vec!["flywheel".to_owned(), "mixinextras".to_owned()],
    };
    let disabled_item = msm_infra::mods::InstalledModInfo {
        file_name: "off.jar.disabled".to_owned(),
        path: dir.join("off.jar.disabled"),
        enabled: false,
        id: "offmod".to_owned(),
        name: "Off Mod".to_owned(),
        version: "1.0.0".to_owned(),
        loader_hint: "Forge".to_owned(),
        file_size: 50,
        authors: String::new(),
        description: String::new(),
        minecraft_version: "1.20.1".to_owned(),
        modified_time: String::new(),
        embedded_ids: vec!["hidden_dep".to_owned()],
    };
    let tokens =
        resolve_enabled_local_project_tokens(None, &[enabled_item, disabled_item], &|| false);
    assert!(tokens.contains("create"));
    assert!(tokens.contains("flywheel"));
    assert!(tokens.contains("mixinextras"));
    assert!(!tokens.contains("offmod"));
    assert!(!tokens.contains("hidden_dep"));
}

#[test]
fn batch_set_mods_enabled_returns_counts_and_update_outcome_tracks_failed_deps() {
    let temp = common::TempTestDir::new("msm_mods_page", "batch_toggle");
    let dir = temp.path().to_path_buf();
    fs::write(dir.join("a.jar"), b"a").expect("write a");
    fs::write(dir.join("b.jar.disabled"), b"b").expect("write b");

    let (changed, failed) =
        msm_app::mods_page::batch_set_mods_enabled(&dir, false).expect("batch disable");
    assert_eq!(changed, 1);
    assert!(failed.is_empty());
    assert!(dir.join("a.jar.disabled").is_file());
    assert!(dir.join("b.jar.disabled").is_file());

    let outcome = msm_app::mods_page::BatchModUpdateOutcome {
        failed_deps: vec![("fabric-api".to_owned(), "network error".to_owned())],
        ..Default::default()
    };
    assert_eq!(outcome.failed_deps.len(), 1);
}

#[test]
fn process_pending_snapshot_reports_empty_source_path_failure() {
    let temp = common::TempTestDir::new("msm_mods_page", "empty_src");
    let dir = temp.path().to_path_buf();
    let (installed, outcomes) =
        ModInstallQueue::process_pending_snapshot(&[(7, "   ".to_owned())], &dir)
            .expect("snapshot call should return per-item outcome");
    assert_eq!(installed, 0);
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].0, 7);
    assert_eq!(outcomes[0].1, QueueItemStatus::Failed);
    assert_eq!(outcomes[0].2, "尚未提供來源 JAR 檔案路徑");
}
