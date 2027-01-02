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

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_SHARING_VIOLATION: i32 = 32;
const ERROR_LOCK_VIOLATION: i32 = 33;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSystemEntry {
    pub full_path: PathBuf,
    pub relative_path: PathBuf,
    pub is_dir: bool,
    pub len: u64,
    pub is_reparse_point: bool,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SafeFileSystem;

impl SafeFileSystem {
    pub fn resolve_stable_directory(path: &Path, create: bool) -> CoreResult<PathBuf> {
        let full = normalize_absolute(path)?;
        if create {
            ensure_no_reparse_along_path(&full)?;
            fs::create_dir_all(&full)
                .map_err(|e| CoreError::io(format!("Failed to create directory: {e}")))?;
        }
        if !full.is_dir() {
            return Err(CoreError::io(format!(
                "Directory does not exist: {}",
                full.display()
            )));
        }
        ensure_no_reparse_along_path(&full)?;
        Ok(full)
    }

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

    pub fn sanitize_relative_path(
        raw_path: &str,
        allow_trailing_separator: bool,
    ) -> CoreResult<PathBuf> {
        if raw_path.is_empty() {
            return Err(CoreError::validation("Relative path cannot be empty"));
        }
        if raw_path.starts_with(['/', '\\']) || raw_path.contains(':') {
            return Err(CoreError::validation(format!(
                "Rejected unsafe absolute or drive-prefixed path: {raw_path}"
            )));
        }

        let trimmed = if allow_trailing_separator {
            raw_path.trim_end_matches(['/', '\\'])
        } else {
            raw_path
        };
        if trimmed.is_empty() {
            return Err(CoreError::validation(format!(
                "Invalid relative path: {raw_path}"
            )));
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
                    "Rejected unsafe path segment: {raw_path}"
                )));
            }
            out.push(part);
        }
        Ok(out)
    }

    pub fn resolve_under_root(root: &Path, relative: &str) -> CoreResult<PathBuf> {
        let stable_root = Self::resolve_stable_directory(root, false)?;
        let sanitized = Self::sanitize_relative_path(relative, false)?;
        let candidate = stable_root.join(sanitized);
        if !is_same_or_descendant(&stable_root, &candidate) {
            return Err(CoreError::validation(format!(
                "Path escapes root directory boundary: {relative}"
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

    pub fn open_read_under(root: &Path, relative: &str) -> CoreResult<File> {
        let stable_root = Self::resolve_stable_directory(root, false)?;
        let canonical_root = canonical_dir_path(&stable_root)?;
        let target = Self::resolve_under_root(&stable_root, relative)?;
        let file = open_file_no_reparse(&target, false, false).map_err(|e| {
            CoreError::io(format!(
                "Failed to safely open file {}: {e}",
                target.display()
            ))
        })?;
        let final_path = final_path_by_handle(&file)
            .map_err(|e| CoreError::io(format!("Failed to verify real file path: {e}")))?;
        if !is_same_or_descendant(&canonical_root, &final_path) {
            return Err(CoreError::validation(format!(
                "Real file path escapes root directory: {}",
                final_path.display()
            )));
        }
        Ok(file)
    }

    pub fn read_bytes_bounded(path: &Path, max_bytes: u64) -> CoreResult<Vec<u8>> {
        let stable = Self::resolve_stable_path(path, false)?;
        let file = open_file_no_reparse(&stable, false, false)
            .map_err(|e| CoreError::io(format!("Failed to open file {}: {e}", stable.display())))?;
        let meta = file
            .metadata()
            .map_err(|e| CoreError::io(format!("Failed to read file metadata: {e}")))?;
        if meta.len() > max_bytes {
            return Err(CoreError::validation(format!(
                "File size {} bytes exceeds limit {max_bytes}",
                meta.len()
            )));
        }

        let mut buf = Vec::with_capacity(meta.len().min(1024 * 1024) as usize);
        let mut reader = file.take(max_bytes.saturating_add(1));
        reader
            .read_to_end(&mut buf)
            .map_err(|e| CoreError::io(format!("Failed to read file: {e}")))?;
        if buf.len() as u64 > max_bytes {
            return Err(CoreError::validation(format!(
                "Actual bytes read exceed limit {max_bytes}"
            )));
        }
        Ok(buf)
    }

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
                "Atomic file write failed {}: {err}",
                stable.display()
            )));
        }
        Ok(())
    }

    pub fn preserve_corrupt_file(path: &Path) -> CoreResult<PathBuf> {
        let stable = Self::resolve_stable_path(path, false)?;
        let mut candidate = PathBuf::from(format!("{}.bad", stable.display()));
        let mut index = 1u32;
        while candidate.exists() {
            candidate = PathBuf::from(format!("{}.bad.{index}", stable.display()));
            index = index.saturating_add(1);
        }
        fs::copy(&stable, &candidate)
            .map_err(|e| CoreError::io(format!("Failed to back up corrupt file: {e}")))?;
        Ok(candidate)
    }

    pub fn enumerate_tree_bounded(
        root: &Path,
        max_entries: usize,
        max_depth: usize,
    ) -> CoreResult<Vec<FileSystemEntry>> {
        let stable_root = Self::resolve_stable_directory(root, false)?;
        let mut entries = Vec::new();
        let mut stack: Vec<(PathBuf, usize)> = vec![(stable_root.clone(), 0)];

        while let Some((dir, depth)) = stack.pop() {
            let read_dir = fs::read_dir(&dir).map_err(|e| {
                CoreError::io(format!(
                    "Failed to enumerate directory {}: {e}",
                    dir.display()
                ))
            })?;
            for item in read_dir {
                let entry = item
                    .map_err(|e| CoreError::io(format!("Failed to read directory entry: {e}")))?;
                let path = entry.path();
                let meta = fs::symlink_metadata(&path)
                    .map_err(|e| CoreError::io(format!("Failed to read entry metadata: {e}")))?;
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
                        "Directory entry count exceeds limit {max_entries}"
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
                            CoreError::io(format!(
                                "Failed to check directory depth {}: {e}",
                                path.display()
                            ))
                        })?
                        .next()
                        .is_some()
                    {
                        return Err(CoreError::validation(format!(
                            "Directory depth exceeds limit {max_depth}: {}",
                            path.display()
                        )));
                    }
                }
            }
        }

        entries.sort_unstable_by(|a, b| a.relative_path.cmp(&b.relative_path));
        Ok(entries)
    }

    pub fn is_transient_io_error(err: &io::Error) -> bool {
        matches!(
            err.raw_os_error(),
            Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION | ERROR_ACCESS_DENIED)
        ) || matches!(
            err.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::PermissionDenied
        )
    }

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

    pub const UTF8_BOM: &'static [u8] = &[0xEF, 0xBB, 0xBF];

    pub fn strip_utf8_bom(bytes: &[u8]) -> &[u8] {
        bytes.strip_prefix(Self::UTF8_BOM).unwrap_or(bytes)
    }

    pub fn try_delete_file(path: &Path) {
        let _ = fs::remove_file(path);
    }

    pub fn remove_file_checked(path: &Path) -> CoreResult<()> {
        let stable = Self::resolve_stable_path(path, false)?;
        if msm_win32::is_reparse_point(&stable).unwrap_or(true) {
            return Err(CoreError::validation(format!(
                "Refusing to delete symlink or special file: {}",
                stable.display()
            )));
        }
        fs::remove_file(&stable).map_err(|e| CoreError::io(format!("Failed to delete file: {e}")))
    }

    pub fn remove_dir_under_root(root: &Path, target: &Path) -> CoreResult<()> {
        let stable_root = Self::resolve_stable_directory(root, false)?;
        let stable_target = Self::resolve_stable_directory(target, false)?;
        if !Self::is_strict_descendant(&stable_target, &stable_root) {
            return Err(CoreError::validation(format!(
                "Refusing to delete target outside root directory: {}",
                stable_target.display()
            )));
        }
        if msm_win32::is_reparse_point(&stable_target).unwrap_or(true) {
            return Err(CoreError::validation(format!(
                "Refusing to delete symlink or junction directory: {}",
                stable_target.display()
            )));
        }
        fs::remove_dir_all(&stable_target)
            .map_err(|e| CoreError::io(format!("Failed to delete directory: {e}")))
    }

    pub fn copy_file_checked(src: &Path, dst: &Path) -> CoreResult<u64> {
        let stable_src = Self::resolve_stable_path(src, false)?;
        let stable_dst = Self::resolve_stable_path(dst, true)?;
        if stable_dst.symlink_metadata().is_ok() {
            return Err(CoreError::validation(format!(
                "Target file already exists: {}",
                stable_dst.display()
            )));
        }
        fs::copy(&stable_src, &stable_dst)
            .map_err(|e| CoreError::io(format!("Failed to copy file: {e}")))
    }

    pub fn rename_file_checked(src: &Path, dst: &Path) -> CoreResult<()> {
        let stable_src = Self::resolve_stable_path(src, false)?;
        let stable_dst = Self::resolve_stable_path(dst, true)?;
        fs::rename(&stable_src, &stable_dst)
            .map_err(|e| CoreError::io(format!("Failed to move file: {e}")))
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
    pub fn is_same_or_descendant(candidate: &Path, base: &Path) -> bool {
        is_same_or_descendant(base, candidate)
    }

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

    pub fn sanitize_single_file_name(file_name: &str) -> CoreResult<String> {
        let rel = Self::sanitize_relative_path(file_name, false)?;
        let rel_str = rel.to_string_lossy().into_owned();
        if rel_str.contains('/') || rel_str.contains('\\') {
            return Err(CoreError::validation(format!(
                "File name cannot contain path separators: {file_name}"
            )));
        }
        Ok(rel_str)
    }

    pub fn copy_tree_bounded(
        src: &Path,
        dst: &Path,
        max_entries: usize,
        max_depth: usize,
    ) -> CoreResult<usize> {
        Self::copy_tree_bounded_with_progress(src, dst, max_entries, max_depth, |_, _| {})
    }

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
                    CoreError::io(format!("Failed to copy file {}: {e}", target.display()))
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
        return Err(CoreError::validation("Path cannot be empty"));
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| CoreError::io(format!("Failed to get current directory: {e}")))?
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
    let raw = fs::canonicalize(dir).map_err(|e| {
        CoreError::io(format!(
            "Failed to resolve canonical directory path {}: {e}",
            dir.display()
        ))
    })?;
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
            "Refusing to access symlink or junction: {}",
            path.display()
        ))),
        Ok(false) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(CoreError::io(format!(
            "Failed to inspect path attributes {}: {err}",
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
