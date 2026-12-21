use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use msm_infra::{RuntimePaths, SafeFileSystem};

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("msm_safe_fs_{label}_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn sanitize_relative_path_rejects_traversal_and_reserved_names() {
    assert!(SafeFileSystem::sanitize_relative_path("mods/fabric-api.jar", false).is_ok());
    assert!(SafeFileSystem::sanitize_relative_path("world/", true).is_ok());

    for bad in [
        "",
        "../secret.txt",
        "world/../../evil",
        "/abs/path",
        "\\abs\\path",
        "C:file.txt",
        "CON",
        "mods/NUL.jar",
        "dir/file.",
        "dir/file ",
        "a<b>c",
        "a//b",
    ] {
        assert!(
            SafeFileSystem::sanitize_relative_path(bad, true).is_err(),
            "應拒絕不安全路徑：{bad}"
        );
    }
}

#[test]
fn resolve_under_root_and_open_read_work() {
    let root = make_temp_dir("under_root");
    let sub = root.join("config");
    fs::create_dir_all(&sub).unwrap();
    let file = sub.join("app.txt");
    SafeFileSystem::write_atomic(&file, b"hello world").unwrap();

    let resolved = SafeFileSystem::resolve_under_root(&root, "config/app.txt").unwrap();
    assert_eq!(resolved, file);
    assert!(SafeFileSystem::resolve_under_root(&root, "../escape.txt").is_err());

    let _opened = SafeFileSystem::open_read_under(&root, "config/app.txt").unwrap();
    let bytes = SafeFileSystem::read_bytes_bounded(&file, 64).unwrap();
    assert_eq!(bytes, b"hello world");
    assert!(SafeFileSystem::read_bytes_bounded(&file, 5).is_err());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn atomic_write_replaces_and_preserve_corrupt_creates_distinct_bad_files() {
    let root = make_temp_dir("atomic");
    let target = root.join("servers.json");
    SafeFileSystem::write_atomic(&target, b"v1").unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"v1");

    SafeFileSystem::write_atomic(&target, b"v2-longer").unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"v2-longer");

    let bad1 = SafeFileSystem::preserve_corrupt_file(&target).unwrap();
    let bad2 = SafeFileSystem::preserve_corrupt_file(&target).unwrap();
    assert_ne!(bad1, bad2);
    assert!(bad1.exists() && bad2.exists());
    assert_eq!(fs::read(&bad1).unwrap(), b"v2-longer");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn bounded_tree_enumeration_and_retry_work() {
    let root = make_temp_dir("enum");
    fs::create_dir_all(root.join("a/b")).unwrap();
    fs::write(root.join("a/1.txt"), b"1").unwrap();
    fs::write(root.join("a/b/2.txt"), b"22").unwrap();

    let all = SafeFileSystem::enumerate_tree_bounded(&root, 10, 5).unwrap();
    assert!(all.len() >= 4);
    assert!(SafeFileSystem::enumerate_tree_bounded(&root, 2, 5).is_err());

    let mut attempts = 0;
    let value = SafeFileSystem::retry_on_transient_io(3, Duration::from_millis(1), || {
        attempts += 1;
        if attempts < 2 {
            Err(io::Error::from_raw_os_error(32))
        } else {
            Ok(42)
        }
    })
    .unwrap();
    assert_eq!(value, 42);
    assert_eq!(attempts, 2);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn runtime_paths_enforce_absolute_override() {
    assert!(RuntimePaths::resolve_user_data_dir(Some("relative/path"), None, None).is_err());
    let custom =
        RuntimePaths::resolve_user_data_dir(Some("D:\\MsmData"), Some("C:\\Local"), None).unwrap();
    assert_eq!(custom, PathBuf::from("D:\\MsmData"));

    let fallback = RuntimePaths::resolve_user_data_dir(None, Some("C:\\Local"), None).unwrap();
    assert_eq!(
        fallback,
        PathBuf::from("C:\\Local\\Programs\\MinecraftServerManager")
    );
}
