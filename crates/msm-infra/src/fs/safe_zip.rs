use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};

use msm_core::{CoreError, CoreResult, ZipPort, ZipWriteSummary};
use msm_win32::fs_handle::replace_file_atomic;
use zip::read::ZipFile;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::fs::SafeFileSystem;

pub const DEFAULT_MAX_MEMBERS: usize = 100_000;
pub const DEFAULT_MAX_MEMBER_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const DEFAULT_MAX_TOTAL_BYTES: u64 = 32 * 1024 * 1024 * 1024;
pub const DEFAULT_MAX_ARCHIVE_BYTES: u64 = DEFAULT_MAX_TOTAL_BYTES + (64 * 1024 * 1024);
pub const DEFAULT_MAX_COMPRESSION_RATIO: f64 = 200.0;
pub const RATIO_CHECK_MIN_MEMBER_BYTES: u64 = 64 * 1024 * 1024;

const UNIX_FILE_TYPE_MASK: u32 = 0xF000;
const UNIX_REGULAR_FILE: u32 = 0x8000;
const UNIX_DIRECTORY: u32 = 0x4000;
const WINDOWS_REPARSE_POINT_ATTR: u32 = 0x0400;

const ALREADY_COMPRESSED_EXTS: &[&str] = &[
    "jar", "zip", "gz", "tgz", "mca", "mcr", "png", "jpg", "jpeg", "webp", "ogg", "mp3", "xz",
    "7z", "zst", "bz2", "rar",
];

#[derive(Debug, Clone, Copy)]
pub struct ZipLimits {
    pub max_members: usize,
    pub max_member_bytes: u64,
    pub max_total_bytes: u64,
    pub max_archive_bytes: u64,
    pub max_compression_ratio: f64,
    pub ratio_check_min_member_bytes: u64,
}

impl Default for ZipLimits {
    fn default() -> Self {
        Self {
            max_members: DEFAULT_MAX_MEMBERS,
            max_member_bytes: DEFAULT_MAX_MEMBER_BYTES,
            max_total_bytes: DEFAULT_MAX_TOTAL_BYTES,
            max_archive_bytes: DEFAULT_MAX_ARCHIVE_BYTES,
            max_compression_ratio: DEFAULT_MAX_COMPRESSION_RATIO,
            ratio_check_min_member_bytes: RATIO_CHECK_MIN_MEMBER_BYTES,
        }
    }
}

#[derive(Default)]
struct PathCollisionTracker {
    paths: HashMap<String, bool>,
    parents: HashSet<String>,
}

impl PathCollisionTracker {
    fn add(&mut self, relative_path: &Path, is_dir: bool, display_name: &str) -> CoreResult<()> {
        let normalized_key = relative_path
            .to_string_lossy()
            .replace('/', "\\")
            .to_ascii_lowercase();
        if let Some(&existing_is_dir) = self.paths.get(&normalized_key) {
            if is_dir && existing_is_dir {
                return Ok(());
            }
            return Err(CoreError::archive(format!(
                "Archive contains duplicate or case-colliding path: {display_name}"
            )));
        }
        if !is_dir && self.parents.contains(&normalized_key) {
            return Err(CoreError::archive(format!(
                "Archive contains file/directory path conflict: {display_name}"
            )));
        }

        let mut prefix = String::with_capacity(normalized_key.len());
        let mut parts = normalized_key.split('\\').peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                break;
            }
            if !prefix.is_empty() {
                prefix.push('\\');
            }
            prefix.push_str(part);
            if matches!(self.paths.get(prefix.as_str()), Some(false)) {
                return Err(CoreError::archive(format!(
                    "Archive contains file/directory path conflict: {display_name}"
                )));
            }
            if !self.parents.contains(prefix.as_str()) {
                self.parents.insert(prefix.clone());
            }
        }

        self.paths.insert(normalized_key, is_dir);
        Ok(())
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SafeZipArchive;

impl SafeZipArchive {
    pub fn extract_to_directory(archive_path: &Path, destination_dir: &Path) -> CoreResult<()> {
        Self::extract_to_directory_with_limits(archive_path, destination_dir, ZipLimits::default())
    }

