//! 共用 JAR 中繼資料、MANIFEST（支援 RFC 續行）、bundler 清單與安全詞法路徑驗證。

use std::collections::HashMap;
use std::io::{BufReader, Read};
use std::path::{Component, Path, PathBuf};

use crate::fs::SafeFileSystem;

const MAX_JAR_META_BYTES: u64 = 64 * 1024;
const MAX_PROPS_BYTES: u64 = 64 * 1024;

/// 單次開啟核心 JAR 萃取的中繼資訊（供完整性檢查與伺服器偵測共用）。
#[derive(Debug, Clone, Default)]
pub(crate) struct JarMetadata {
    pub main_class: Option<String>,
    pub meta_inf_main_class: Option<String>,
    pub class_path: Vec<String>,
    pub versions_list: Vec<String>,
    pub libraries_list: Vec<String>,
    pub download_context_file: Option<String>,
    pub has_patch_properties: bool,
    pub fabric_game_version: Option<String>,
    pub fabric_loader_version: Option<String>,
}

impl JarMetadata {
    pub fn is_bundler(&self) -> bool {
        !self.versions_list.is_empty() || !self.libraries_list.is_empty()
    }

    pub fn is_fabric_executable_launcher(&self) -> bool {
        self.fabric_game_version.is_some() && self.fabric_loader_version.is_some()
    }

    pub fn is_paper_jar(&self) -> bool {
        self.download_context_file.is_some()
            || self.has_patch_properties
            || self.meta_inf_main_class.as_deref().is_some_and(|s| {
                let l = s.to_ascii_lowercase();
                l.contains("papermc") || l.contains("paperclip")
            })
            || self.main_class.as_deref().is_some_and(|s| {
                let l = s.to_ascii_lowercase();
                l.contains("papermc") || l.contains("paperclip")
            })
    }
}

/// 單次開啟核心 JAR 並萃取 MANIFEST、bundler 清單、Paperclip 與 Fabric 啟動標記。
pub(crate) fn read_jar_metadata(jar_path: &Path) -> Result<JarMetadata, String> {
    let stable = SafeFileSystem::resolve_stable_path(jar_path, false)
        .map_err(|_| "不允許透過符號連結或重新剖析點載入核心 JAR".to_owned())?;
    let file = msm_win32::open_file_no_reparse(&stable, false, false)
        .map_err(|e| format!("開啟檔案失敗：{e}"))?;
    let mut archive = zip::ZipArchive::new(BufReader::new(file))
        .map_err(|_| "核心 JAR 損毀或非有效 ZIP 封存檔".to_owned())?;

    let mut meta = JarMetadata::default();
    if let Some(manifest) = read_small_zip_entry(&mut archive, "META-INF/MANIFEST.MF") {
        let headers = parse_manifest_headers(&manifest);
        meta.main_class = headers.get("main-class").cloned().filter(|s| !s.is_empty());
        if let Some(cp) = headers.get("class-path") {
            meta.class_path = cp
                .split_whitespace()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
        }
    }
    if let Some(mc) = read_small_zip_entry(&mut archive, "META-INF/main-class") {
        let trimmed = mc.trim();
        if !trimmed.is_empty() {
            meta.meta_inf_main_class = Some(trimmed.to_owned());
        }
    }
    if let Some(text) = read_small_zip_entry(&mut archive, "META-INF/versions.list") {
        meta.versions_list = parse_tab_list_paths(&text);
    }
    if let Some(text) = read_small_zip_entry(&mut archive, "META-INF/libraries.list") {
        meta.libraries_list = parse_tab_list_paths(&text);
    }
    if let Some(text) = read_small_zip_entry(&mut archive, "META-INF/download-context") {
        meta.download_context_file = parse_tab_list_paths(&text).into_iter().next();
    }
    meta.has_patch_properties = archive.by_name("patch.properties").is_ok();
    if let Some(props_text) = read_small_zip_entry(&mut archive, "install.properties") {
        let props = parse_simple_properties(&props_text);
        meta.fabric_game_version = props.get("game-version").cloned().filter(|s| !s.is_empty());
        meta.fabric_loader_version = props
            .get("fabric-loader-version")
            .cloned()
            .filter(|s| !s.is_empty());
    }
    Ok(meta)
}

fn read_small_zip_entry<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
) -> Option<String> {
    let entry = archive.by_name(name).ok()?;
    if entry.size() > MAX_JAR_META_BYTES {
        return None;
    }
    let mut text = String::new();
    entry
        .take(MAX_JAR_META_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

/// 解析 JAR `META-INF/MANIFEST.MF` 標頭（鍵轉小寫，支援 RFC 續行）。
pub(crate) fn parse_manifest_headers(raw: &str) -> HashMap<String, String> {
    let mut unfolded: Vec<String> = Vec::new();
    for line in raw.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(cont) = line.strip_prefix(' ') {
            if let Some(last) = unfolded.last_mut() {
                last.push_str(cont);
            }
        } else if !line.is_empty() {
            unfolded.push(line.to_owned());
        }
    }
    let mut out = HashMap::new();
    for entry in unfolded {
        if let Some((k, v)) = entry.split_once(':') {
            out.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }
    out
}

fn parse_tab_list_paths(raw: &str) -> Vec<String> {
    raw.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return None;
            }
            let mut parts = trimmed.split('\t');
            let _hash = parts.next()?;
            let _id = parts.next()?;
            let rel = parts.next()?.trim();
            (!rel.is_empty()).then(|| rel.replace('\\', "/"))
        })
        .collect()
}

pub(crate) fn parse_simple_properties(raw: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            out.insert(k.trim().to_owned(), v.trim().to_owned());
        }
    }
    out
}

pub(crate) fn read_launcher_property(
    server_dir: &Path,
    file_name: &str,
    key: &str,
) -> Option<String> {
    let path = server_dir.join(file_name);
    let bytes = SafeFileSystem::read_bytes_bounded(&path, MAX_PROPS_BYTES).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    parse_simple_properties(&text)
        .get(key)
        .cloned()
        .filter(|s| !s.is_empty())
}

pub(crate) fn is_safe_relative_subpath(rel: &str) -> bool {
    if rel.is_empty() || rel.chars().any(char::is_control) {
        return false;
    }
    if rel.starts_with('/') || rel.starts_with('\\') || rel.contains(':') {
        return false;
    }
    let p = Path::new(rel);
    !p.is_absolute()
        && p.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

pub(crate) fn normalize_lexical(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::Normal(s) => out.push(s),
        }
    }
    Some(out)
}

pub(crate) fn path_starts_with_ci(candidate: &Path, base: &Path) -> bool {
    let cand_str = candidate
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    let base_str = base
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    if cand_str == base_str {
        return true;
    }
    cand_str
        .strip_prefix(&base_str)
        .is_some_and(|rest| rest.starts_with('\\'))
}
