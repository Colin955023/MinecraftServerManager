use std::fs::File;
use std::io::Write;
use std::path::Path;

use msm_core::{CoreError, CoreResult};
use msm_domain::{LoaderDescriptor, LoaderKind, MinecraftVersion, ServerDefaults};
use serde_json::Value;
use zip::ZipArchive;

use crate::fs::{SafeFileSystem, safe_zip::is_link_or_special_node};
use crate::http::TrustedHostPolicy;

pub const MRPACK_ALLOWED_HOSTS: &[&str] = &[
    "cdn.modrinth.com",
    "github.com",
    "raw.githubusercontent.com",
    "gitlab.com",
];

const MRPACK_INDEX_FILE: &str = "modrinth.index.json";
const MAX_INDEX_BYTES: u64 = 16 * 1024 * 1024;
const PROTECTED_TOP_LEVEL: &[&str] = &[
    ServerDefaults::EULA_FILE,
    ServerDefaults::START_SERVER_BAT_FILE,
    ServerDefaults::RUN_BAT_FILE,
    ServerDefaults::RUN_SH_FILE,
    ServerDefaults::USER_JVM_ARGS_FILE,
    ServerDefaults::SERVER_JAR_FILE,
    ServerDefaults::LIBRARIES_DIR,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MrpackFileEntry {
    pub path: String,
    pub sha512: String,
    pub downloads: Vec<String>,
    pub file_size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MrpackManifest {
    pub name: String,
    pub minecraft_version: MinecraftVersion,
    pub loader_type: LoaderKind,
    pub loader_version: String,
    pub files: Vec<MrpackFileEntry>,
}

pub struct MrpackPackageReader;

impl MrpackPackageReader {
    fn read_manifest_from_archive(
        archive: &mut ZipArchive<std::io::BufReader<File>>,
    ) -> CoreResult<MrpackManifest> {
        use std::io::Read;

        let entry = archive
            .by_name(MRPACK_INDEX_FILE)
            .map_err(|e| CoreError::archive(format!("{MRPACK_INDEX_FILE} not found: {e}")))?;
        if entry.size() > MAX_INDEX_BYTES {
            return Err(CoreError::archive(format!(
                "{MRPACK_INDEX_FILE} size exceeds limit ({MAX_INDEX_BYTES})"
            )));
        }
        let mut index_bytes = Vec::with_capacity(entry.size().min(1024 * 1024) as usize);
        entry
            .take(MAX_INDEX_BYTES.saturating_add(1))
            .read_to_end(&mut index_bytes)
            .map_err(|e| CoreError::archive(format!("Failed to read {MRPACK_INDEX_FILE}: {e}")))?;
        if index_bytes.len() as u64 > MAX_INDEX_BYTES {
            return Err(CoreError::archive(format!(
                "{MRPACK_INDEX_FILE} decompressed size exceeds limit ({MAX_INDEX_BYTES})"
            )));
        }
        let index_text = std::str::from_utf8(&index_bytes).map_err(|e| {
            CoreError::archive(format!("modrinth.index.json is not valid UTF-8: {e}"))
        })?;
        Self::parse_manifest_json(index_text)
    }

    pub fn inspect(mrpack_path: &Path) -> CoreResult<MrpackManifest> {
        use std::io::BufReader;

        let stable = SafeFileSystem::resolve_stable_path(mrpack_path, false)?;
        let file = File::open(&stable)
            .map_err(|e| CoreError::archive(format!("Failed to open .mrpack: {e}")))?;
        let mut archive = ZipArchive::new(BufReader::with_capacity(64 * 1024, file))
            .map_err(|e| CoreError::archive(format!("Invalid .mrpack ZIP format: {e}")))?;
        let manifest = Self::read_manifest_from_archive(&mut archive)?;
        for i in 0..archive.len() {
            let entry = archive
                .by_index(i)
                .map_err(|e| CoreError::archive(format!("Failed to read .mrpack entry: {e}")))?;
            let entry_name = entry
                .name()
                .map_err(|e| CoreError::archive(format!("Invalid .mrpack entry name: {e}")))?;
            let raw = entry_name.trim_start_matches(['/', '\\']);
            if let Some(rel) = strip_override_prefix(raw)
                && !entry.is_dir()
                && !rel.is_empty()
                && !rel.ends_with(['/', '\\'])
                && is_protected_override_path(rel, manifest.loader_type)
            {
                return Err(CoreError::validation(format!(
                    "Modpack override file cannot replace managed startup file or server core: {raw}"
                )));
            }
        }
        Ok(manifest)
    }

    pub fn parse_manifest_json(json: &str) -> CoreResult<MrpackManifest> {
        let root: Value = serde_json::from_str(json).map_err(|e| {
            CoreError::validation(format!("Failed to parse modrinth.index.json: {e}"))
        })?;
        if root.get("formatVersion").and_then(Value::as_u64) != Some(1) {
            return Err(CoreError::validation(
                "Only Modrinth modpacks with formatVersion = 1 are supported",
            ));
        }
        let game = root.get("game").and_then(Value::as_str).unwrap_or("");
        if !game.eq_ignore_ascii_case("minecraft") {
            return Err(CoreError::validation(format!(
                "Unsupported game type: {game}"
            )));
        }

        let name = root
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("ImportedModpack")
            .trim()
            .to_owned();

        let deps = root
            .get("dependencies")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                CoreError::validation("modrinth.index.json is missing dependencies definition")
            })?;

        let mut mc_ver = None;
        let mut loader_type = None;
        let mut loader_version = String::new();

        for (key, val) in deps {
            let Some(ver_str) = val.as_str() else {
                continue;
            };
            if key.eq_ignore_ascii_case("minecraft") {
                mc_ver = Some(MinecraftVersion::parse(ver_str)?);
            } else if let Some(desc) = LoaderDescriptor::by_mrpack_key(key) {
                loader_type = Some(desc.kind);
                loader_version = ver_str.trim().to_owned();
            }
        }

        let minecraft_version = mc_ver
            .ok_or_else(|| CoreError::validation("Modpack is missing minecraft dependency"))?;
        let loader_type = loader_type.unwrap_or(LoaderKind::Vanilla);

        let mut files = Vec::new();
        if let Some(arr) = root.get("files").and_then(Value::as_array) {
            for item in arr {
                if let Some(env_obj) = item.get("env").and_then(Value::as_object)
                    && env_obj
                        .get("server")
                        .and_then(Value::as_str)
                        .is_some_and(|s| s.eq_ignore_ascii_case("unsupported"))
                {
                    continue;
                }
                let path = item
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| CoreError::validation("Modpack file entry is missing path"))?;
                SafeFileSystem::sanitize_relative_path(path, false)?;
                if is_protected_override_path(path, loader_type) {
                    return Err(CoreError::validation(format!(
                        "Modpack file entry cannot write to protected startup file or server core: {path}"
                    )));
                }

                let sha512 = item
                    .get("hashes")
                    .and_then(|h| h.get("sha512"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        CoreError::validation(format!("File {path} is missing sha512 hash"))
                    })?;
                if sha512.len() != 128 || !sha512.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(CoreError::validation(format!(
                        "File {path} has an invalid sha512 hash format"
                    )));
                }

                let mut downloads = Vec::new();
                if let Some(urls) = item.get("downloads").and_then(Value::as_array) {
                    for u in urls {
                        let Some(raw_url) = u.as_str() else {
                            continue;
                        };
                        if !TrustedHostPolicy::is_trusted(raw_url, MRPACK_ALLOWED_HOSTS) {
                            return Err(CoreError::validation(format!(
                                "Modpack contains untrusted download source: {raw_url}"
                            )));
                        }
                        downloads.push(raw_url.to_owned());
                    }
                }
                if downloads.is_empty() {
                    return Err(CoreError::validation(format!(
                        "File {path} has no available download URLs"
                    )));
                }

                let file_size = item.get("fileSize").and_then(Value::as_u64).unwrap_or(0);
                files.push(MrpackFileEntry {
                    path: path.to_owned(),
                    sha512: sha512.to_ascii_lowercase(),
                    downloads,
                    file_size,
                });
            }
        }

        Ok(MrpackManifest {
            name,
            minecraft_version,
            loader_type,
            loader_version,
            files,
        })
    }

    pub fn extract_overrides(mrpack_path: &Path, server_dir: &Path) -> CoreResult<usize> {
        use std::collections::HashSet;
        use std::io::BufReader;

        let stable_archive = SafeFileSystem::resolve_stable_path(mrpack_path, false)?;
        let dest_root = SafeFileSystem::resolve_stable_directory(server_dir, true)?;
        let file = File::open(&stable_archive)
            .map_err(|e| CoreError::archive(format!("Failed to open .mrpack: {e}")))?;
        let archive_len = file
            .metadata()
            .map_err(|e| CoreError::archive(format!("Failed to read .mrpack metadata: {e}")))?
            .len();
        let mut archive = ZipArchive::new(BufReader::with_capacity(64 * 1024, file))
            .map_err(|e| CoreError::archive(format!("Invalid .mrpack format: {e}")))?;

        let manifest = Self::read_manifest_from_archive(&mut archive)?;

        const MAX_MRPACK_MEMBERS: usize = 100_000;
        if archive.len() > MAX_MRPACK_MEMBERS {
            return Err(CoreError::archive(format!(
                ".mrpack entry count exceeds limit ({MAX_MRPACK_MEMBERS})"
            )));
        }
        let override_indices = collect_override_indices(&mut archive, manifest.loader_type)?;

        let mut verified_parents: HashSet<std::path::PathBuf> = HashSet::new();
        verified_parents.insert(dest_root.clone());
        let mut state = OverrideExtractState {
            dest_root: &dest_root,
            archive_len,
            total_extracted_bytes: 0,
            verified_parents,
            seen_override_paths: HashSet::new(),
            copy_buf: vec![0u8; 64 * 1024],
        };
        let mut extracted = 0usize;
        for i in override_indices {
            if state.extract_entry(&mut archive, i)? {
                extracted += 1;
            }
        }
        Ok(extracted)
    }
}

