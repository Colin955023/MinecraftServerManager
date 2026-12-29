//! 安全檔案系統操作（防路徑逃逸、Reparse Point / Junction、TOCTOU 與原子寫入）。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use msm_core::{CoreError, CoreResult, FileSystemPort};
use msm_domain::is_windows_device_name;
use msm_win32::fs_handle::{
    final_path_by_handle, is_reparse_point, open_file_no_reparse, replace_file_atomic,
    strip_extended_length_prefix,
};

/// Windows 暫存檔名序號。
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_SHARING_VIOLATION: i32 = 32;
const ERROR_LOCK_VIOLATION: i32 = 33;

/// 目錄樹列舉項目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSystemEntry {
    pub full_path: PathBuf,
    pub relative_path: PathBuf,
    pub is_dir: bool,
    pub len: u64,
    pub is_reparse_point: bool,
}

/// 統一封裝所有檔案系統邊界檢查與原子寫入。
#[derive(Debug, Default, Clone, Copy)]
pub struct SafeFileSystem;

impl SafeFileSystem {
    /// 驗證目錄路徑沿途不含 Reparse Point；必要時先逐層檢查再建立。
    pub fn resolve_stable_directory(path: &Path, create: bool) -> CoreResult<PathBuf> {
        let full = normalize_absolute(path)?;
        if create {
            ensure_no_reparse_along_path(&full)?;
            fs::create_dir_all(&full).map_err(|e| CoreError::io(format!("建立目錄失敗：{e}")))?;
        }
        if !full.is_dir() {
            return Err(CoreError::io(format!("目錄不存在：{}", full.display())));
        }
        ensure_no_reparse_along_path(&full)?;
        Ok(full)
    }

    /// 驗證一般檔案路徑（上層目錄沿途與目標本身皆不可為 Reparse Point）。
    pub fn resolve_stable_path(path: &Path, create_parent: bool) -> CoreResult<PathBuf> {
        let full = normalize_absolute(path)?;
        if let Some(parent) = full.parent()
            && !parent.as_os_str().is_empty()
        {
            Self::resolve_stable_directory(parent, create_parent)?;
        }
        if full.exists() || is_reparse_or_err(&full) {
            ensure_not_reparse(&full)?;
        }
        Ok(full)
    }

    /// 清理並驗證來自外部（如 ZIP 或清單）的相對路徑；拒絕磁碟代號、根路徑、..、保留裝置名與非法字元。
    pub fn sanitize_relative_path(
        raw_path: &str,
        allow_trailing_separator: bool,
    ) -> CoreResult<PathBuf> {
        if raw_path.is_empty() {
            return Err(CoreError::validation("相對路徑不可為空"));
        }
        if raw_path.starts_with(['/', '\\']) || raw_path.contains(':') {
            return Err(CoreError::validation(format!(
                "拒絕不安全的絕對或含磁碟代號路徑：{raw_path}"
            )));
        }

        let trimmed = if allow_trailing_separator {
            raw_path.trim_end_matches(['/', '\\'])
        } else {
            raw_path
        };
        if trimmed.is_empty() {
            return Err(CoreError::validation(format!("相對路徑無效：{raw_path}")));
        }

        let mut out = PathBuf::new();
        for part in trimmed.split(['/', '\\']) {
            if part.is_empty()
                || part == "."
                || part == ".."
                || part.ends_with(['.', ' '])
                || contains_invalid_relative_char(part)
                || is_windows_device_name(part)
            {
                return Err(CoreError::validation(format!(
                    "拒絕不安全的路徑段落：{raw_path}"
                )));
            }
            out.push(part);
        }
        Ok(out)
    }

    /// 解析 root 之下的相對路徑，確認結果嚴格位於 root 邊界內且沿途無 Reparse Point。
    pub fn resolve_under_root(root: &Path, relative: &str) -> CoreResult<PathBuf> {
        let stable_root = Self::resolve_stable_directory(root, false)?;
        let sanitized = Self::sanitize_relative_path(relative, false)?;
        let candidate = stable_root.join(sanitized);
        if !is_same_or_descendant(&stable_root, &candidate) {
            return Err(CoreError::validation(format!(
                "路徑逃逸出根目錄邊界：{relative}"
            )));
        }
        if let Some(parent) = candidate.parent()
            && parent != stable_root
            && parent.exists()
        {
            ensure_no_reparse_along_path(parent)?;
        }
        if candidate.exists() || is_reparse_or_err(&candidate) {
            ensure_not_reparse(&candidate)?;
        }
        Ok(candidate)
    }

