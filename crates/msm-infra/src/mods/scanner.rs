//! 本機模組／外掛 JAR 掃描、中繼資料解析與啟用／停用切換。

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use msm_core::{CoreError, CoreResult};
use serde_json::Value;
use zip::ZipArchive;

use crate::mods::cache::ModIndexPersistence;

/// 本機已安裝模組或外掛資訊。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledModInfo {
    pub file_name: String,
    pub path: PathBuf,
    pub enabled: bool,
    pub id: String,
    pub name: String,
    pub version: String,
    pub loader_hint: String,
    pub file_size: u64,
    pub authors: String,
    pub description: String,
    pub minecraft_version: String,
    pub modified_time: String,
    pub embedded_ids: Vec<String>,
}

const MAX_META_BYTES: u64 = 512 * 1024;

/// 本機模組／外掛掃描器。
pub struct LocalModScanner;

impl LocalModScanner {
    /// 掃描指定 mods/ 或 plugins/ 目錄中的 .jar 與 .jar.disabled。
    pub fn scan_directory(dir: &Path) -> CoreResult<Vec<InstalledModInfo>> {
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        struct UncachedModTask {
            file_name: String,
            path: PathBuf,
            enabled: bool,
            file_size: u64,
            mtime_ticks: i64,
            modified_time: String,
        }

        let parse_fallback = |file_name: &str, path: &Path| -> ParsedJarMeta {
            read_jar_metadata(path).unwrap_or_else(|| {
                let stem = file_name
                    .strip_suffix(".disabled")
                    .unwrap_or(file_name)
                    .strip_suffix(".jar")
                    .unwrap_or(file_name);
                ParsedJarMeta {
                    id: stem.to_owned(),
                    name: stem.to_owned(),
                    version: "unknown".to_owned(),
                    loader_hint: "unknown".to_owned(),
                    authors: String::new(),
                    description: String::new(),
                    minecraft_version: String::new(),
                    embedded_ids: Vec::new(),
                }
            })
        };

        let mut cache: Option<ModIndexPersistence> = None;
        let mut cache_open_attempted = false;
        let mut live_names: Vec<String> = Vec::new();
        let mut cache_dirty = false;
        let mut results = Vec::new();
        let mut uncached: Vec<UncachedModTask> = Vec::new();

        for entry in fs::read_dir(dir)
            .map_err(|e| CoreError::io(format!("讀取模組目錄失敗 {}：{e}", dir.display())))?
        {
            let entry = entry.map_err(|e| CoreError::io(format!("列舉模組檔失敗：{e}")))?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).ok();
            if meta
                .as_ref()
                .is_none_or(|m| msm_win32::is_reparse_point(&path).unwrap_or(true) || !m.is_file())
            {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let lower = file_name.to_ascii_lowercase();
            let enabled = if lower.ends_with(".jar") {
                true
            } else if lower.ends_with(".jar.disabled") {
                false
            } else {
                continue;
            };
            if !cache_open_attempted {
                cache_open_attempted = true;
                cache = match ModIndexPersistence::open(dir) {
                    Ok(c) => Some(c),
                    Err(err) => {
                        crate::logging::AppLogger::warn_with_detail(
                            "mods_scanner",
                            format!("開啟模組索引快取失敗 ({})，將改為無快取掃描", dir.display()),
                            &err,
                        );
                        None
                    }
                };
            }
            live_names.push(file_name.to_owned());

            let file_size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
            let modified_secs = meta
                .as_ref()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let mtime_ticks = meta
                .as_ref()
                .and_then(|m| m.modified().ok())
                .map(crate::java::detector::system_time_to_dotnet_ticks)
                .unwrap_or(0);
            let modified_time = msm_win32::format_unix_secs_local(modified_secs);

            if let Some(cached) = cache
                .as_ref()
                .and_then(|c| c.get_metadata(file_name, file_size, mtime_ticks))
                && let (Some(id), Some(name), Some(ver), Some(loader)) = (
                    cached.get("id"),
                    cached.get("name"),
                    cached.get("version"),
                    cached.get("loader"),
                )
                && cached.contains_key("authors")
                && cached.get("_meta_ver").map(String::as_str) == Some("5")
            {
                let embedded_ids: Vec<String> = cached
                    .get("embedded_ids")
                    .map(|raw| {
                        raw.split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                results.push(InstalledModInfo {
                    file_name: file_name.to_owned(),
                    path,
                    enabled,
                    id: id.clone(),
                    name: name.clone(),
                    version: ver.clone(),
                    loader_hint: loader.clone(),
                    file_size,
                    authors: cached.get("authors").cloned().unwrap_or_default(),
                    description: cached.get("description").cloned().unwrap_or_default(),
                    minecraft_version: cached.get("mc_version").cloned().unwrap_or_default(),
                    modified_time,
                    embedded_ids,
                });
            } else {
                uncached.push(UncachedModTask {
                    file_name: file_name.to_owned(),
                    path,
                    enabled,
                    file_size,
                    mtime_ticks,
                    modified_time,
                });
            }
        }

        // 未命中快取的模組數 > 16 時，以有限執行緒（最多 4 條）平行解析 JAR metadata
        let parsed_uncached: Vec<(UncachedModTask, ParsedJarMeta)> = if uncached.len() > 16 {
            let workers = std::thread::available_parallelism()
                .map(|n| n.get().min(4))
                .unwrap_or(2)
                .max(1);
            let chunk_size = uncached.len().div_ceil(workers);
            let mut batches: Vec<Vec<UncachedModTask>> = Vec::with_capacity(workers);
            let mut iter = uncached.into_iter();
            loop {
                let batch: Vec<UncachedModTask> = iter.by_ref().take(chunk_size).collect();
                if batch.is_empty() {
                    break;
                }
                batches.push(batch);
            }
            let mut merged = Vec::new();
            std::thread::scope(|scope| {
                let handles: Vec<_> = batches
                    .into_iter()
                    .map(|batch| {
                        scope.spawn(move || {
                            batch
                                .into_iter()
                                .map(|task| {
                                    let parsed = parse_fallback(&task.file_name, &task.path);
                                    (task, parsed)
                                })
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                for h in handles {
                    match h.join() {
                        Ok(chunk) => merged.extend(chunk),
                        Err(_) => {
                            crate::logging::AppLogger::error(
                                "mods_scanner",
                                "平行解析模組中繼資料執行緒異常中止（panic），部分模組可能未納入本次掃描",
                            );
                        }
                    }
                }
            });
            merged
        } else {
            uncached
                .into_iter()
                .map(|task| {
                    let parsed = parse_fallback(&task.file_name, &task.path);
                    (task, parsed)
                })
                .collect()
        };

        for (task, parsed) in parsed_uncached {
            if let Some(c) = cache.as_mut() {
                let mut map = BTreeMap::new();
                map.insert("id".to_owned(), parsed.id.clone());
                map.insert("name".to_owned(), parsed.name.clone());
                map.insert("version".to_owned(), parsed.version.clone());
                map.insert("loader".to_owned(), parsed.loader_hint.clone());
                map.insert("authors".to_owned(), parsed.authors.clone());
                map.insert("description".to_owned(), parsed.description.clone());
                map.insert("mc_version".to_owned(), parsed.minecraft_version.clone());
                map.insert("embedded_ids".to_owned(), parsed.embedded_ids.join(","));
                map.insert("_meta_ver".to_owned(), "5".to_owned());
                c.put_metadata(&task.file_name, map, task.file_size, task.mtime_ticks);
                cache_dirty = true;
            }
            results.push(InstalledModInfo {
                file_name: task.file_name,
                path: task.path,
                enabled: task.enabled,
                id: parsed.id,
                name: parsed.name,
                version: parsed.version,
                loader_hint: parsed.loader_hint,
                file_size: task.file_size,
                authors: parsed.authors,
                description: parsed.description,
                minecraft_version: parsed.minecraft_version,
                modified_time: task.modified_time,
                embedded_ids: parsed.embedded_ids,
            });
        }

        if let Some(c) = cache.as_mut() {
            c.cleanup_stale(&live_names);
            if cache_dirty && let Err(err) = c.save() {
                crate::AppLogger::warn("mods", format!("寫入模組索引快取失敗：{err}"));
            }
        }

        results.sort_unstable_by(|a, b| {
            a.name
                .bytes()
                .map(|ch| ch.to_ascii_lowercase())
                .cmp(b.name.bytes().map(|ch| ch.to_ascii_lowercase()))
        });
        Ok(results)
    }

    /// 切換模組／外掛的啟用狀態（.jar ↔ .jar.disabled），回傳新路徑。
    pub fn toggle_enabled(path: &Path) -> CoreResult<PathBuf> {
        if msm_win32::is_reparse_point(path).unwrap_or(true) {
            return Err(CoreError::validation(
                "拒絕操作符號連結或 Junction 模組檔案",
            ));
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            return Err(CoreError::validation("模組檔案路徑無效"));
        };
        let parent = path
            .parent()
            .ok_or_else(|| CoreError::validation("找不到模組上層目錄"))?;
        let new_name = if let Some(stripped) = name.strip_suffix(".disabled") {
            stripped.to_owned()
        } else if name.to_ascii_lowercase().ends_with(".jar") {
            format!("{name}.disabled")
        } else {
            return Err(CoreError::validation(format!("不支援的模組副檔名：{name}")));
        };

        let target = parent.join(new_name);
        if target.exists() {
            return Err(CoreError::validation(format!(
                "目標檔案已存在：{}",
                target.display()
            )));
        }
        fs::rename(path, &target)
            .map_err(|e| CoreError::io(format!("切換模組啟用狀態失敗：{e}")))?;
        Ok(target)
    }
}

struct ParsedJarMeta {
    id: String,
    name: String,
    version: String,
    loader_hint: String,
    authors: String,
    description: String,
    minecraft_version: String,
    embedded_ids: Vec<String>,
}

/// 擷取 Jar-in-Jar 內嵌模組 ID（支援 Forge/NeoForge `META-INF/jarjar/metadata.json` 與 Fabric/Quilt `jars[]`）。
fn read_embedded_jar_ids<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    fabric_json: Option<&Value>,
    quilt_json: Option<&Value>,
) -> Vec<String> {
    const MAX_EMBEDDED: usize = 64;
    let mut ids: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut push_id = |raw: &str| {
        if ids.len() >= MAX_EMBEDDED {
            return;
        }
        let cleaned = raw.trim().to_ascii_lowercase();
        if !cleaned.is_empty() && seen.insert(cleaned.clone()) {
            ids.push(cleaned);
        }
    };

    if let Some(jarjar_text) = read_zip_text(archive, "META-INF/jarjar/metadata.json")
        && let Ok(v) = serde_json::from_str::<Value>(&jarjar_text)
        && let Some(jars) = v.get("jars").and_then(Value::as_array)
    {
        for entry in jars.iter().take(MAX_EMBEDDED) {
            if let Some(artifact) = entry
                .get("identifier")
                .and_then(|id| id.get("artifact"))
                .and_then(Value::as_str)
            {
                push_id(artifact);
            }
        }
    }

    if let Some(v) = fabric_json
        && let Some(jars) = v.get("jars").and_then(Value::as_array)
    {
        for entry in jars.iter().take(MAX_EMBEDDED) {
            if let Some(file) = entry.get("file").and_then(Value::as_str)
                && let Some(stem) = embedded_jar_file_to_id(file)
            {
                push_id(&stem);
            }
        }
    }

    if let Some(v) = quilt_json
        && let Some(jars) = v
            .get("quilt_loader")
            .and_then(|l| l.get("jars"))
            .and_then(Value::as_array)
    {
        for entry in jars.iter().take(MAX_EMBEDDED) {
            let file_opt = entry
                .as_str()
                .or_else(|| entry.get("file").and_then(Value::as_str));
            if let Some(file) = file_opt
                && let Some(stem) = embedded_jar_file_to_id(file)
            {
                push_id(&stem);
            }
        }
    }

    ids
}

fn embedded_jar_file_to_id(file_path: &str) -> Option<String> {
    let base = file_path.rsplit(['/', '\\']).next()?;
    let stem = base.strip_suffix(".jar").unwrap_or(base);
    // 截取版本數字段之前的模組名稱（如 flywheel-forge-1.20.1-1.0.5 -> flywheel）
    let mut end = stem.len();
    for (idx, part) in stem.match_indices('-') {
        if let Some(next_ch) = stem[idx + part.len()..].chars().next()
            && next_ch.is_ascii_digit()
        {
            end = idx;
            break;
        }
    }
    let candidate = stem[..end].trim_matches(['-', '_']);
    (!candidate.is_empty()).then(|| candidate.to_ascii_lowercase())
}

fn read_jar_metadata(path: &Path) -> Option<ParsedJarMeta> {
    let stable = crate::fs::SafeFileSystem::resolve_stable_path(path, false).ok()?;
    let file = msm_win32::open_file_no_reparse(&stable, false, false).ok()?;
    let mut archive = ZipArchive::new(BufReader::with_capacity(64 * 1024, file)).ok()?;

    if let Some(text) = read_zip_text(&mut archive, "fabric.mod.json") {
        let v: Value = serde_json::from_str(&text).ok()?;
        let id = v.get("id").and_then(Value::as_str).unwrap_or("unknown");
        let name = v.get("name").and_then(Value::as_str).unwrap_or(id);
        let version = v
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let description = v
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        let authors = v
            .get("authors")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|a| a.as_str().or_else(|| a.get("name").and_then(Value::as_str)))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let minecraft_version = v
            .get("depends")
            .and_then(|d| d.get("minecraft"))
            .and_then(|val| match val {
                Value::String(s) => Some(s.clone()),
                Value::Array(arr) => {
                    let joined: Vec<&str> = arr.iter().filter_map(Value::as_str).collect();
                    if joined.is_empty() {
                        None
                    } else {
                        Some(joined.join(" || "))
                    }
                }
                _ => None,
            })
            .unwrap_or_default();
        let embedded_ids = read_embedded_jar_ids(&mut archive, Some(&v), None);
        return Some(ParsedJarMeta {
            id: id.to_owned(),
            name: name.to_owned(),
            version: version.to_owned(),
            loader_hint: "Fabric".to_owned(),
            authors,
            description,
            minecraft_version,
            embedded_ids,
        });
    }

    if let Some(text) = read_zip_text(&mut archive, "quilt.mod.json") {
        let v: Value = serde_json::from_str(&text).ok()?;
        let loader = v.get("quilt_loader");
        let meta = loader.and_then(|l| l.get("metadata"));
        let id = loader
            .and_then(|l| l.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let name = meta
            .and_then(|m| m.get("name"))
            .and_then(Value::as_str)
            .unwrap_or(id);
        let version = loader
            .and_then(|l| l.get("version"))
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let description = meta
            .and_then(|m| m.get("description"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        let authors = meta
            .and_then(|m| m.get("contributors"))
            .and_then(Value::as_object)
            .map(|obj| obj.keys().cloned().collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        let minecraft_version = loader
            .and_then(|l| l.get("depends"))
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter().find_map(|d| {
                    let dep_id = d.get("id").and_then(Value::as_str)?;
                    if dep_id.eq_ignore_ascii_case("minecraft") {
                        d.get("versions").and_then(|v| match v {
                            Value::String(s) => Some(s.clone()),
                            Value::Array(list) => list
                                .iter()
                                .filter_map(Value::as_str)
                                .next()
                                .map(str::to_owned),
                            _ => None,
                        })
                    } else {
                        None
                    }
                })
            })
            .unwrap_or_default();
        let embedded_ids = read_embedded_jar_ids(&mut archive, None, Some(&v));
        return Some(ParsedJarMeta {
            id: id.to_owned(),
            name: name.to_owned(),
            version: version.to_owned(),
            loader_hint: "Quilt".to_owned(),
            authors,
            description,
            minecraft_version,
            embedded_ids,
        });
    }

    for (entry, hint) in [
        ("META-INF/neoforge.mods.toml", "NeoForge"),
        ("META-INF/mods.toml", "Forge"),
    ] {
        if let Some(text) = read_zip_text(&mut archive, entry) {
            let (id, name, mut version) = parse_forge_mods_toml(&text);
            if version.eq_ignore_ascii_case("${file.jarVersion}")
                && let Some(manifest_ver) = read_manifest_implementation_version(&mut archive)
            {
                version = manifest_ver;
            }
            let authors = parse_toml_field_in_mods_section(&text, "authors").unwrap_or_default();
            let description =
                parse_toml_field_in_mods_section(&text, "description").unwrap_or_default();
            let minecraft_version =
                parse_forge_minecraft_dependency_range(&text).unwrap_or_default();
            let embedded_ids = read_embedded_jar_ids(&mut archive, None, None);
            return Some(ParsedJarMeta {
                id,
                name,
                version,
                loader_hint: hint.to_owned(),
                authors,
                description,
                minecraft_version,
                embedded_ids,
            });
        }
    }

    for entry in ["paper-plugin.yml", "plugin.yml"] {
        if let Some(text) = read_zip_text(&mut archive, entry) {
            let name =
                parse_top_level_yaml_kv(&text, "name").unwrap_or_else(|| "unknown".to_owned());
            let version =
                parse_top_level_yaml_kv(&text, "version").unwrap_or_else(|| "unknown".to_owned());
            let authors = parse_top_level_yaml_kv(&text, "author").unwrap_or_default();
            let description = parse_top_level_yaml_kv(&text, "description").unwrap_or_default();
            let mc_version = parse_top_level_yaml_kv(&text, "api-version").unwrap_or_default();
            return Some(ParsedJarMeta {
                id: name.clone(),
                name,
                version,
                loader_hint: "Paper".to_owned(),
                authors,
                description,
                minecraft_version: mc_version,
                embedded_ids: Vec::new(),
            });
        }
    }

    if let Some(manifest) = read_zip_text(&mut archive, "META-INF/MANIFEST.MF") {
        let title = parse_manifest_header(&manifest, "Implementation-Title")
            .or_else(|| parse_manifest_header(&manifest, "Specification-Title"));
        let version = parse_manifest_header(&manifest, "Implementation-Version")
            .or_else(|| parse_manifest_header(&manifest, "Specification-Version"));
        if let Some(name) = title {
            let clean_ver = version.unwrap_or_else(|| "unknown".to_owned());
            return Some(ParsedJarMeta {
                id: name.clone(),
                name,
                version: clean_ver,
                loader_hint: "Forge".to_owned(),
                authors: String::new(),
                description: String::new(),
                minecraft_version: String::new(),
                embedded_ids: Vec::new(),
            });
        }
    }

    None
}

fn parse_manifest_header(text: &str, header: &str) -> Option<String> {
    for raw in text.lines() {
        let line = raw.trim();
        if let Some((lhs, rhs)) = line.split_once(':')
            && lhs.trim().eq_ignore_ascii_case(header)
        {
            let val = rhs.trim();
            if !val.is_empty() {
                return Some(val.to_owned());
            }
        }
    }
    None
}

fn parse_toml_field_in_mods_section(content: &str, key_target: &str) -> Option<String> {
    let bytes = content.as_bytes();
    let mut in_mods_section = false;
    let mut seen_any_section = false;
    let mut top_level_fallback: Option<String> = None;
    let mut pos = 0usize;
    while pos < bytes.len() {
        let line_start = pos;
        let line_end = content[pos..]
            .find('\n')
            .map(|offset| pos + offset)
            .unwrap_or(content.len());
        let line = content[line_start..line_end].trim();
        let next_line = (line_end + 1).min(content.len());
        if line.is_empty() || line.starts_with('#') {
            pos = next_line;
            continue;
        }
        if line.starts_with('[') {
            seen_any_section = true;
            let header = strip_unquoted_comment(line).trim();
            in_mods_section = header.eq_ignore_ascii_case("[[mods]]");
            pos = next_line;
            continue;
        }
        if !in_mods_section && seen_any_section {
            pos = next_line;
            continue;
        }
        if let Some(eq_rel) = content[line_start..line_end].find('=') {
            let key = content[line_start..line_start + eq_rel].trim();
            let val_start = line_start + eq_rel + 1;
            let (value, consumed_to) = extract_toml_value_at(content, val_start);
            if key.eq_ignore_ascii_case(key_target) {
                let cleaned = value.trim();
                if !cleaned.is_empty() && cleaned != "\"\"" && cleaned != "''" {
                    if in_mods_section {
                        return Some(cleaned.to_owned());
                    }
                    top_level_fallback = Some(cleaned.to_owned());
                } else if in_mods_section {
                    return top_level_fallback;
                }
            }
            pos = consumed_to.max(next_line);
            continue;
        }
        pos = next_line;
    }
    top_level_fallback
}

/// 支援 TOML 多行常值字串（`'''...'''`）、多行基本字串（`"""..."""`）、單雙引號與行內註解剝離。
fn extract_toml_value_at(content: &str, mut pos: usize) -> (String, usize) {
    let bytes = content.as_bytes();
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t' | b'\r' | b'\n') {
        pos += 1;
    }
    if pos >= bytes.len() {
        return (String::new(), content.len());
    }
    if content[pos..].starts_with("'''") {
        let start = pos + 3;
        return match content[start..].find("'''") {
            Some(rel) => {
                let end = start + rel;
                (content[start..end].trim().to_owned(), end + 3)
            }
            None => (content[start..].trim().to_owned(), content.len()),
        };
    }
    if content[pos..].starts_with("\"\"\"") {
        let start = pos + 3;
        return match find_unescaped_toml_quote(content, start, "\"\"\"") {
            Some(end) => (unescape_toml_string(content[start..end].trim()), end + 3),
            None => (unescape_toml_string(content[start..].trim()), content.len()),
        };
    }
    if bytes[pos] == b'\'' {
        let start = pos + 1;
        return match content[start..].find('\'') {
            Some(rel) => {
                let end = start + rel;
                (content[start..end].trim().to_owned(), end + 1)
            }
            None => (content[start..].trim().to_owned(), content.len()),
        };
    }
    if bytes[pos] == b'"' {
        let start = pos + 1;
        return match find_unescaped_toml_quote(content, start, "\"") {
            Some(end) => (unescape_toml_string(content[start..end].trim()), end + 1),
            None => (unescape_toml_string(content[start..].trim()), content.len()),
        };
    }
    let eol = content[pos..]
        .find('\n')
        .map(|rel| pos + rel)
        .unwrap_or(content.len());
    let raw = &content[pos..eol];
    let stripped = raw.split('#').next().unwrap_or(raw).trim();
    (stripped.to_owned(), (eol + 1).min(content.len()))
}

fn find_unescaped_toml_quote(content: &str, start: usize, quote: &str) -> Option<usize> {
    let mut search = start;
    while let Some(rel) = content[search..].find(quote) {
        let idx = search + rel;
        let mut backslashes = 0usize;
        let bytes = content.as_bytes();
        let mut j = idx;
        while j > start && bytes[j - 1] == b'\\' {
            backslashes += 1;
            j -= 1;
        }
        if backslashes.is_multiple_of(2) {
            return Some(idx);
        }
        search = idx + 1;
    }
    None
}

fn unescape_toml_string(value: &str) -> String {
    if !value.contains('\\') {
        return value.to_owned();
    }
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// 計算指定檔案的小寫十六進位 SHA-512 雜湊（供 Modrinth 批次更新檢查使用）。
pub fn compute_file_sha512(path: &Path) -> CoreResult<String> {
    crate::http::compute_file_hash_hex(path, msm_core::HashAlgorithm::Sha512)
}

fn read_zip_text<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
) -> Option<String> {
    let entry = archive.by_name(name).ok()?;
    if entry.size() > MAX_META_BYTES {
        return None;
    }
    let mut text = String::new();
    entry.take(MAX_META_BYTES).read_to_string(&mut text).ok()?;
    Some(text)
}

fn read_manifest_implementation_version<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
) -> Option<String> {
    let text = read_zip_text(archive, "META-INF/MANIFEST.MF")?;
    for raw in text.lines() {
        let line = raw.trim();
        if let Some((lhs, rhs)) = line.split_once(':')
            && lhs.trim().eq_ignore_ascii_case("Implementation-Version")
        {
            let val = rhs.trim();
            if !val.is_empty() {
                return Some(val.to_owned());
            }
        }
    }
    None
}

/// 僅解析第一個 [[mods]] 區塊中的 modId、displayName、version，避免誤抓 [[dependencies.*]] 與行尾註解。
fn parse_forge_mods_toml(content: &str) -> (String, String, String) {
    let mut in_first_mods = false;
    let mut seen_mods = false;
    let mut mod_id: Option<String> = None;
    let mut display_name: Option<String> = None;
    let mut version: Option<String> = None;
    let mut in_multiline: Option<&str> = None;

    for raw in content.lines() {
        if let Some(delim) = in_multiline {
            if raw.contains(delim) {
                in_multiline = None;
            }
            continue;
        }
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        for delim in ["\"\"\"", "'''"] {
            if let Some((_, rest)) = line.split_once(delim)
                && !rest.contains(delim)
            {
                in_multiline = Some(delim);
            }
        }
        if in_multiline.is_some() {
            continue;
        }
        if line.starts_with('[') {
            let header = strip_unquoted_comment(line).trim();
            if header.eq_ignore_ascii_case("[[mods]]") {
                if seen_mods {
                    break;
                }
                seen_mods = true;
                in_first_mods = true;
            } else {
                in_first_mods = false;
            }
            continue;
        }
        if !in_first_mods {
            continue;
        }
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        let key = lhs.trim();
        let val = clean_scalar_value(rhs);
        if val.is_empty() {
            continue;
        }
        if key.eq_ignore_ascii_case("modId") && mod_id.is_none() {
            mod_id = Some(val);
        } else if key.eq_ignore_ascii_case("displayName") && display_name.is_none() {
            display_name = Some(val);
        } else if key.eq_ignore_ascii_case("version") && version.is_none() {
            version = Some(val);
        }
    }

    let id = mod_id.unwrap_or_else(|| "unknown".to_owned());
    let name = display_name.unwrap_or_else(|| id.clone());
    let ver = version.unwrap_or_else(|| "unknown".to_owned());
    (id, name, ver)
}

/// 從 Forge / NeoForge `mods.toml` 的 `[[dependencies.*]]` 區塊解析 `modId = "minecraft"` 的 `versionRange`。
fn parse_forge_minecraft_dependency_range(content: &str) -> Option<String> {
    let mut in_dep_section = false;
    let mut current_mod_id: Option<String> = None;
    let mut current_range: Option<String> = None;
    let mut in_multiline: Option<&str> = None;

    for raw in content.lines() {
        if let Some(delim) = in_multiline {
            if raw.contains(delim) {
                in_multiline = None;
            }
            continue;
        }
        let stripped = strip_unquoted_comment(raw).trim();
        if stripped.is_empty() {
            continue;
        }
        for delim in ["\"\"\"", "'''"] {
            if let Some((_, rest)) = stripped.split_once(delim)
                && !rest.contains(delim)
            {
                in_multiline = Some(delim);
            }
        }
        if in_multiline.is_some() {
            continue;
        }
        if stripped.starts_with('[') {
            if in_dep_section
                && current_mod_id
                    .as_deref()
                    .is_some_and(|id| id.eq_ignore_ascii_case("minecraft"))
                && let Some(range) = current_range.take()
            {
                return Some(range);
            }
            let lower = stripped.to_ascii_lowercase();
            in_dep_section = lower.starts_with("[[dependencies");
            current_mod_id = None;
            current_range = None;
            continue;
        }
        if !in_dep_section {
            continue;
        }
        let Some((lhs, rhs)) = stripped.split_once('=') else {
            continue;
        };
        let key = lhs.trim();
        let val = clean_scalar_value(rhs);
        if val.is_empty() {
            continue;
        }
        if key.eq_ignore_ascii_case("modId") {
            current_mod_id = Some(val);
        } else if key.eq_ignore_ascii_case("versionRange") {
            current_range = Some(val);
        }
    }

    if in_dep_section
        && current_mod_id
            .as_deref()
            .is_some_and(|id| id.eq_ignore_ascii_case("minecraft"))
    {
        return current_range;
    }
    None
}

/// 僅解析頂層 YAML 鍵值（無前導空白），忽略巢狀區塊如 commands: / dependencies: 與行尾 # 註解。
fn parse_top_level_yaml_kv(content: &str, key: &str) -> Option<String> {
    for raw in content.lines() {
        if raw.starts_with(' ') || raw.starts_with('\t') {
            continue;
        }
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((lhs, rhs)) = line.split_once(':') else {
            continue;
        };
        if lhs.trim().eq_ignore_ascii_case(key) {
            let val = clean_scalar_value(rhs);
            if !val.is_empty() {
                return Some(val);
            }
        }
    }
    None
}

fn strip_unquoted_comment(raw: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    for (idx, ch) in raw.char_indices() {
        match ch {
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => return &raw[..idx],
            _ => {}
        }
    }
    raw
}

fn clean_scalar_value(rhs: &str) -> String {
    strip_unquoted_comment(rhs)
        .trim()
        .trim_matches(['"', '\''])
        .trim()
        .to_owned()
}

/// 優先從 `.modcache/mod_index.json` 讀取符合檔案大小與修改時間的 SHA-512，未命中時才計算並寫回快取。
pub fn compute_file_sha512_cached(
    path: &Path,
    file_name: &str,
    cache: Option<&mut ModIndexPersistence>,
) -> CoreResult<(String, bool)> {
    let meta =
        fs::metadata(path).map_err(|e| CoreError::io(format!("讀取模組檔中繼資料失敗：{e}")))?;
    let size = meta.len();
    let mtime_ticks = meta
        .modified()
        .ok()
        .map(crate::java::detector::system_time_to_dotnet_ticks)
        .unwrap_or(0);

    if let Some(c) = cache.as_deref()
        && let Some(hit) = c.get_hash(file_name, "sha512", size, mtime_ticks)
        && !hit.is_empty()
    {
        return Ok((hit.to_owned(), false));
    }

    let computed = compute_file_sha512(path)?;
    if let Some(c) = cache {
        c.put_hash(file_name, "sha512", &computed, size, mtime_ticks);
        return Ok((computed, true));
    }
    Ok((computed, false))
}