struct OverrideExtractState<'a> {
    dest_root: &'a Path,
    archive_len: u64,
    total_extracted_bytes: u64,
    verified_parents: std::collections::HashSet<std::path::PathBuf>,
    seen_override_paths: std::collections::HashSet<String>,
    copy_buf: Vec<u8>,
}

impl OverrideExtractState<'_> {
    fn extract_entry(
        &mut self,
        archive: &mut ZipArchive<std::io::BufReader<File>>,
        index: usize,
    ) -> CoreResult<bool> {
        use std::io::{BufReader, Read};

        const MAX_OVERRIDE_FILE_BYTES: u64 = 256 * 1024 * 1024;
        const MAX_OVERRIDE_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
        const MAX_OVERRIDE_RATIO: f64 = 200.0;

        let mut entry = archive
            .by_index(index)
            .map_err(|e| CoreError::archive(format!("Failed to read entry: {e}")))?;
        if is_link_or_special_node(&entry) {
            return Err(CoreError::validation(
                "Refusing to extract symlink or special file from .mrpack",
            ));
        }
        let entry_name = entry
            .name()
            .map_err(|e| CoreError::archive(format!("Invalid .mrpack entry name: {e}")))?;
        let compressed_size = entry.compressed_size();
        if entry.size() > 0 && compressed_size == 0 {
            return Err(CoreError::archive(format!(
                "Override file {entry_name} has invalid compressed size (possible malformed archive)"
            )));
        }
        if entry.size() > MAX_OVERRIDE_FILE_BYTES {
            return Err(CoreError::archive(format!(
                "Override file {entry_name} exceeds per-file size limit (256 MB)"
            )));
        }
        let raw = entry_name.trim_start_matches(['/', '\\']).to_owned();
        let Some(rel_raw) = strip_override_prefix(&raw) else {
            return Ok(false);
        };
        let rel = SafeFileSystem::sanitize_relative_path(rel_raw, false)?;
        let collision_key = rel
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        if !self.seen_override_paths.insert(collision_key) {
            return Err(CoreError::validation(format!(
                ".mrpack overrides contain duplicate or case-colliding path: {raw}"
            )));
        }
        let target = self.dest_root.join(rel);
        if !SafeFileSystem::is_same_or_descendant(&target, self.dest_root) {
            return Err(CoreError::validation(format!(
                "Override file path escapes server directory: {raw}"
            )));
        }
        if target.exists() && msm_win32::is_reparse_point(&target).unwrap_or(true) {
            return Err(CoreError::validation(format!(
                "Refusing to overwrite file via symlink or junction: {raw}"
            )));
        }
        if let Some(parent) = target.parent()
            && !self.verified_parents.contains(parent)
        {
            SafeFileSystem::resolve_stable_directory(parent, true)?;
            self.verified_parents.insert(parent.to_path_buf());
        }
        let remaining = MAX_OVERRIDE_TOTAL_BYTES.saturating_sub(self.total_extracted_bytes);
        let file_limit = remaining.min(MAX_OVERRIDE_FILE_BYTES);
        let temp = SafeFileSystem::create_temp_sibling_path(&target);
        let base_total = self.total_extracted_bytes;
        let archive_len = self.archive_len;
        let copy_buf = &mut self.copy_buf;
        let copy_res = (|| -> CoreResult<u64> {
            let out = File::create(&temp)
                .map_err(|e| CoreError::archive(format!("Failed to create temp file: {e}")))?;
            let mut reader = (&mut entry as &mut zip::read::ZipFile<'_, BufReader<File>>)
                .take(file_limit.saturating_add(1));
            let mut writer = std::io::BufWriter::with_capacity(64 * 1024, out);
            let mut copied = 0u64;
            loop {
                let n = reader.read(copy_buf).map_err(|e| {
                    CoreError::archive(format!("Failed to read override file: {e}"))
                })?;
                if n == 0 {
                    break;
                }
                copied = copied.saturating_add(n as u64);
                if copied > file_limit {
                    return Err(CoreError::archive(
                        "Override file decompressed size exceeds safety limit (possible zip bomb)",
                    ));
                }
                let next_total = base_total.saturating_add(copied);
                if (copied > 64 * 1024 * 1024
                    && compressed_size > 0
                    && (copied as f64) / (compressed_size as f64) > MAX_OVERRIDE_RATIO)
                    || (next_total > 64 * 1024 * 1024
                        && archive_len > 0
                        && (next_total as f64) / (archive_len as f64) > MAX_OVERRIDE_RATIO)
                {
                    return Err(CoreError::archive(
                        "Override file compression ratio exceeds safety limit (possible zip bomb)",
                    ));
                }
                writer.write_all(&copy_buf[..n]).map_err(|e| {
                    CoreError::archive(format!("Failed to write override file: {e}"))
                })?;
            }
            writer
                .flush()
                .map_err(|e| CoreError::archive(format!("Failed to flush override file: {e}")))?;
            let out = writer.into_inner().map_err(|e| {
                CoreError::archive(format!("Failed to write temp file: {}", e.error()))
            })?;
            out.sync_all()
                .map_err(|e| CoreError::archive(format!("Failed to sync temp file: {e}")))?;
            Ok(copied)
        })();
        let copied = match copy_res {
            Ok(n) => n,
            Err(err) => {
                SafeFileSystem::try_delete_file(&temp);
                return Err(err);
            }
        };
        msm_win32::fs_handle::replace_file_atomic(&target, &temp).map_err(|e| {
            SafeFileSystem::try_delete_file(&temp);
            CoreError::archive(format!("Failed to write override file: {e}"))
        })?;
        self.total_extracted_bytes = self.total_extracted_bytes.saturating_add(copied);
        Ok(true)
    }
}