    /// 於 root 下安全開檔讀取：以 Handle 驗證非 Reparse Point，且最終真實路徑位於 canonical root 內。
    pub fn open_read_under(root: &Path, relative: &str) -> CoreResult<File> {
        let stable_root = Self::resolve_stable_directory(root, false)?;
        let canonical_root = canonical_dir_path(&stable_root)?;
        let target = Self::resolve_under_root(&stable_root, relative)?;
        let file = open_file_no_reparse(&target, false, false)
            .map_err(|e| CoreError::io(format!("無法安全開啟檔案 {}：{e}", target.display())))?;
        let final_path = final_path_by_handle(&file)
            .map_err(|e| CoreError::io(format!("無法驗證檔案真實路徑：{e}")))?;
        if !is_same_or_descendant(&canonical_root, &final_path) {
            return Err(CoreError::validation(format!(
                "檔案真實路徑逃逸出根目錄：{}",
                final_path.display()
            )));
        }
        Ok(file)
    }

    /// 以安全 Handle 與大小上限讀取檔案位元組（防超大檔 OOM）。
    pub fn read_bytes_bounded(path: &Path, max_bytes: u64) -> CoreResult<Vec<u8>> {
        let stable = Self::resolve_stable_path(path, false)?;
        let file = open_file_no_reparse(&stable, false, false)
            .map_err(|e| CoreError::io(format!("無法開啟檔案 {}：{e}", stable.display())))?;
        let meta = file
            .metadata()
            .map_err(|e| CoreError::io(format!("無法讀取檔案資訊：{e}")))?;
        if meta.len() > max_bytes {
            return Err(CoreError::validation(format!(
                "檔案大小 {} 位元組超過上限 {max_bytes}",
                meta.len()
            )));
        }

        let mut buf = Vec::with_capacity(meta.len().min(1024 * 1024) as usize);
        let mut reader = file.take(max_bytes.saturating_add(1));
        reader
            .read_to_end(&mut buf)
            .map_err(|e| CoreError::io(format!("讀取檔案失敗：{e}")))?;
        if buf.len() as u64 > max_bytes {
            return Err(CoreError::validation(format!(
                "檔案實際讀取大小超過上限 {max_bytes}"
            )));
        }
        Ok(buf)
    }

    /// 建立與目標同目錄的唯一暫存檔路徑。
    pub fn create_temp_sibling_path(target: &Path) -> PathBuf {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let file_name = target.file_name().and_then(|s| s.to_str()).unwrap_or("tmp");
        let pid = std::process::id();
        let temp_name = format!(".{file_name}.{pid}.{nanos}.{seq}.tmp");
        target
            .parent()
            .map_or_else(|| PathBuf::from(&temp_name), |p| p.join(&temp_name))
    }

