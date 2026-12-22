use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use msm_core::{CoreResult, ServerRegistryPort};
use msm_domain::{LoaderKind, MinecraftVersion, ServerConfig, ServerConfigParams, ServerName};
use msm_infra::ServerRegistryStore;
use msm_infra::servers::{ServerUpgradeWorkflow, UpgradeHooks, is_server_ready_line};

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("msm_upgrade_{label}_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct MockUpgradeHooks {
    backup_zip: PathBuf,
    boot_succeeds: bool,
    restored: AtomicBool,
}

impl UpgradeHooks for MockUpgradeHooks {
    fn create_pre_upgrade_backup(&self, _config: &ServerConfig) -> CoreResult<PathBuf> {
        fs::write(&self.backup_zip, b"backup").unwrap();
        Ok(self.backup_zip.clone())
    }

    fn apply_new_core(
        &self,
        config: &ServerConfig,
        _target_mc: &MinecraftVersion,
        target_loader_ver: &str,
    ) -> CoreResult<()> {
        fs::write(Path::new(config.path()).join("core.txt"), target_loader_ver).unwrap();
        Ok(())
    }

    fn verify_server_boots(&self, _server_dir: &Path) -> CoreResult<bool> {
        Ok(self.boot_succeeds)
    }

    fn restore_backup(&self, config: &ServerConfig, _backup_zip: &Path) -> CoreResult<()> {
        self.restored.store(true, Ordering::SeqCst);
        fs::write(
            Path::new(config.path()).join("core.txt"),
            config.loader_version(),
        )
        .unwrap();
        Ok(())
    }
}

fn sample_config(server_dir: &Path) -> ServerConfig {
    ServerConfig::new(ServerConfigParams {
        name: ServerName::parse("Main").unwrap(),
        minecraft_version: MinecraftVersion::parse("1.21.1").unwrap(),
        loader_type: LoaderKind::Fabric,
        loader_version: "0.16.0".to_owned(),
        memory_max_mb: 4096,
        memory_min_mb: Some(2048),
        path: server_dir.to_string_lossy().into_owned(),
        jvm_args: Vec::new(),
        backup_path: String::new(),
        java_path: String::new(),
        backup_interval_hours: 0,
    })
    .unwrap()
}

#[test]
fn ready_line_detection_matches_minecraft_output_contract() {
    assert!(is_server_ready_line(
        "[12:00:00 INFO]: Done (3.214s)! For help, type \"help\""
    ));
    assert!(is_server_ready_line(
        "[12:00:00 INFO]: Done in 2.5 seconds!"
    ));
    assert!(!is_server_ready_line("Preparing spawn area: 99%"));
    assert!(!is_server_ready_line("Server started"));
}

