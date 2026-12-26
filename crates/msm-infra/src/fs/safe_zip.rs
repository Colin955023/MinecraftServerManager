//! 安全 ZIP 讀寫模組（防 Zip Slip、Symlink、路徑碰撞、Zip Bomb 與串流壓縮）。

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

/// 預設單一壓縮檔最多成員數。
pub const DEFAULT_MAX_MEMBERS: usize = 100_000;
/// 預設單一成員未壓縮大小上限（2 GiB）。
pub const DEFAULT_MAX_MEMBER_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// 預設整份壓縮檔未壓縮總大小上限（32 GiB）。
pub const DEFAULT_MAX_TOTAL_BYTES: u64 = 32 * 1024 * 1024 * 1024;
/// 預設壓縮檔本身檔案大小上限（32 GiB + 64 MiB）。
pub const DEFAULT_MAX_ARCHIVE_BYTES: u64 = DEFAULT_MAX_TOTAL_BYTES + (64 * 1024 * 1024);
/// 預設最大壓縮比上限。
pub const DEFAULT_MAX_COMPRESSION_RATIO: f64 = 200.0;
/// 壓縮比檢查最低門檻（64 MiB，避免全零小檔誤殺）。
pub const RATIO_CHECK_MIN_MEMBER_BYTES: u64 = 64 * 1024 * 1024;

const UNIX_FILE_TYPE_MASK: u32 = 0xF000;
const UNIX_REGULAR_FILE: u32 = 0x8000;
const UNIX_DIRECTORY: u32 = 0x4000;
const WINDOWS_REPARSE_POINT_ATTR: u32 = 0x0400;

const ALREADY_COMPRESSED_EXTS: &[&str] = &[
    "jar", "zip", "gz", "tgz", "mca", "mcr", "png", "jpg", "jpeg", "webp", "ogg", "mp3", "xz",
    "7z", "zst", "bz2", "rar",
];

/// 安全 ZIP 檢查限制。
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