    /// 原子寫入檔案：先寫同目錄暫存檔並 sync_all，再以 replace_file_atomic 取代目標。
    pub fn write_atomic(path: &Path, data: &[u8]) -> CoreResult<()> {
        let stable = Self::resolve_stable_path(path, true)?;
        let temp_path = Self::create_temp_sibling_path(&stable);

        let write_result = (|| -> io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp_path)?;
            file.write_all(data)?;
            file.sync_all()?;
            drop(file);
            let mut last_err = None;
            for attempt in 0..5u64 {
                match replace_file_atomic(&stable, &temp_path) {
                    Ok(()) => {
                        last_err = None;
                        break;
                    }
                    Err(err) => {
                        let code = err.raw_os_error();
                        // Windows 暫時性檔案鎖定／移除衝突（ERROR_SHARING_VIOLATION=32, ERROR_UNABLE_TO_REMOVE_REPLACED=1175）
                        if attempt < 4 && matches!(code, Some(32) | Some(1175)) {
                            std::thread::sleep(std::time::Duration::from_millis(
                                25 * (attempt + 1),
                            ));
                            last_err = Some(err);
                            continue;
                        }
                        return Err(err);
                    }
                }
            }
            if let Some(err) = last_err {
                return Err(err);
            }
            Ok(())
        })();

        if let Err(err) = write_result {
            Self::try_delete_file(&temp_path);
            return Err(CoreError::io(format!(
                "原子寫入檔案失敗 {}：{err}",
                stable.display()
            )));
        }
        Ok(())
    }

    /// 將損毀或無法解析的檔案另存新檔為 .bad（若已存在則加上序號避免覆蓋既有證據）。
    pub fn preserve_corrupt_file(path: &Path) -> CoreResult<PathBuf> {
        let stable = Self::resolve_stable_path(path, false)?;
        let mut candidate = PathBuf::from(format!("{}.bad", stable.display()));
        let mut index = 1u32;
        while candidate.exists() {
            candidate = PathBuf::from(format!("{}.bad.{index}", stable.display()));
            index = index.saturating_add(1);
        }
        fs::copy(&stable, &candidate)
            .map_err(|e| CoreError::io(format!("備份損毀檔案失敗：{e}")))?;
        Ok(candidate)
    }

    /// 有界遞迴列舉目錄樹：跳過 Reparse Point 目錄並限制總項目數與深度。
    pub fn enumerate_tree_bounded(
        root: &Path,
        max_entries: usize,
        max_depth: usize,
    ) -> CoreResult<Vec<FileSystemEntry>> {
        let stable_root = Self::resolve_stable_directory(root, false)?;
        let mut entries = Vec::new();
        let mut stack: Vec<(PathBuf, usize)> = vec![(stable_root.clone(), 0)];

        while let Some((dir, depth)) = stack.pop() {
            let read_dir = fs::read_dir(&dir)
                .map_err(|e| CoreError::io(format!("列舉目錄失敗 {}：{e}", dir.display())))?;
            for item in read_dir {
                let entry = item.map_err(|e| CoreError::io(format!("讀取目錄項目失敗：{e}")))?;
                let path = entry.path();
                let meta = fs::symlink_metadata(&path)
                    .map_err(|e| CoreError::io(format!("讀取項目屬性失敗：{e}")))?;
                let is_reparse = {
                    use std::os::windows::fs::MetadataExt;
                    (meta.file_attributes() & msm_win32::FILE_ATTRIBUTE_REPARSE_POINT) != 0
                };
                let is_dir = meta.is_dir() && !is_reparse;
                let rel = path
                    .strip_prefix(&stable_root)
                    .map_or_else(|_| path.clone(), Path::to_path_buf);

                if entries.len() >= max_entries {
                    return Err(CoreError::validation(format!(
                        "目錄項目數量超過上限 {max_entries}"
                    )));
                }
                entries.push(FileSystemEntry {
                    full_path: path.clone(),
                    relative_path: rel,
                    is_dir,
                    len: if is_dir { 0 } else { meta.len() },
                    is_reparse_point: is_reparse,
                });

                if is_dir {
                    if depth < max_depth {
                        stack.push((path, depth + 1));
                    } else if fs::read_dir(&path)
                        .map_err(|e| {
                            CoreError::io(format!("檢查目錄深度失敗 {}：{e}", path.display()))
                        })?
                        .next()
                        .is_some()
                    {
                        return Err(CoreError::validation(format!(
                            "目錄深度超過上限 {max_depth}：{}",
                            path.display()
                        )));
                    }
                }
            }
        }

        entries.sort_unstable_by(|a, b| a.relative_path.cmp(&b.relative_path));
        Ok(entries)
    }

    /// 判斷 I/O 錯誤是否屬於 Windows 短暫檔案鎖定或存取衝突。
    pub fn is_transient_io_error(err: &io::Error) -> bool {
        matches!(
            err.raw_os_error(),
            Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION | ERROR_ACCESS_DENIED)
        ) || matches!(
            err.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::PermissionDenied
        )
    }

    /// 對 Windows 短暫檔案鎖定／sharing violation 執行有限次數重試。
    pub fn retry_on_transient_io<T, F>(
        max_retries: usize,
        base_delay: Duration,
        mut op: F,
    ) -> io::Result<T>
    where
        F: FnMut() -> io::Result<T>,
    {
        let mut attempt = 0usize;
        loop {
            match op() {
                Ok(val) => return Ok(val),
                Err(err) if attempt < max_retries && Self::is_transient_io_error(&err) => {
                    attempt += 1;
                    let delay = base_delay.saturating_mul(attempt as u32);
                    thread::sleep(delay);
                }
                Err(err) => return Err(err),
            }
        }
    }

    /// UTF-8 BOM 位元組序列。
    pub const UTF8_BOM: &'static [u8] = &[0xEF, 0xBB, 0xBF];

    /// 去除選填的 UTF-8 BOM 前綴。
    pub fn strip_utf8_bom(bytes: &[u8]) -> &[u8] {
        bytes.strip_prefix(Self::UTF8_BOM).unwrap_or(bytes)
    }

    /// 盡力刪除檔案；失敗時忽略（僅供清理暫存檔）。
    pub fn try_delete_file(path: &Path) {
        let _ = fs::remove_file(path);
    }

    /// 驗證目標及其祖先目錄皆非符號連結／Junction 後安全刪除單一檔案。
    pub fn remove_file_checked(path: &Path) -> CoreResult<()> {
        let stable = Self::resolve_stable_path(path, false)?;
        if msm_win32::is_reparse_point(&stable).unwrap_or(true) {
            return Err(CoreError::validation(format!(
                "拒絕刪除符號連結或特殊檔案：{}",
                stable.display()
            )));
        }
        fs::remove_file(&stable).map_err(|e| CoreError::io(format!("刪除檔案失敗：{e}")))
    }

    /// 驗證目標與根目錄皆為無符號連結／Junction 之穩定路徑，且目標嚴格位於 `root` 之下後安全遞迴刪除目錄。
    pub fn remove_dir_under_root(root: &Path, target: &Path) -> CoreResult<()> {
        let stable_root = Self::resolve_stable_directory(root, false)?;
        let stable_target = Self::resolve_stable_directory(target, false)?;
        if !Self::is_strict_descendant(&stable_target, &stable_root) {
            return Err(CoreError::validation(format!(
                "拒絕刪除超出根目錄的目標：{}",
                stable_target.display()
            )));
        }
        if msm_win32::is_reparse_point(&stable_target).unwrap_or(true) {
            return Err(CoreError::validation(format!(
                "拒絕刪除符號連結或 Junction 目錄：{}",
                stable_target.display()
            )));
        }
        fs::remove_dir_all(&stable_target).map_err(|e| CoreError::io(format!("刪除目錄失敗：{e}")))
    }

    /// 驗證來源與目標路徑（含祖先目錄與失效符號連結）皆穩定且不含符號連結後安全複製單一檔案（不覆寫既有目標）。
    pub fn copy_file_checked(src: &Path, dst: &Path) -> CoreResult<u64> {
        let stable_src = Self::resolve_stable_path(src, false)?;
        let stable_dst = Self::resolve_stable_path(dst, true)?;
        if stable_dst.symlink_metadata().is_ok() {
            return Err(CoreError::validation(format!(
                "目標已存在同名檔案：{}",
                stable_dst.display()
            )));
        }
        fs::copy(&stable_src, &stable_dst).map_err(|e| CoreError::io(format!("複製檔案失敗：{e}")))
    }

    /// 驗證來源與目標路徑（含祖先目錄與失效符號連結）皆穩定且不含符號連結後安全改名／移動單一檔案。
    pub fn rename_file_checked(src: &Path, dst: &Path) -> CoreResult<()> {
        let stable_src = Self::resolve_stable_path(src, false)?;
        let stable_dst = Self::resolve_stable_path(dst, true)?;
        fs::rename(&stable_src, &stable_dst)
            .map_err(|e| CoreError::io(format!("移動檔案失敗：{e}")))
    }
}

