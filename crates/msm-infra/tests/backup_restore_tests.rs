use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use msm_core::BackupMode;
use msm_infra::servers::ServerBackupService;

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("msm_backup_{label}_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn rejects_internal_backup_directory_and_prunes_old_backups() {
    let root = make_temp_dir("prune");
    let servers_root = root.join("servers");
    let server_dir = servers_root.join("Survival");
    let backup_dir = root.join("ExternalBackups");
    fs::create_dir_all(&server_dir).unwrap();
    fs::write(server_dir.join("server.properties"), b"motd=v1").unwrap();

    // 拒絕備份目錄在伺服器目錄內部或相等
    assert!(ServerBackupService::validate_external_backup_dir(&server_dir, &server_dir).is_err());
    assert!(
        ServerBackupService::validate_external_backup_dir(&server_dir, &server_dir.join("backups"))
            .is_err()
    );

    let svc = ServerBackupService::new(&servers_root);
    let _b1 = svc
        .create_backup(
            "Survival",
            &server_dir,
            &backup_dir,
            BackupMode::Offline,
            Some(2),
        )
        .unwrap();
    thread::sleep(Duration::from_millis(20));
    let _b2 = svc
        .create_backup(
            "Survival",
            &server_dir,
            &backup_dir,
            BackupMode::Live,
            Some(2),
        )
        .unwrap();
    thread::sleep(Duration::from_millis(20));
    let b3 = svc
        .create_backup(
            "Survival",
            &server_dir,
            &backup_dir,
            BackupMode::Offline,
            Some(2),
        )
        .unwrap();
    assert_eq!(b3.pruned_files.len(), 1);
    assert_eq!(svc.list_backups("Survival", &backup_dir).unwrap().len(), 2);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn restore_preserves_live_logs_and_crash_reports_and_guards_corrupt_zip() {
    let root = make_temp_dir("restore");
    let servers_root = root.join("servers");
    let server_dir = servers_root.join("Survival");
    let backup_dir = root.join("Backups");
    fs::create_dir_all(server_dir.join("logs")).unwrap();
    fs::create_dir_all(server_dir.join("crash-reports")).unwrap();
    fs::write(server_dir.join("world.txt"), b"v1").unwrap();
    fs::write(server_dir.join("logs/latest.log"), b"old-log").unwrap();

    let svc = ServerBackupService::new(&servers_root);
    let backup = svc
        .create_backup(
            "Survival",
            &server_dir,
            &backup_dir,
            BackupMode::Offline,
            None,
        )
        .unwrap();

    // 模擬後續變更與新增現場診斷檔
    fs::write(server_dir.join("world.txt"), b"v2-modified").unwrap();
    fs::write(server_dir.join("logs/latest.log"), b"live-latest-log").unwrap();
    fs::write(
        server_dir.join("crash-reports/crash-1.txt"),
        b"crash-detail",
    )
    .unwrap();

    // 損毀壓縮檔還原必須失敗且保留現況
    fs::write(backup_dir.join("Survival_backup_999.zip"), b"not-a-zip").unwrap();
    assert!(
        svc.restore_backup(
            "Survival",
            "Survival_backup_999.zip",
            &backup_dir,
            &server_dir
        )
        .is_err()
    );
    assert_eq!(
        fs::read(server_dir.join("world.txt")).unwrap(),
        b"v2-modified"
    );

    // 正常還原必須回復 world.txt=v1，並保留現場 logs 與 crash-reports
    svc.restore_backup("Survival", &backup.file_name, &backup_dir, &server_dir)
        .unwrap();
    assert_eq!(fs::read(server_dir.join("world.txt")).unwrap(), b"v1");
    assert_eq!(
        fs::read(server_dir.join("logs/latest.log")).unwrap(),
        b"live-latest-log"
    );
    assert_eq!(
        fs::read(server_dir.join("crash-reports/crash-1.txt")).unwrap(),
        b"crash-detail"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn list_backups_sorts_newest_created_first() {
    let root = make_temp_dir("sort_created");
    let servers_root = root.join("servers");
    let backup_dir = root.join("Backups");
    fs::create_dir_all(&servers_root).unwrap();
    fs::create_dir_all(&backup_dir).unwrap();

    let first = backup_dir.join("Srv_backup_20261223_010000_aaaaaa.zip");
    fs::write(&first, b"old").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    let second = backup_dir.join("Srv_backup_20261223_020000_bbbbbb.zip");
    fs::write(&second, b"new").unwrap();

    let list = ServerBackupService::new(&servers_root)
        .list_backups("Srv", &backup_dir)
        .unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(
        list[0].file_name().unwrap().to_str().unwrap(),
        "Srv_backup_20261223_020000_bbbbbb.zip"
    );
    assert_eq!(
        list[1].file_name().unwrap().to_str().unwrap(),
        "Srv_backup_20261223_010000_aaaaaa.zip"
    );

    let _ = fs::remove_dir_all(&root);
}
