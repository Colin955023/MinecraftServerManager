//! Modrinth 模組包（.mrpack）解析與安全邊界檢查。

use std::fs::File;
use std::io::Write;
use std::path::Path;

use msm_core::{CoreError, CoreResult};
use msm_domain::{LoaderDescriptor, LoaderKind, MinecraftVersion, ServerDefaults};
use serde_json::Value;
use zip::ZipArchive;

use crate::fs::{SafeFileSystem, safe_zip::is_link_or_special_node};
use crate::http::TrustedHostPolicy;

/// .mrpack 允許的官方初始下載主機白名單。
pub const MRPACK_ALLOWED_HOSTS: &[&str] = &[
    "cdn.modrinth.com",
    "github.com",
    "raw.githubusercontent.com",
    "gitlab.com",
];

const MRPACK_INDEX_FILE: &str = "modrinth.index.json";
const MAX_INDEX_BYTES: u64 = 16 * 1024 * 1024;
const PROTECTED_TOP_LEVEL: &[&str] = &[
    ServerDefaults::START_SERVER_BAT_FILE,
    ServerDefaults::RUN_BAT_FILE,
    ServerDefaults::RUN_SH_FILE,
    ServerDefaults::USER_JVM_ARGS_FILE,
    ServerDefaults::SERVER_JAR_FILE,
    ServerDefaults::LIBRARIES_DIR,
];

/// .mrpack 單一待下載檔案項目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MrpackFileEntry {
    pub path: String,
    pub sha512: String,
    pub downloads: Vec<String>,
    pub file_size: u64,
}

/// .mrpack 解析後的安全清單。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MrpackManifest {
    pub name: String,
    pub minecraft_version: MinecraftVersion,
    pub loader_type: LoaderKind,
    pub loader_version: String,
    pub files: Vec<MrpackFileEntry>,
}

/// .mrpack 解析器。
pub struct MrpackPackageReader;

impl MrpackPackageReader {
    /// 檢查並解析 .mrpack 檔案，同時確認覆寫區未嘗試取代受保護啟動檔或核心（單次開啟緩衝讀取）。
    pub fn inspect(mrpack_path: &Path) -> CoreResult<MrpackManifest> {
        use std::io::{BufReader, Read};

        let stable = SafeFileSystem::resolve_stable_path(mrpack_path, false)?;
        let file = File::open(&stable)
            .map_err(|e| CoreError::archive(format!("開啟 .mrpack 失敗：{e}")))?;
        let mut archive = ZipArchive::new(BufReader::with_capacity(64 * 1024, file))
            .map_err(|e| CoreError::archive(format!(".mrpack ZIP 格式無效：{e}")))?;
        let manifest = {
            let entry = archive
                .by_name(MRPACK_INDEX_FILE)
                .map_err(|e| CoreError::archive(format!("找不到 {MRPACK_INDEX_FILE}：{e}")))?;
            if entry.size() > MAX_INDEX_BYTES {
                return Err(CoreError::archive(format!(
                    "{MRPACK_INDEX_FILE} 大小超過上限 {MAX_INDEX_BYTES}"
                )));
            }
            let mut index_bytes = Vec::with_capacity(entry.size().min(1024 * 1024) as usize);
            entry
                .take(MAX_INDEX_BYTES.saturating_add(1))
                .read_to_end(&mut index_bytes)
                .map_err(|e| CoreError::archive(format!("讀取 {MRPACK_INDEX_FILE} 失敗：{e}")))?;
            if index_bytes.len() as u64 > MAX_INDEX_BYTES {
                return Err(CoreError::archive(format!(
                    "{MRPACK_INDEX_FILE} 實際解壓縮大小超過上限 {MAX_INDEX_BYTES}"
                )));
            }
            let index_text = std::str::from_utf8(&index_bytes).map_err(|e| {
                CoreError::archive(format!("modrinth.index.json 非有效 UTF-8：{e}"))
            })?;
            Self::parse_manifest_json(index_text)?
        };
        for i in 0..archive.len() {
            let entry = archive
                .by_index(i)
                .map_err(|e| CoreError::archive(format!("讀取 .mrpack 成員失敗：{e}")))?;
            let entry_name = entry
                .name()
                .map_err(|e| CoreError::archive(format!(".mrpack 成員名稱無效：{e}")))?;
            let raw = entry_name.trim_start_matches(['/', '\\']);
            if let Some(rel) = strip_override_prefix(raw)
                && !entry.is_dir()
                && !rel.is_empty()
                && !rel.ends_with(['/', '\\'])
                && is_protected_override_path(rel, manifest.loader_type)
            {
                return Err(CoreError::validation(format!(
                    "模組包覆寫檔案不可取代受管啟動檔案或核心：{raw}"
                )));
            }
        }
        Ok(manifest)
    }

