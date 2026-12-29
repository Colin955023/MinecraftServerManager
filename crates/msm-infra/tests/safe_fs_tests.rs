use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use msm_infra::{RuntimePaths, SafeFileSystem};

mod common;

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
    let temp = common::TempTestDir::new("msm_safe_fs", "under_root");
    let root = temp.path();
    let sub = root.join("config");
    fs::create_dir_all(&sub).unwrap();
    let file = sub.join("app.txt");
    SafeFileSystem::write_atomic(&file, b"hello world").unwrap();

    let resolved = SafeFileSystem::resolve_under_root(root, "config/app.txt").unwrap();
    assert_eq!(resolved, file);
    assert!(SafeFileSystem::resolve_under_root(root, "../escape.txt").is_err());

    let _opened = SafeFileSystem::open_read_under(root, "config/app.txt").unwrap();
    let bytes = SafeFileSystem::read_bytes_bounded(&file, 64).unwrap();
    assert_eq!(bytes, b"hello world");
    assert!(SafeFileSystem::read_bytes_bounded(&file, 5).is_err());
}

#[test]
fn atomic_write_replaces_and_preserve_corrupt_creates_distinct_bad_files() {
    let temp = common::TempTestDir::new("msm_safe_fs", "atomic");
    let root = temp.path();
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
}

#[test]
fn bounded_tree_enumeration_and_retry_work() {
    let temp = common::TempTestDir::new("msm_safe_fs", "enum");
    let root = temp.path();
    fs::create_dir_all(root.join("a/b")).unwrap();
    fs::write(root.join("a/1.txt"), b"1").unwrap();
    fs::write(root.join("a/b/2.txt"), b"22").unwrap();

    let all = SafeFileSystem::enumerate_tree_bounded(root, 10, 5).unwrap();
    assert!(all.len() >= 4);
    assert!(SafeFileSystem::enumerate_tree_bounded(root, 2, 5).is_err());
    // 超過深度上限且目錄非空時應明確失敗，避免 Move／搬移靜默遺失深層檔案
    assert!(SafeFileSystem::enumerate_tree_bounded(root, 10, 1).is_err());
    // 剛好達到深度上限且僅有檔案（不含更深子項）時應允許通過
    assert!(SafeFileSystem::enumerate_tree_bounded(root, 10, 2).is_ok());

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

#[test]
fn checked_file_and_dir_ops_enforce_overwrite_and_root_boundary() {
    let temp = common::TempTestDir::new("msm_safe_fs", "checked_ops");
    let root = temp.path();
    let sub = root.join("sub");
    fs::create_dir_all(&sub).unwrap();
    let src = sub.join("src.txt");
    let dst = sub.join("dst.txt");
    fs::write(&src, b"data").unwrap();

    // copy_file_checked: 正常複製 + 拒絕覆寫既有目標
    assert_eq!(SafeFileSystem::copy_file_checked(&src, &dst).unwrap(), 4);
    assert!(SafeFileSystem::copy_file_checked(&src, &dst).is_err());

    // copy_file_checked: 帶 .. 路徑正規化後若指向既有檔案仍須拒絕覆寫
    assert!(SafeFileSystem::copy_file_checked(&src, &sub.join("../sub/dst.txt")).is_err());

    // rename_file_checked: 正常改名 + 拒絕不存在來源
    let renamed = sub.join("renamed.txt");
    SafeFileSystem::rename_file_checked(&dst, &renamed).unwrap();
    assert!(renamed.is_file());
    assert!(!dst.exists());
    assert!(SafeFileSystem::rename_file_checked(&dst, &sub.join("ghost.txt")).is_err());

    // remove_dir_under_root: 拒絕根目錄本身、.. 回到根目錄與超出根目錄之目標，允許嚴格子目錄
    let other_temp = common::TempTestDir::new("msm_safe_fs", "outside_root");
    assert!(SafeFileSystem::remove_dir_under_root(root, root).is_err());
    assert!(SafeFileSystem::remove_dir_under_root(root, other_temp.path()).is_err());
    assert!(SafeFileSystem::remove_dir_under_root(root, &sub.join("..")).is_err());
    SafeFileSystem::remove_dir_under_root(root, &sub).unwrap();
    assert!(!sub.exists());
}

#[test]
fn rename_file_checked_normalizes_parent_segments_and_rejects_invalid_sources() {
    let temp = common::TempTestDir::new("msm_safe_fs", "rename_checked");
    let root = temp.path();
    let sub = root.join("sub");
    fs::create_dir_all(&sub).unwrap();
    let src = sub.join("src.txt");
    fs::write(&src, b"payload").unwrap();

    // 來源與目標含 .. 時應先正規化再安全改名
    let normalized_src = sub.join("../sub/src.txt");
    let normalized_dst = sub.join("../sub/moved.txt");
    SafeFileSystem::rename_file_checked(&normalized_src, &normalized_dst).unwrap();
    assert!(!src.exists());
    assert_eq!(fs::read(sub.join("moved.txt")).unwrap(), b"payload");

    // 拒絕不存在的來源（含 .. 正規化後）
    assert!(
        SafeFileSystem::rename_file_checked(&sub.join("../sub/missing.txt"), &sub.join("out.txt"))
            .is_err()
    );

    // 拒絕非檔案來源（目錄不可改名為既有檔案目標）
    assert!(SafeFileSystem::rename_file_checked(&sub, &sub.join("moved.txt")).is_err());
}