/// 成員路徑大小寫碰撞檢查器。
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
                "壓縮檔包含重複或大小寫碰撞路徑：{display_name}"
            )));
        }
        if !is_dir && self.parents.contains(&normalized_key) {
            return Err(CoreError::archive(format!(
                "壓縮檔包含檔案／目錄路徑衝突：{display_name}"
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
                    "壓縮檔包含檔案／目錄路徑衝突：{display_name}"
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

/// 安全 ZIP 讀取與解壓縮入口。
#[derive(Debug, Default, Clone, Copy)]
pub struct SafeZipArchive;

impl SafeZipArchive {
    /// 依預設限制解壓縮至目標目錄。
    pub fn extract_to_directory(archive_path: &Path, destination_dir: &Path) -> CoreResult<()> {
        Self::extract_to_directory_with_limits(archive_path, destination_dir, ZipLimits::default())
    }

    /// 依預設限制解壓縮至目標目錄，並回報 `(extracted, total)` 進度。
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

    /// 依自訂限制解壓縮至目標目錄，串流階段即時驗證位元組與壓縮比。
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

    /// 依自訂限制解壓縮至目標目錄，並於解壓縮期間節流回報 `(extracted, total)`。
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
            .map_err(|e| CoreError::archive(format!("開啟壓縮檔失敗：{e}")))?;
        let archive_len = file
            .metadata()
            .map_err(|e| CoreError::archive(format!("讀取壓縮檔資訊失敗：{e}")))?
            .len();
        if archive_len > limits.max_archive_bytes {
            return Err(CoreError::archive("壓縮檔大小超過安全上限"));
        }

        let dest_root = SafeFileSystem::resolve_stable_directory(destination_dir, true)?;
        let mut archive = ZipArchive::new(BufReader::with_capacity(64 * 1024, file))
            .map_err(|e| CoreError::archive(format!("ZIP 檔案格式無效：{e}")))?;

        let count = archive.len();
        if count > limits.max_members {
            return Err(CoreError::archive(format!(
                "壓縮檔成員數 {count} 超過上限 {}",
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
                .map_err(|e| CoreError::archive(format!("讀取壓縮檔成員失敗：{e}")))?;
            let raw_name = entry
                .name()
                .map_err(|e| CoreError::archive(format!("壓縮檔成員名稱無效：{e}")))?
                .into_owned();
            validate_entry_metadata(&entry, &raw_name, limits)?;

            let is_dir = entry.is_dir() || raw_name.ends_with(['/', '\\']);
            let sanitized = SafeFileSystem::sanitize_relative_path(&raw_name, true)
                .map_err(|_| CoreError::archive(format!("壓縮檔包含不安全成員名稱：{raw_name}")))?;
            collisions.add(&sanitized, is_dir, &raw_name)?;

            let target = dest_root.join(&sanitized);
            if !target.starts_with(&dest_root) {
                return Err(CoreError::archive(format!(
                    "壓縮檔成員逃逸目標目錄：{raw_name}"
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
                            CoreError::archive(format!("寫入解壓縮檔案失敗：{e}"))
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

    /// 安全讀取壓縮檔中單一成員的位元組（超過上限即拒絕）。
    pub fn read_entry_bytes_bounded(
        archive_path: &Path,
        member_name: &str,
        max_bytes: u64,
    ) -> CoreResult<Vec<u8>> {
        let stable_archive = SafeFileSystem::resolve_stable_path(archive_path, false)?;
        let file = File::open(&stable_archive)
            .map_err(|e| CoreError::archive(format!("開啟壓縮檔失敗：{e}")))?;
        let mut archive = ZipArchive::new(BufReader::with_capacity(64 * 1024, file))
            .map_err(|e| CoreError::archive(format!("ZIP 檔案格式無效：{e}")))?;
        let entry = archive
            .by_name(member_name)
            .map_err(|e| CoreError::archive(format!("找不到壓縮檔成員 {member_name}：{e}")))?;
        validate_entry_metadata(&entry, member_name, ZipLimits::default())?;
        if entry.size() > max_bytes {
            return Err(CoreError::archive(format!(
                "壓縮檔成員 {member_name} 大小超過上限 {max_bytes}"
            )));
        }

        let mut out = Vec::with_capacity(entry.size().min(1024 * 1024) as usize);
        let mut limited = entry.take(max_bytes.saturating_add(1));
        limited
            .read_to_end(&mut out)
            .map_err(|e| CoreError::archive(format!("讀取成員內容失敗：{e}")))?;
        if out.len() as u64 > max_bytes {
            return Err(CoreError::archive(format!(
                "壓縮檔成員 {member_name} 實際解壓縮大小超過上限 {max_bytes}"
            )));
        }
        Ok(out)
    }

    /// 建立目錄壓縮檔（原子替換目標檔；skip_locked 為 true 時排除 .lock 並略過被鎖定檔案）。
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

    /// 依自訂限制建立目錄壓縮檔。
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

    /// 單次遍歷備份範圍內所有有效檔案，回傳 `(已過濾項目清單, 未壓縮總位元組數)` 以避免重複掃描。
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

    /// 依已列舉的備份項目清單建立壓縮檔（避免與空間預檢重複掃描目錄）。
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

    /// 略過根目錄下 logs/、crash-reports/、backups/，以及所有 .tmp 與 .lock（含 session.lock）。
    pub fn create_backup_archive(
        source_dir: &Path,
        archive_path: &Path,
        skip_locked: bool,
    ) -> CoreResult<ZipWriteSummary> {
        let (entries, _) = Self::enumerate_backup_entries(source_dir)?;
        Self::create_backup_archive_from_entries(&entries, archive_path, skip_locked)
    }

    /// 計算備份範圍內所有檔案的未壓縮總位元組數（用於磁碟可用空間預檢）。
    pub fn estimate_backup_uncompressed_bytes(source_dir: &Path) -> CoreResult<u64> {
        let (_, total) = Self::enumerate_backup_entries(source_dir)?;
        Ok(total)
    }

    /// 判斷副檔名是否屬於已壓縮格式（適合使用 Stored 免重複壓縮）。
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

/// 寫入暫存檔後再原子替換目標的有界 ZIP 寫入器。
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
            .map_err(|e| CoreError::archive(format!("建立暫存壓縮檔失敗：{e}")))?;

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

    /// 寫入位元組成員（測試或小資料用）。
    pub fn write_bytes(&mut self, member_name: &str, data: &[u8]) -> CoreResult<()> {
        let sanitized = SafeFileSystem::sanitize_relative_path(member_name, false)
            .map_err(|_| CoreError::archive(format!("不安全的壓縮成員名稱：{member_name}")))?;
        self.check_member_limit(data.len() as u64)?;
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
        } else {
            SimpleFileOptions::default().compression_method(method)
        };
        let writer = self
            .writer
            .as_mut()
            .ok_or_else(|| CoreError::archive("壓縮寫入器已關閉"))?;
        writer
            .start_file(&normalized_name, options)
            .map_err(|e| CoreError::archive(format!("建立壓縮成員失敗：{e}")))?;
        writer
            .write_all(data)
            .map_err(|e| CoreError::archive(format!("寫入壓縮成員失敗：{e}")))?;
        self.entry_count += 1;
        self.total_bytes = self.total_bytes.saturating_add(data.len() as u64);
        Ok(())
    }

    /// 串流寫入本機檔案；skip_locked 為 true 且遭遇短暫鎖定或已刪除時回傳 Ok(None)。
    pub fn write_file(
        &mut self,
        member_name: &str,
        source_path: &Path,
        skip_locked: bool,
    ) -> CoreResult<Option<u64>> {
        let sanitized = SafeFileSystem::sanitize_relative_path(member_name, false)
            .map_err(|_| CoreError::archive(format!("不安全的壓縮成員名稱：{member_name}")))?;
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
                    "開啟壓縮來源檔失敗 {}：{err}",
                    source_path.display()
                )));
            }
        };
        let initial_len = input
            .metadata()
            .map_err(|e| CoreError::archive(format!("讀取來源檔資訊失敗：{e}")))?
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
            .ok_or_else(|| CoreError::archive("壓縮寫入器已關閉"))?;
        writer
            .start_file(&normalized_name, options)
            .map_err(|e| CoreError::archive(format!("建立壓縮成員失敗：{e}")))?;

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
                .map_err(|e| CoreError::archive(format!("讀取來源檔失敗：{e}")))?;
            if read_n == 0 {
                break;
            }
            writer
                .write_all(&buf[..read_n])
                .map_err(|e| CoreError::archive(format!("寫入壓縮成員失敗：{e}")))?;
            written += read_n as u64;
        }

        self.entry_count += 1;
        self.total_bytes = self.total_bytes.saturating_add(written);
        Ok(Some(written))
    }

    /// 完成寫入並原子替換目標檔案。
    pub fn finish(mut self, skipped_locked_files: Vec<String>) -> CoreResult<ZipWriteSummary> {
        let writer = self
            .writer
            .take()
            .ok_or_else(|| CoreError::archive("壓縮寫入器已關閉"))?;
        let buf_writer = writer
            .finish()
            .map_err(|e| CoreError::archive(format!("封存 ZIP 檔尾失敗：{e}")))?;
        let file = buf_writer
            .into_inner()
            .map_err(|e| CoreError::archive(format!("沖寫暫存 ZIP 緩衝區失敗：{e}")))?;
        file.sync_all()
            .map_err(|e| CoreError::archive(format!("同步暫存 ZIP 失敗：{e}")))?;
        drop(file);

        replace_file_atomic(&self.target_path, &self.temp_path).map_err(|e| {
            SafeFileSystem::try_delete_file(&self.temp_path);
            CoreError::archive(format!("原子替換 ZIP 失敗：{e}"))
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
            return Err(CoreError::archive("壓縮檔成員數超過上限"));
        }
        if len > self.limits.max_member_bytes {
            return Err(CoreError::archive("單一成員大小超過上限"));
        }
        if self.total_bytes.saturating_add(len) > self.limits.max_total_bytes {
            return Err(CoreError::archive("壓縮檔未壓縮總大小超過上限"));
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
            "壓縮檔包含不支援的符號連結或特殊檔案：{raw_name}"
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
            "壓縮檔包含不安全成員名稱：{raw_name}"
        )));
    }

    let size = entry.size();
    let compressed = entry.compressed_size();
    if size > 0 && raw_name.ends_with(['/', '\\']) {
        return Err(CoreError::archive(format!(
            "壓縮檔目錄成員不可含資料：{raw_name}"
        )));
    }
    if size > limits.max_member_bytes {
        return Err(CoreError::archive(format!("壓縮檔成員過大：{raw_name}")));
    }
    if size > 0 && compressed == 0 {
        return Err(CoreError::archive(format!(
            "壓縮檔成員壓縮大小無效：{raw_name}"
        )));
    }
    if size > limits.ratio_check_min_member_bytes
        && (size as f64) / (compressed as f64) > limits.max_compression_ratio
    {
        return Err(CoreError::archive(format!(
            "壓縮檔成員壓縮比例過高：{raw_name}"
        )));
    }
    Ok(())
}

fn is_link_or_special_node<R: Read>(entry: &ZipFile<'_, R>) -> bool {
    let Some(ext_attrs) = entry.unix_mode() else {
        return false;
    };
    let unix_type = ext_attrs & UNIX_FILE_TYPE_MASK;
    if unix_type != 0 && unix_type != UNIX_REGULAR_FILE && unix_type != UNIX_DIRECTORY {
        return true;
    }
    (ext_attrs & WINDOWS_REPARSE_POINT_ATTR) != 0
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
        .map_err(|e| CoreError::archive(format!("建立解壓縮暫存檔失敗：{e}")))?;
    // 依壓縮尺寸動態決定緩衝（8 KB～256 KB），兼顧大檔合併寫入與大量小檔低配置。
    let writer_cap = compressed_size
        .saturating_mul(2)
        .clamp(8 * 1024, 256 * 1024) as usize;
    let mut out = BufWriter::with_capacity(writer_cap, file);

    let mut member_bytes = 0u64;
    loop {
        let n = entry
            .read(buf)
            .map_err(|e| CoreError::archive(format!("解壓縮成員 {raw_name} 失敗：{e}")))?;
        if n == 0 {
            break;
        }
        member_bytes = member_bytes.saturating_add(n as u64);
        *total_extracted = total_extracted.saturating_add(n as u64);

        if member_bytes > limits.max_member_bytes {
            return Err(CoreError::archive(format!(
                "壓縮檔成員實際解壓縮大小超過上限：{raw_name}"
            )));
        }
        if *total_extracted > limits.max_total_bytes {
            return Err(CoreError::archive("壓縮檔累計解壓縮總大小超過上限"));
        }
        if member_bytes > limits.ratio_check_min_member_bytes
            && compressed_size > 0
            && (member_bytes as f64) / (compressed_size as f64) > limits.max_compression_ratio
        {
            return Err(CoreError::archive(format!(
                "壓縮檔成員實際壓縮比超過上限：{raw_name}"
            )));
        }
        // 整包壓縮比防護：避免將高壓縮炸彈拆成大量低於單檔門檻的成員繞過檢查。
        if *total_extracted > limits.ratio_check_min_member_bytes
            && archive_len > 0
            && (*total_extracted as f64) / (archive_len as f64) > limits.max_compression_ratio
        {
            return Err(CoreError::archive(
                "壓縮檔累計實際壓縮比超過安全上限（疑似壓縮炸彈）",
            ));
        }
        out.write_all(&buf[..n])
            .map_err(|e| CoreError::archive(format!("寫入解壓縮暫存檔失敗：{e}")))?;
    }

    out.flush()
        .map_err(|e| CoreError::archive(format!("沖寫解壓縮暫存檔緩衝失敗：{e}")))?;
    Ok(member_bytes)
}

/// 判斷相對路徑是否屬於備份一律排除項目（根目錄 logs/、crash-reports/、backups/，或 .tmp / .lock）。
fn is_backup_excluded_relative_path(member: &str) -> bool {
    let trimmed = member.trim_start_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    if lower.ends_with(".tmp") || lower.ends_with(".lock") {
        return true;
    }
    let first_seg = lower.split('/').next().unwrap_or("");
    matches!(first_seg, "logs" | "crash-reports" | "backups")
}