    pub fn extract_to_directory_with_progress<F>(
        archive_path: &Path,
        destination_dir: &Path,
        on_progress: F,
    ) -> CoreResult<()>
    where
        F: FnMut(usize, usize),
    {
        Self::extract_to_directory_with_limits_and_progress(
            archive_path,
            destination_dir,
            ZipLimits::default(),
            on_progress,
        )
    }

    pub fn extract_to_directory_with_limits(
        archive_path: &Path,
        destination_dir: &Path,
        limits: ZipLimits,
    ) -> CoreResult<()> {
        Self::extract_to_directory_with_limits_and_progress(
            archive_path,
            destination_dir,
            limits,
            |_, _| {},
        )
    }

    pub fn extract_to_directory_with_limits_and_progress<F>(
        archive_path: &Path,
        destination_dir: &Path,
        limits: ZipLimits,
        mut on_progress: F,
    ) -> CoreResult<()>
    where
        F: FnMut(usize, usize),
    {
        let stable_archive = SafeFileSystem::resolve_stable_path(archive_path, false)?;
        let file = File::open(&stable_archive)
            .map_err(|e| CoreError::archive(format!("Failed to open archive: {e}")))?;
        let archive_len = file
            .metadata()
            .map_err(|e| CoreError::archive(format!("Failed to read archive metadata: {e}")))?
            .len();
        if archive_len > limits.max_archive_bytes {
            return Err(CoreError::archive("Archive size exceeds safety limit"));
        }

        let dest_root = SafeFileSystem::resolve_stable_directory(destination_dir, true)?;
        let mut archive = ZipArchive::new(BufReader::with_capacity(64 * 1024, file))
            .map_err(|e| CoreError::archive(format!("Invalid ZIP archive format: {e}")))?;

        let count = archive.len();
        if count > limits.max_members {
            return Err(CoreError::archive(format!(
                "Archive member count {count} exceeds limit {}",
                limits.max_members
            )));
        }

        let mut collisions = PathCollisionTracker::default();
        let mut verified_parents: HashSet<PathBuf> = HashSet::new();
        verified_parents.insert(dest_root.clone());
        let mut total_extracted = 0u64;
        let mut buf = vec![0u8; 64 * 1024];

        for i in 0..count {
            let mut entry = archive
                .by_index(i)
                .map_err(|e| CoreError::archive(format!("Failed to read archive member: {e}")))?;
            let raw_name = entry
                .name()
                .map_err(|e| CoreError::archive(format!("Invalid archive member name: {e}")))?
                .into_owned();
            validate_entry_metadata(&entry, &raw_name, limits)?;

            let is_dir = entry.is_dir() || raw_name.ends_with(['/', '\\']);
            if is_dir && matches!(raw_name.as_str(), "." | "./" | ".\\") {
                continue;
            }
            let sanitized =
                SafeFileSystem::sanitize_relative_path(&raw_name, true).map_err(|_| {
                    CoreError::archive(format!("Archive contains unsafe member name: {raw_name}"))
                })?;
            collisions.add(&sanitized, is_dir, &raw_name)?;

            let target = dest_root.join(&sanitized);
            if !target.starts_with(&dest_root) {
                return Err(CoreError::archive(format!(
                    "Archive member escapes target directory: {raw_name}"
                )));
            }

            if is_dir {
                if !verified_parents.contains(&target) {
                    SafeFileSystem::resolve_stable_directory(&target, true)?;
                    verified_parents.insert(target);
                }
                continue;
            }

            if let Some(parent) = target.parent()
                && !verified_parents.contains(parent)
            {
                SafeFileSystem::resolve_stable_directory(parent, true)?;
                verified_parents.insert(parent.to_path_buf());
            }

            let compressed_size = entry.compressed_size();
            let copy_params = CopyEntryParams {
                compressed_size,
                archive_len,
                raw_name: &raw_name,
                limits,
            };
            if target.exists() {
                let temp_path = SafeFileSystem::create_temp_sibling_path(&target);
                let written_res = copy_entry_bounded(
                    &mut entry,
                    &temp_path,
                    &copy_params,
                    &mut total_extracted,
                    &mut buf,
                );
                match written_res {
                    Ok(_) => {
                        replace_file_atomic(&target, &temp_path).map_err(|e| {
                            SafeFileSystem::try_delete_file(&temp_path);
                            CoreError::archive(format!("Failed to write extracted file: {e}"))
                        })?;
                    }
                    Err(err) => {
                        SafeFileSystem::try_delete_file(&temp_path);
                        return Err(err);
                    }
                }
            } else {
                let written_res = copy_entry_bounded(
                    &mut entry,
                    &target,
                    &copy_params,
                    &mut total_extracted,
                    &mut buf,
                );
                if let Err(err) = written_res {
                    SafeFileSystem::try_delete_file(&target);
                    return Err(err);
                }
            }
            if i == 0 || i + 1 == count || (i + 1).is_multiple_of(8) {
                on_progress(i + 1, count);
            }
        }

        Ok(())
    }