fn collect_override_indices(
    archive: &mut ZipArchive<std::io::BufReader<File>>,
    loader_type: LoaderKind,
) -> CoreResult<Vec<usize>> {
    const MAX_MRPACK_MEMBERS: usize = 100_000;
    if archive.len() > MAX_MRPACK_MEMBERS {
        return Err(CoreError::archive(format!(
            ".mrpack entry count exceeds limit ({MAX_MRPACK_MEMBERS})"
        )));
    }
    let mut override_indices = Vec::new();
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| CoreError::archive(format!("Failed to read entry: {e}")))?;
        let entry_name = entry
            .name()
            .map_err(|e| CoreError::archive(format!("Invalid .mrpack entry name: {e}")))?;
        let raw = entry_name.as_ref();
        if raw.starts_with(['/', '\\']) {
            return Err(CoreError::validation(format!(
                "Refusing absolute path entry in .mrpack: {raw}"
            )));
        }
        let Some(rel_raw) = strip_override_prefix(raw) else {
            continue;
        };
        if entry.is_dir() || rel_raw.is_empty() || rel_raw.ends_with(['/', '\\']) {
            continue;
        }
        if is_protected_override_path(rel_raw, loader_type) {
            return Err(CoreError::validation(format!(
                "Refusing to overwrite protected file: {raw}"
            )));
        }
        override_indices.push(i);
    }
    Ok(override_indices)
}

fn strip_override_prefix(raw: &str) -> Option<&str> {
    if raw
        .as_bytes()
        .get(..10)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"overrides/"))
    {
        Some(&raw[10..])
    } else if raw
        .as_bytes()
        .get(..17)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"server-overrides/"))
    {
        Some(&raw[17..])
    } else {
        None
    }
}

pub(crate) fn is_protected_override_path(relative: &str, loader: LoaderKind) -> bool {
    let normalized = match SafeFileSystem::sanitize_relative_path(relative, false) {
        Ok(p) => p.to_string_lossy().replace('\\', "/"),
        Err(_) => return true,
    };
    let first = normalized.split('/').next().unwrap_or("");
    if PROTECTED_TOP_LEVEL
        .iter()
        .any(|name| first.eq_ignore_ascii_case(name))
    {
        return true;
    }
    if !normalized.contains('/') && loader.layout().is_launch_jar_name(first) {
        return true;
    }
    false
}