#[test]
fn upgrade_workflow_commits_on_success_and_rolls_back_on_boot_failure() {
    let root = make_temp_dir("wf");
    let server_dir = root.join("Main");
    fs::create_dir_all(&server_dir).unwrap();
    fs::write(server_dir.join("core.txt"), "0.16.0").unwrap();
    let cfg = sample_config(&server_dir);
    ServerRegistryStore::new(&root).set(&cfg).unwrap();

    // 拒絕降級
    let ok_hooks = MockUpgradeHooks {
        backup_zip: root.join("b1.zip"),
        boot_succeeds: true,
        restored: AtomicBool::new(false),
    };
    assert!(
        ServerUpgradeWorkflow::execute(
            &root,
            &cfg,
            MinecraftVersion::parse("1.20.4").unwrap(),
            "0.15.0",
            &ok_hooks
        )
        .is_err()
    );

    // 啟動驗證失敗必須自動回復檔案與清單
    let fail_hooks = MockUpgradeHooks {
        backup_zip: root.join("b2.zip"),
        boot_succeeds: false,
        restored: AtomicBool::new(false),
    };
    assert!(
        ServerUpgradeWorkflow::execute(
            &root,
            &cfg,
            MinecraftVersion::parse("1.21.4").unwrap(),
            "0.16.10",
            &fail_hooks
        )
        .is_err()
    );
    assert!(fail_hooks.restored.load(Ordering::SeqCst));
    assert_eq!(
        fs::read_to_string(server_dir.join("core.txt")).unwrap(),
        "0.16.0"
    );
    assert_eq!(
        ServerRegistryStore::new(&root)
            .find(&ServerName::parse("Main").unwrap())
            .unwrap()
            .unwrap()
            .loader_version(),
        "0.16.0"
    );

    // 啟動驗證成功必須更新版本且不觸發回復
    let outcome = ServerUpgradeWorkflow::execute(
        &root,
        &cfg,
        MinecraftVersion::parse("1.21.4").unwrap(),
        "0.16.10",
        &ok_hooks,
    )
    .unwrap();
    assert!(!ok_hooks.restored.load(Ordering::SeqCst));
    assert_eq!(
        outcome.updated_config.minecraft_version().as_str(),
        "1.21.4"
    );
    assert_eq!(outcome.updated_config.loader_version(), "0.16.10");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn upgrade_reports_partial_rollback_when_restore_backup_fails() {
    struct FailRestoreHooks {
        backup_zip: PathBuf,
    }
    impl UpgradeHooks for FailRestoreHooks {
        fn create_pre_upgrade_backup(&self, _config: &ServerConfig) -> CoreResult<PathBuf> {
            Ok(self.backup_zip.clone())
        }
        fn apply_new_core(
            &self,
            _config: &ServerConfig,
            _target_mc: &MinecraftVersion,
            _target_loader_ver: &str,
        ) -> CoreResult<()> {
            Ok(())
        }
        fn verify_server_boots(&self, _server_dir: &Path) -> CoreResult<bool> {
            Ok(false)
        }
        fn restore_backup(&self, _config: &ServerConfig, _backup_zip: &Path) -> CoreResult<()> {
            Err(msm_core::CoreError::backup("磁碟空間不足"))
        }
    }

    let root = make_temp_dir("fail_restore");
    let server_dir = root.join("Main");
    fs::create_dir_all(&server_dir).unwrap();
    let cfg = sample_config(&server_dir);
    ServerRegistryStore::new(&root).set(&cfg).unwrap();
    let backup_zip = root.join("b_fail.zip");
    let hooks = FailRestoreHooks {
        backup_zip: backup_zip.clone(),
    };

    let err = ServerUpgradeWorkflow::execute(
        &root,
        &cfg,
        MinecraftVersion::parse("1.21.4").unwrap(),
        "0.16.10",
        &hooks,
    )
    .unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("自動回復未完全成功"), "實際訊息：{msg}");
    assert!(msg.contains("磁碟空間不足"), "實際訊息：{msg}");
    assert!(
        msg.contains(&backup_zip.display().to_string()),
        "應包含備份檔路徑：{msg}"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn upgrade_skips_rollback_when_verify_process_kill_fails() {
    struct KillFailHooks {
        backup_zip: PathBuf,
        restored: AtomicBool,
    }
    impl UpgradeHooks for KillFailHooks {
        fn create_pre_upgrade_backup(&self, _config: &ServerConfig) -> CoreResult<PathBuf> {
            Ok(self.backup_zip.clone())
        }
        fn apply_new_core(
            &self,
            _config: &ServerConfig,
            _target_mc: &MinecraftVersion,
            _target_loader_ver: &str,
        ) -> CoreResult<()> {
            Ok(())
        }
        fn verify_server_boots(&self, _server_dir: &Path) -> CoreResult<bool> {
            Err(msm_core::CoreError::process(
                "驗證行程未確認退出：強制終止失敗：Access denied",
            ))
        }
        fn restore_backup(&self, _config: &ServerConfig, _backup_zip: &Path) -> CoreResult<()> {
            self.restored.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    let root = make_temp_dir("kill_fail");
    let server_dir = root.join("Main");
    fs::create_dir_all(&server_dir).unwrap();
    let cfg = sample_config(&server_dir);
    ServerRegistryStore::new(&root).set(&cfg).unwrap();
    let hooks = KillFailHooks {
        backup_zip: root.join("b_kill.zip"),
        restored: AtomicBool::new(false),
    };

    let err = ServerUpgradeWorkflow::execute(
        &root,
        &cfg,
        MinecraftVersion::parse("1.21.4").unwrap(),
        "0.16.10",
        &hooks,
    )
    .unwrap_err();
    assert!(
        !hooks.restored.load(Ordering::SeqCst),
        "驗證行程未能確認終止時禁止執行備份回復"
    );
    assert!(err.to_string().contains("已中止自動回復"));

    let _ = fs::remove_dir_all(&root);
}