    pub fn create_directory_archive(
        source_dir: &Path,
        archive_path: &Path,
        skip_locked: bool,
    ) -> CoreResult<ZipWriteSummary> {
        Self::create_directory_archive_with_limits(
            source_dir,
            archive_path,
            skip_locked,
            ZipLimits::default(),
        )
    }

    pub fn create_directory_archive_with_limits(
        source_dir: &Path,
        archive_path: &Path,
        skip_locked: bool,
        limits: ZipLimits,
    ) -> CoreResult<ZipWriteSummary> {
        let stable_source = SafeFileSystem::resolve_stable_directory(source_dir, false)?;
        let entries =
            SafeFileSystem::enumerate_tree_bounded(&stable_source, limits.max_members, 64)?;
        let mut writer = BoundedZipWriter::create(archive_path, limits)?;
        let mut skipped_locked = Vec::new();

        for entry in entries {
            if entry.is_reparse_point || entry.is_dir {
                continue;
            }
            let member = entry.relative_path.to_string_lossy().replace('\\', "/");
            if skip_locked && member.to_ascii_lowercase().ends_with(".lock") {
                continue;
            }
            match writer.write_file(&member, &entry.full_path, skip_locked) {
                Ok(Some(_)) => {}
                Ok(None) => skipped_locked.push(member),
                Err(err) => return Err(err),
            }
        }

        let summary = writer.finish(skipped_locked)?;
        Ok(summary)
    }

    pub fn enumerate_backup_entries(
        source_dir: &Path,
    ) -> CoreResult<(Vec<(String, PathBuf)>, u64)> {
        let limits = ZipLimits::default();
        let stable_source = SafeFileSystem::resolve_stable_directory(source_dir, false)?;
        let entries =
            SafeFileSystem::enumerate_tree_bounded(&stable_source, limits.max_members, 64)?;
        let mut filtered = Vec::with_capacity(entries.len());
        let mut total = 0u64;
        for entry in entries {
            if entry.is_reparse_point || entry.is_dir {
                continue;
            }
            let member = entry.relative_path.to_string_lossy().replace('\\', "/");
            if is_backup_excluded_relative_path(&member) {
                continue;
            }
            total = total.saturating_add(entry.len);
            filtered.push((member, entry.full_path));
        }
        Ok((filtered, total))
    }

    pub fn enumerate_config_backup_entries(
        source_dir: &Path,
    ) -> CoreResult<(Vec<(String, PathBuf)>, u64)> {
        let (all_entries, _) = Self::enumerate_backup_entries(source_dir)?;
        let mut filtered = Vec::new();
        let mut total = 0u64;
        for (member, full_path) in all_entries {
            if !is_config_backup_relative_path(&member) {
                continue;
            }
            let len = std::fs::symlink_metadata(&full_path).map_or(0, |m| m.len());
            total = total.saturating_add(len);
            filtered.push((member, full_path));
        }
        Ok((filtered, total))
    }

    pub fn create_backup_archive_from_entries(
        entries: &[(String, PathBuf)],
        archive_path: &Path,
        skip_locked: bool,
    ) -> CoreResult<ZipWriteSummary> {
        let limits = ZipLimits::default();
        let mut writer = BoundedZipWriter::create(archive_path, limits)?;
        let mut skipped_locked = Vec::new();

        for (member, full_path) in entries {
            match writer.write_file(member, full_path, skip_locked) {
                Ok(Some(_)) => {}
                Ok(None) => skipped_locked.push(member.clone()),
                Err(err) => return Err(err),
            }
        }

        writer.finish(skipped_locked)
    }