impl FileSystemPort for SafeFileSystem {
    fn resolve_stable_directory(&self, path: &Path, create: bool) -> CoreResult<PathBuf> {
        Self::resolve_stable_directory(path, create)
    }

    fn read_bytes_bounded(&self, path: &Path, max_bytes: u64) -> CoreResult<Vec<u8>> {
        Self::read_bytes_bounded(path, max_bytes)
    }

    fn write_atomic(&self, path: &Path, data: &[u8]) -> CoreResult<()> {
        Self::write_atomic(path, data)
    }

    fn preserve_corrupt_file(&self, path: &Path) -> CoreResult<PathBuf> {
        Self::preserve_corrupt_file(path)
    }
}

impl SafeFileSystem {
    /// 判斷 candidate 是否與 base 相同或為其子路徑（不分大小寫並剝除長路徑字首）。
    pub fn is_same_or_descendant(candidate: &Path, base: &Path) -> bool {
        is_same_or_descendant(base, candidate)
    }

    /// 判斷 candidate 是否為 base 的嚴格子路徑（排除完全相等）。
    pub fn is_strict_descendant(candidate: &Path, base: &Path) -> bool {
        let base_s = normalize_cmp_str(base);
        let cand_s = normalize_cmp_str(candidate);
        cand_s != base_s
            && cand_s.starts_with(&base_s)
            && cand_s
                .as_bytes()
                .get(base_s.len())
                .is_some_and(|&b| b == b'\\' || b == b'/')
    }

    /// 驗證單層檔案名稱（禁止路徑分隔、穿越、..、保留字元與 Windows 保留裝置名）。
    pub fn sanitize_single_file_name(file_name: &str) -> CoreResult<String> {
        let rel = Self::sanitize_relative_path(file_name, false)?;
        let rel_str = rel.to_string_lossy().into_owned();
        if rel_str.contains('/') || rel_str.contains('\\') {
            return Err(CoreError::validation(format!(
                "檔名不可包含路徑階層：{file_name}"
            )));
        }
        Ok(rel_str)
    }

