use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

use msm_win32::{
    final_path_by_handle, is_reparse_point, open_file_no_reparse, replace_file_atomic,
    strip_extended_length_prefix,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("系統時間異常")
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("{prefix}_{}_{seq}_{nanos}", std::process::id()));
        fs::create_dir_all(&path).expect("建立暫存目錄失敗");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn strip_extended_prefix_handles_drive_and_unc() {
    assert_eq!(
        strip_extended_length_prefix(r"\\?\C:\foo\bar.txt"),
        r"C:\foo\bar.txt"
    );
    assert_eq!(
        strip_extended_length_prefix(r"\\?\UNC\server\share\a.txt"),
        r"\\server\share\a.txt"
    );
    assert_eq!(
        strip_extended_length_prefix(r"C:\plain.txt"),
        r"C:\plain.txt"
    );
}

#[test]
fn open_no_reparse_and_atomic_replace_work() {
    let dir = TempDir::new("msm_fs_handle");
    let target = dir.0.join("data.txt");
    let replacement = dir.0.join("data.txt.tmp");

    {
        let mut f = open_file_no_reparse(&replacement, true, true).expect("建立暫存檔失敗");
        f.write_all(b"first").expect("寫入失敗");
        let final_path = final_path_by_handle(&f).expect("取得最終路徑失敗");
        assert!(final_path.ends_with("data.txt.tmp"));
    }

    assert!(!is_reparse_point(&replacement).expect("查詢屬性失敗"));
    assert!(is_reparse_point(&dir.0.join("nonexistent.txt")).is_err());

    // 目標不存在：透過 MoveFileExW 移動
    replace_file_atomic(&target, &replacement).expect("原子建立替換失敗");
    assert_eq!(fs::read_to_string(&target).expect("讀取失敗"), "first");

    // 目標已存在：透過 ReplaceFileW 覆蓋替換
    fs::write(&replacement, b"second").expect("寫入新內容失敗");
    replace_file_atomic(&target, &replacement).expect("原子覆蓋替換失敗");

    let mut content = String::new();
    let mut rf = open_file_no_reparse(&target, false, false).expect("讀取開檔失敗");
    rf.read_to_string(&mut content).expect("讀取失敗");
    assert_eq!(content, "second");
}