    pub fn is_already_compressed_extension(name: &str) -> bool {
        Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                ALREADY_COMPRESSED_EXTS
                    .iter()
                    .any(|known| ext.eq_ignore_ascii_case(known))
            })
    }
}

impl ZipPort for SafeZipArchive {
    fn create_directory_archive(
        &self,
        source_dir: &Path,
        archive_path: &Path,
        skip_locked: bool,
    ) -> CoreResult<ZipWriteSummary> {
        Self::create_directory_archive(source_dir, archive_path, skip_locked)
    }

    fn extract_to_directory(&self, archive_path: &Path, destination_dir: &Path) -> CoreResult<()> {
        Self::extract_to_directory(archive_path, destination_dir)
    }
}

pub struct BoundedZipWriter {
    target_path: PathBuf,
    temp_path: PathBuf,
    writer: Option<ZipWriter<BufWriter<File>>>,
    io_buf: Vec<u8>,
    limits: ZipLimits,
    collisions: PathCollisionTracker,
    entry_count: usize,
    total_bytes: u64,
    completed: bool,
}

impl BoundedZipWriter {
    pub fn create(target_path: &Path, limits: ZipLimits) -> CoreResult<Self> {
        let stable_target = SafeFileSystem::resolve_stable_path(target_path, true)?;
        let temp_path = SafeFileSystem::create_temp_sibling_path(&stable_target);
        let file = OpenOptions::new()
            .write(true)
            .read(true)
            .create_new(true)
            .open(&temp_path)
            .map_err(|e| CoreError::archive(format!("Failed to create temporary archive: {e}")))?;

        Ok(Self {
            target_path: stable_target,
            temp_path,
            writer: Some(ZipWriter::new(BufWriter::with_capacity(256 * 1024, file))),
            io_buf: vec![0u8; 64 * 1024],
            limits,
            collisions: PathCollisionTracker::default(),
            entry_count: 0,
            total_bytes: 0,
            completed: false,
        })
    }