    /// 以有界方式遞迴複製目錄樹（略過 Reparse Point），回傳複製的檔案數量。
    pub fn copy_tree_bounded(
        src: &Path,
        dst: &Path,
        max_entries: usize,
        max_depth: usize,
    ) -> CoreResult<usize> {
        Self::copy_tree_bounded_with_progress(src, dst, max_entries, max_depth, |_, _| {})
    }

    /// 以有界方式遞迴複製目錄樹，並透過 `on_progress(done, total)` 回報檔案複製進度。
    pub fn copy_tree_bounded_with_progress<F>(
        src: &Path,
        dst: &Path,
        max_entries: usize,
        max_depth: usize,
        mut on_progress: F,
    ) -> CoreResult<usize>
    where
        F: FnMut(usize, usize),
    {
        Self::resolve_stable_directory(dst, true)?;
        let entries = Self::enumerate_tree_bounded(src, max_entries, max_depth)?;
        let total_files = entries
            .iter()
            .filter(|e| !e.is_reparse_point && !e.is_dir)
            .count();
        let mut copied = 0usize;
        let mut verified_parents: std::collections::HashSet<PathBuf> =
            std::collections::HashSet::new();
        verified_parents.insert(dst.to_path_buf());
        for entry in entries {
            if entry.is_reparse_point {
                continue;
            }
            let target = dst.join(&entry.relative_path);
            if entry.is_dir {
                if !verified_parents.contains(&target) {
                    Self::resolve_stable_directory(&target, true)?;
                    verified_parents.insert(target);
                }
            } else {
                if let Some(parent) = target.parent()
                    && !verified_parents.contains(parent)
                {
                    Self::resolve_stable_directory(parent, true)?;
                    verified_parents.insert(parent.to_path_buf());
                }
                fs::copy(&entry.full_path, &target).map_err(|e| {
                    CoreError::io(format!("複製檔案失敗 {}：{e}", target.display()))
                })?;
                copied += 1;
                if copied == 1 || copied == total_files || copied.is_multiple_of(8) {
                    on_progress(copied, total_files);
                }
            }
        }
        Ok(copied)
    }
}

pub(crate) fn normalize_absolute(path: &Path) -> CoreResult<PathBuf> {
    if path.as_os_str().is_empty() {
        return Err(CoreError::validation("路徑不可為空"));
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| CoreError::io(format!("無法取得目前目錄：{e}")))?
            .join(path)
    };
    let mut normalized = PathBuf::new();
    for component in abs.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    let stripped = strip_extended_length_prefix(&normalized.to_string_lossy());
    Ok(PathBuf::from(stripped))
}

fn canonical_dir_path(dir: &Path) -> CoreResult<PathBuf> {
    let raw = fs::canonicalize(dir)
        .map_err(|e| CoreError::io(format!("無法解析目錄真實路徑 {}：{e}", dir.display())))?;
    let stripped = strip_extended_length_prefix(&raw.to_string_lossy());
    Ok(PathBuf::from(stripped))
}

fn ensure_no_reparse_along_path(path: &Path) -> CoreResult<()> {
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component.as_os_str());
        if matches!(component, Component::Prefix(_) | Component::RootDir) {
            continue;
        }
        ensure_not_reparse(&current)?;
    }
    Ok(())
}

fn ensure_not_reparse(path: &Path) -> CoreResult<()> {
    match is_reparse_point(path) {
        Ok(true) => Err(CoreError::validation(format!(
            "拒絕存取符號連結或 Junction：{}",
            path.display()
        ))),
        Ok(false) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(CoreError::io(format!(
            "無法檢查路徑屬性 {}：{err}",
            path.display()
        ))),
    }
}

fn is_reparse_or_err(path: &Path) -> bool {
    match is_reparse_point(path) {
        Ok(flag) => flag,
        Err(err) => err.kind() != io::ErrorKind::NotFound,
    }
}

fn contains_invalid_relative_char(segment: &str) -> bool {
    segment
        .chars()
        .any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\0'..='\u{1f}'))
}

fn normalize_cmp_str(path: &Path) -> String {
    strip_extended_length_prefix(&path.to_string_lossy())
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn is_same_or_descendant(base: &Path, candidate: &Path) -> bool {
    let base_s = normalize_cmp_str(base);
    let cand_s = normalize_cmp_str(candidate);
    if cand_s == base_s {
        return true;
    }
    cand_s.starts_with(&base_s)
        && cand_s
            .as_bytes()
            .get(base_s.len())
            .is_some_and(|&b| b == b'\\' || b == b'/')
}
