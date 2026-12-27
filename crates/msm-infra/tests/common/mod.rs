use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[allow(dead_code)]
pub struct TempTestDir(PathBuf);

#[allow(dead_code)]
impl TempTestDir {
    pub fn new(prefix: &str, label: &str) -> Self {
        Self(make_temp_dir(prefix, label))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn make_temp_dir(prefix: &str, label: &str) -> PathBuf {
    let pid = std::process::id();
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("{prefix}_{label}_{pid}_{seq}_{nanos}"));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}