    pub fn write_file(
        &mut self,
        member_name: &str,
        source_path: &Path,
        skip_locked: bool,
    ) -> CoreResult<Option<u64>> {
        let sanitized =
            SafeFileSystem::sanitize_relative_path(member_name, false).map_err(|_| {
                CoreError::archive(format!("Unsafe archive member name: {member_name}"))
            })?;
        let mut input = match File::open(source_path) {
            Ok(f) => f,
            Err(err)
                if skip_locked
                    && (SafeFileSystem::is_transient_io_error(&err)
                        || err.kind() == io::ErrorKind::NotFound) =>
            {
                return Ok(None);
            }
            Err(err) => {
                return Err(CoreError::archive(format!(
                    "Failed to open archive source file {}: {err}",
                    source_path.display()
                )));
            }
        };
        let initial_len = input
            .metadata()
            .map_err(|e| CoreError::archive(format!("Failed to read source file metadata: {e}")))?
            .len();
        self.check_member_limit(initial_len)?;
        self.collisions.add(&sanitized, false, member_name)?;

        let normalized_name = sanitized.to_string_lossy().replace('\\', "/");
        let method = if SafeZipArchive::is_already_compressed_extension(&normalized_name) {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        let options = if method == CompressionMethod::Deflated {
            SimpleFileOptions::default()
                .compression_method(method)
                .compression_level(Some(1))
                .large_file(initial_len > u32::MAX as u64)
        } else {
            SimpleFileOptions::default()
                .compression_method(method)
                .large_file(initial_len > u32::MAX as u64)
        };
        let writer = self
            .writer
            .as_mut()
            .ok_or_else(|| CoreError::archive("Archive writer is already closed"))?;
        writer
            .start_file(&normalized_name, options)
            .map_err(|e| CoreError::archive(format!("Failed to start archive member: {e}")))?;

        let mut written = 0u64;
        let buf = &mut self.io_buf;
        loop {
            let remaining = initial_len.saturating_sub(written);
            if remaining == 0 {
                break;
            }
            let max_read = (remaining as usize).min(buf.len());
            let read_n = input
                .read(&mut buf[..max_read])
                .map_err(|e| CoreError::archive(format!("Failed to read source file: {e}")))?;
            if read_n == 0 {
                break;
            }
            writer
                .write_all(&buf[..read_n])
                .map_err(|e| CoreError::archive(format!("Failed to write archive member: {e}")))?;
            written += read_n as u64;
        }

        if written != initial_len {
            return Err(CoreError::archive(format!(
                "Source file size changed during archiving (expected {initial_len} bytes, read {written}): {}",
                source_path.display()
            )));
        }
        let mut extra = [0u8; 1];
        if input
            .read(&mut extra)
            .map_err(|e| CoreError::archive(format!("Failed to verify source file EOF: {e}")))?
            > 0
        {
            return Err(CoreError::archive(format!(
                "Source file grew during archiving (expected {initial_len} bytes): {}",
                source_path.display()
            )));
        }

        self.entry_count += 1;
        self.total_bytes = self.total_bytes.saturating_add(written);
        Ok(Some(written))
    }

    pub fn finish(mut self, skipped_locked_files: Vec<String>) -> CoreResult<ZipWriteSummary> {
        let writer = self
            .writer
            .take()
            .ok_or_else(|| CoreError::archive("Archive writer is already closed"))?;
        let buf_writer = writer
            .finish()
            .map_err(|e| CoreError::archive(format!("Failed to finalize ZIP archive: {e}")))?;
        let file = buf_writer.into_inner().map_err(|e| {
            CoreError::archive(format!("Failed to flush temporary ZIP buffer: {e}"))
        })?;
        file.sync_all()
            .map_err(|e| CoreError::archive(format!("Failed to sync temporary ZIP file: {e}")))?;
        drop(file);

        replace_file_atomic(&self.target_path, &self.temp_path).map_err(|e| {
            SafeFileSystem::try_delete_file(&self.temp_path);
            CoreError::archive(format!("Failed to atomically replace ZIP file: {e}"))
        })?;
        self.completed = true;

        Ok(ZipWriteSummary {
            entry_count: self.entry_count,
            total_bytes: self.total_bytes,
            skipped_locked_files,
        })
    }

    fn check_member_limit(&self, len: u64) -> CoreResult<()> {
        if self.entry_count >= self.limits.max_members {
            return Err(CoreError::archive("Archive member count exceeds limit"));
        }
        if len > self.limits.max_member_bytes {
            return Err(CoreError::archive(
                "Single archive member size exceeds limit",
            ));
        }
        if self.total_bytes.saturating_add(len) > self.limits.max_total_bytes {
            return Err(CoreError::archive(
                "Archive uncompressed total size exceeds limit",
            ));
        }
        Ok(())
    }
}

impl Drop for BoundedZipWriter {
    fn drop(&mut self) {
        self.writer.take();
        if !self.completed {
            SafeFileSystem::try_delete_file(&self.temp_path);
        }
    }
}

fn validate_entry_metadata<R: Read>(
    entry: &ZipFile<'_, R>,
    raw_name: &str,
    limits: ZipLimits,
) -> CoreResult<()> {
    if is_link_or_special_node(entry) {
        return Err(CoreError::archive(format!(
            "Archive contains unsupported symlink or special file: {raw_name}"
        )));
    }
    let path = Path::new(raw_name);
    if path.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err(CoreError::archive(format!(
            "Archive contains unsafe member name: {raw_name}"
        )));
    }

    let size = entry.size();
    let compressed = entry.compressed_size();
    if size > 0 && raw_name.ends_with(['/', '\\']) {
        return Err(CoreError::archive(format!(
            "Archive directory entry cannot contain data: {raw_name}"
        )));
    }
    if size > limits.max_member_bytes {
        return Err(CoreError::archive(format!(
            "Archive member is too large: {raw_name}"
        )));
    }
    if size > 0 && compressed == 0 {
        return Err(CoreError::archive(format!(
            "Archive member has invalid compressed size: {raw_name}"
        )));
    }
    if size > limits.ratio_check_min_member_bytes
        && (size as f64) / (compressed as f64) > limits.max_compression_ratio
    {
        return Err(CoreError::archive(format!(
            "Archive member compression ratio is too high: {raw_name}"
        )));
    }
    Ok(())
}