    /// 純解析 modrinth.index.json 文字並套用安全驗證。
    pub fn parse_manifest_json(json: &str) -> CoreResult<MrpackManifest> {
        let root: Value = serde_json::from_str(json)
            .map_err(|e| CoreError::validation(format!("解析 modrinth.index.json 失敗：{e}")))?;
        if root.get("formatVersion").and_then(Value::as_u64) != Some(1) {
            return Err(CoreError::validation(
                "僅支援 formatVersion = 1 的 Modrinth 模組包",
            ));
        }
        let game = root.get("game").and_then(Value::as_str).unwrap_or("");
        if !game.eq_ignore_ascii_case("minecraft") {
            return Err(CoreError::validation(format!("不支援的遊戲類型：{game}")));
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
            .ok_or_else(|| CoreError::validation("modrinth.index.json 缺少 dependencies 定義"))?;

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

        let minecraft_version =
            mc_ver.ok_or_else(|| CoreError::validation("模組包缺少 minecraft 版本相依"))?;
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
                    .ok_or_else(|| CoreError::validation("模組包檔案項目缺少 path"))?;
                SafeFileSystem::sanitize_relative_path(path, false)?;

                let sha512 = item
                    .get("hashes")
                    .and_then(|h| h.get("sha512"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        CoreError::validation(format!("檔案 {path} 缺少 sha512 雜湊"))
                    })?;
                if sha512.len() != 128 || !sha512.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(CoreError::validation(format!(
                        "檔案 {path} 的 sha512 雜湊格式無效"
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
                                "模組包包含未受信任的下載來源：{raw_url}"
                            )));
                        }
                        downloads.push(raw_url.to_owned());
                    }
                }
                if downloads.is_empty() {
                    return Err(CoreError::validation(format!(
                        "檔案 {path} 缺少可用下載網址"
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

    /// 安全提取 .mrpack 的 overrides/ 與 server-overrides/ 到伺服器目錄（單次開啟緩衝讀取、父目錄快取，建立檔案直寫免逐檔 sync_all）。
    pub fn extract_overrides(mrpack_path: &Path, server_dir: &Path) -> CoreResult<usize> {
        use std::collections::HashSet;
        use std::io::{BufReader, Read};

        let stable_archive = SafeFileSystem::resolve_stable_path(mrpack_path, false)?;
        let dest_root = SafeFileSystem::resolve_stable_directory(server_dir, true)?;
        let file = File::open(&stable_archive)
            .map_err(|e| CoreError::archive(format!("開啟 .mrpack 失敗：{e}")))?;
        let archive_len = file
            .metadata()
            .map_err(|e| CoreError::archive(format!("讀取 .mrpack 資訊失敗：{e}")))?
            .len();
        let mut archive = ZipArchive::new(BufReader::with_capacity(64 * 1024, file))
            .map_err(|e| CoreError::archive(format!(".mrpack 格式無效：{e}")))?;

        let manifest = {
            let entry = archive
                .by_name(MRPACK_INDEX_FILE)
                .map_err(|e| CoreError::archive(format!("找不到 {MRPACK_INDEX_FILE}：{e}")))?;
            if entry.size() > MAX_INDEX_BYTES {
                return Err(CoreError::archive(format!(
                    "{MRPACK_INDEX_FILE} 大小超過上限 {MAX_INDEX_BYTES}"
                )));
            }
            let mut index_bytes = Vec::with_capacity(entry.size().min(1024 * 1024) as usize);
            entry
                .take(MAX_INDEX_BYTES.saturating_add(1))
                .read_to_end(&mut index_bytes)
                .map_err(|e| CoreError::archive(format!("讀取 {MRPACK_INDEX_FILE} 失敗：{e}")))?;
            if index_bytes.len() as u64 > MAX_INDEX_BYTES {
                return Err(CoreError::archive(format!(
                    "{MRPACK_INDEX_FILE} 實際解壓縮大小超過上限 {MAX_INDEX_BYTES}"
                )));
            }
            let index_text = std::str::from_utf8(&index_bytes).map_err(|e| {
                CoreError::archive(format!("modrinth.index.json 非有效 UTF-8：{e}"))
            })?;
            Self::parse_manifest_json(index_text)?
        };

        const MAX_MRPACK_MEMBERS: usize = 100_000;
        if archive.len() > MAX_MRPACK_MEMBERS {
            return Err(CoreError::archive(format!(
                ".mrpack 成員數量超過上限（{MAX_MRPACK_MEMBERS}）"
            )));
        }
        // 先於單次 archive 內掃描是否試圖覆寫受保護檔案，避免寫入部分檔案後才中止。
        let mut override_indices = Vec::new();
        for i in 0..archive.len() {
            let entry = archive
                .by_index(i)
                .map_err(|e| CoreError::archive(format!("讀取成員失敗：{e}")))?;
            let entry_name = entry
                .name()
                .map_err(|e| CoreError::archive(format!(".mrpack 成員名稱無效：{e}")))?;
            let raw = entry_name.as_ref();
            if raw.starts_with(['/', '\\']) {
                return Err(CoreError::validation(format!(
                    "拒絕 .mrpack 內的絕對路徑成員：{raw}"
                )));
            }
            let Some(rel_raw) = strip_override_prefix(raw) else {
                continue;
            };
            if entry.is_dir() || rel_raw.is_empty() || rel_raw.ends_with(['/', '\\']) {
                continue;
            }
            if is_protected_override_path(rel_raw, manifest.loader_type) {
                return Err(CoreError::validation(format!("拒絕覆寫受保護檔案：{raw}")));
            }
            override_indices.push(i);
        }

        let mut verified_parents: HashSet<std::path::PathBuf> = HashSet::new();
        verified_parents.insert(dest_root.clone());
        let mut seen_override_paths: HashSet<String> = HashSet::new();
        const MAX_OVERRIDE_FILE_BYTES: u64 = 256 * 1024 * 1024;
        const MAX_OVERRIDE_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
        const MAX_OVERRIDE_RATIO: f64 = 200.0;
        let mut total_extracted_bytes: u64 = 0;
        let mut extracted = 0usize;
        let mut copy_buf = vec![0u8; 64 * 1024];
        for i in override_indices {
            let mut entry = archive
                .by_index(i)
                .map_err(|e| CoreError::archive(format!("讀取成員失敗：{e}")))?;
            if is_link_or_special_node(&entry) {
                return Err(CoreError::validation(
                    "拒絕解壓縮 .mrpack 內的符號連結或特殊檔案",
                ));
            }
            let entry_name = entry
                .name()
                .map_err(|e| CoreError::archive(format!(".mrpack 成員名稱無效：{e}")))?;
            let compressed_size = entry.compressed_size();
            if entry.size() > 0 && compressed_size == 0 {
                return Err(CoreError::archive(format!(
                    "覆寫檔 {entry_name} 壓縮大小無效（疑似異常或偽造壓縮檔）"
                )));
            }
            if entry.size() > MAX_OVERRIDE_FILE_BYTES {
                return Err(CoreError::archive(format!(
                    "覆寫檔 {entry_name} 大小超過單檔上限（256 MB）"
                )));
            }
            let raw = entry_name.trim_start_matches(['/', '\\']).to_owned();
            let Some(rel_raw) = strip_override_prefix(&raw) else {
                continue;
            };
            let rel = SafeFileSystem::sanitize_relative_path(rel_raw, false)?;
            let collision_key = rel
                .to_string_lossy()
                .replace('\\', "/")
                .to_ascii_lowercase();
            if !seen_override_paths.insert(collision_key) {
                return Err(CoreError::validation(format!(
                    ".mrpack 覆寫區包含重複或大小寫碰撞路徑：{raw}"
                )));
            }
            let target = dest_root.join(rel);
            if !SafeFileSystem::is_same_or_descendant(&target, &dest_root) {
                return Err(CoreError::validation(format!(
                    "覆寫檔路徑超出伺服器目錄：{raw}"
                )));
            }
            if target.exists() && msm_win32::is_reparse_point(&target).unwrap_or(true) {
                return Err(CoreError::validation(format!(
                    "拒絕透過符號連結或 Junction 覆寫檔案：{raw}"
                )));
            }
            if let Some(parent) = target.parent()
                && !verified_parents.contains(parent)
            {
                SafeFileSystem::resolve_stable_directory(parent, true)?;
                verified_parents.insert(parent.to_path_buf());
            }
            let remaining = MAX_OVERRIDE_TOTAL_BYTES.saturating_sub(total_extracted_bytes);
            let file_limit = remaining.min(MAX_OVERRIDE_FILE_BYTES);
            let mut copy_bounded = |out: &mut File,
                                    entry: &mut zip::read::ZipFile<'_, BufReader<File>>|
             -> CoreResult<u64> {
                let mut reader = entry.take(file_limit.saturating_add(1));
                let mut writer = std::io::BufWriter::with_capacity(64 * 1024, out);
                let mut copied = 0u64;
                loop {
                    let n = reader
                        .read(&mut copy_buf)
                        .map_err(|e| CoreError::archive(format!("讀取覆寫檔失敗：{e}")))?;
                    if n == 0 {
                        break;
                    }
                    copied = copied.saturating_add(n as u64);
                    if copied > file_limit {
                        return Err(CoreError::archive(
                            "覆寫檔實際解壓縮大小超過安全上限（疑似壓縮炸彈）",
                        ));
                    }
                    let next_total = total_extracted_bytes.saturating_add(copied);
                    if (copied > 64 * 1024 * 1024
                        && compressed_size > 0
                        && (copied as f64) / (compressed_size as f64) > MAX_OVERRIDE_RATIO)
                        || (next_total > 64 * 1024 * 1024
                            && archive_len > 0
                            && (next_total as f64) / (archive_len as f64) > MAX_OVERRIDE_RATIO)
                    {
                        return Err(CoreError::archive(
                            "覆寫檔壓縮比超過安全上限（疑似壓縮炸彈）",
                        ));
                    }
                    writer
                        .write_all(&copy_buf[..n])
                        .map_err(|e| CoreError::archive(format!("寫入覆寫檔失敗：{e}")))?;
                }
                writer
                    .flush()
                    .map_err(|e| CoreError::archive(format!("重新整理覆寫檔失敗：{e}")))?;
                Ok(copied)
            };
            let copied_bytes = if target.exists() {
                let temp = SafeFileSystem::create_temp_sibling_path(&target);
                let copy_res = (|| -> CoreResult<u64> {
                    let mut out = File::create(&temp)
                        .map_err(|e| CoreError::archive(format!("建立暫存檔失敗：{e}")))?;
                    copy_bounded(&mut out, &mut entry)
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
                    CoreError::archive(format!("替換覆寫檔失敗：{e}"))
                })?;
                copied
            } else {
                let copy_res = (|| -> CoreResult<u64> {
                    let mut out = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&target)
                        .map_err(|e| CoreError::archive(format!("建立覆寫檔失敗：{e}")))?;
                    copy_bounded(&mut out, &mut entry)
                })();
                match copy_res {
                    Ok(n) => n,
                    Err(err) => {
                        SafeFileSystem::try_delete_file(&target);
                        return Err(err);
                    }
                }
            };
            total_extracted_bytes = total_extracted_bytes.saturating_add(copied_bytes);
            extracted += 1;
        }
        Ok(extracted)
    }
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

fn is_protected_override_path(relative: &str, loader: LoaderKind) -> bool {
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