pub(crate) fn is_link_or_special_node<R: Read>(entry: &ZipFile<'_, R>) -> bool {
    if entry.is_symlink() {
        return true;
    }
    if let Some(mode) = entry.unix_mode() {
        let unix_type = mode & UNIX_FILE_TYPE_MASK;
        if unix_type != 0 && unix_type != UNIX_REGULAR_FILE && unix_type != UNIX_DIRECTORY {
            return true;
        }
    }
    matches!(entry.system(), zip::System::Dos | zip::System::WindowsNTFS)
        && (entry.external_attributes() & WINDOWS_REPARSE_POINT_ATTR) != 0
}

struct CopyEntryParams<'a> {
    compressed_size: u64,
    archive_len: u64,
    raw_name: &'a str,
    limits: ZipLimits,
}

fn copy_entry_bounded<R: Read>(
    entry: &mut ZipFile<'_, R>,
    temp_path: &Path,
    params: &CopyEntryParams<'_>,
    total_extracted: &mut u64,
    buf: &mut [u8],
) -> CoreResult<u64> {
    let CopyEntryParams {
        compressed_size,
        archive_len,
        raw_name,
        limits,
    } = *params;
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp_path)
        .map_err(|e| {
            CoreError::archive(format!("Failed to create temporary extraction file: {e}"))
        })?;
    let writer_cap = compressed_size
        .saturating_mul(2)
        .clamp(8 * 1024, 256 * 1024) as usize;
    let mut out = BufWriter::with_capacity(writer_cap, file);

    let mut member_bytes = 0u64;
    loop {
        let n = entry.read(buf).map_err(|e| {
            CoreError::archive(format!("Failed to extract archive member {raw_name}: {e}"))
        })?;
        if n == 0 {
            break;
        }
        member_bytes = member_bytes.saturating_add(n as u64);
        *total_extracted = total_extracted.saturating_add(n as u64);

        if member_bytes > limits.max_member_bytes {
            return Err(CoreError::archive(format!(
                "Extracted size of archive member exceeds limit: {raw_name}"
            )));
        }
        if *total_extracted > limits.max_total_bytes {
            return Err(CoreError::archive(
                "Total extracted archive size exceeds limit",
            ));
        }
        if member_bytes > limits.ratio_check_min_member_bytes
            && compressed_size > 0
            && (member_bytes as f64) / (compressed_size as f64) > limits.max_compression_ratio
        {
            return Err(CoreError::archive(format!(
                "Actual compression ratio of archive member exceeds limit: {raw_name}"
            )));
        }
        if *total_extracted > limits.ratio_check_min_member_bytes
            && archive_len > 0
            && (*total_extracted as f64) / (archive_len as f64) > limits.max_compression_ratio
        {
            return Err(CoreError::archive(
                "Total actual compression ratio exceeds safety limit (suspected zip bomb)",
            ));
        }
        out.write_all(&buf[..n]).map_err(|e| {
            CoreError::archive(format!("Failed to write temporary extraction file: {e}"))
        })?;
    }

    out.flush().map_err(|e| {
        CoreError::archive(format!("Failed to flush temporary extraction buffer: {e}"))
    })?;
    Ok(member_bytes)
}

fn is_backup_excluded_relative_path(member: &str) -> bool {
    let trimmed = member.trim_start_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    if lower.ends_with(".tmp") || lower.ends_with(".lock") {
        return true;
    }
    let first_seg = lower.split('/').next().unwrap_or("");
    matches!(first_seg, "logs" | "crash-reports" | "backups")
}

fn is_config_backup_relative_path(member: &str) -> bool {
    let trimmed = member.trim_start_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("config/") || lower.starts_with("defaultconfigs/") {
        return true;
    }
    if lower.contains('/') {
        return false;
    }
    matches!(
        lower.as_str(),
        "server.properties"
            | "eula.txt"
            | "ops.json"
            | "whitelist.json"
            | "banned-players.json"
            | "banned-ips.json"
            | "user_jvm_args.txt"
            | "start_server.bat"
            | "bukkit.yml"
            | "spigot.yml"
            | "commands.yml"
            | "permissions.yml"
            | "help.yml"
            | "paper-global.yml"
            | "paper-world-defaults.yml"
            | "purpur.yml"
            | "pufferfish.yml"
            | "wepif.yml"
    )
}
