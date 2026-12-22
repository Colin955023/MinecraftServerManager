//! 5 大載入器官方 API JSON 與 Maven XML 清單純解析函式。

use msm_core::{CoreError, CoreResult};
use serde_json::Value;

use crate::loaders::version_cache::{CachedLoaderVersion, is_official_release_version};

/// 建立精簡的載入器版本快取條目（減少重複結構體樣板）。
pub(crate) fn make_loader_entry(
    version: String,
    minecraft_version: Option<String>,
    stable: bool,
    channel: Option<&str>,
) -> CachedLoaderVersion {
    CachedLoaderVersion {
        version,
        url: None,
        stable,
        build: None,
        sha256: None,
        minecraft_version,
        java_major: None,
        channel: channel.map(str::to_owned),
    }
}

/// 解析 Paper 專案 JSON 的 Minecraft 正式版本清單（支援 Fill v3 群組物件與舊版陣列格式，最新在前）。
pub fn parse_paper_versions(json: &str) -> CoreResult<Vec<String>> {
    let root: Value = serde_json::from_str(json)
        .map_err(|e| CoreError::http(format!("解析 Paper 清單失敗：{e}")))?;
    let versions_val = root
        .get("versions")
        .ok_or_else(|| CoreError::http("Paper 回應缺少 versions 欄位"))?;
    let mut versions = Vec::new();
    if let Some(groups) = versions_val.as_object() {
        let mut seen = std::collections::HashSet::new();
        for group in groups.values() {
            if let Some(arr) = group.as_array() {
                for item in arr.iter().filter_map(Value::as_str) {
                    let trimmed = item.trim();
                    if is_official_release_version(trimmed) && seen.insert(trimmed.to_owned()) {
                        versions.push(trimmed.to_owned());
                    }
                }
            }
        }
        versions.sort_by(|a, b| compare_mc_desc(a, b));
    } else if let Some(arr) = versions_val.as_array() {
        versions = arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|v| is_official_release_version(v))
            .map(str::to_owned)
            .collect();
        versions.sort_by(|a, b| compare_mc_desc(a, b));
        versions.dedup();
    } else {
        return Err(CoreError::http("Paper versions 欄位格式錯誤"));
    }
    Ok(versions)
}

/// Paper Fill v3 單一建置下載描述。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaperBuildDownload {
    pub build_id: String,
    pub download_url: String,
    pub sha256: Option<String>,
}

/// 擷取 Paper Fill v3 build 物件中的 server 下載資訊（優先 server:application）。
fn extract_paper_download(build_elem: &Value) -> Option<(String, Option<String>)> {
    let downloads = build_elem.get("downloads")?.as_object()?;
    let target = downloads
        .get("server:application")
        .filter(|v| v.is_object())
        .or_else(|| {
            downloads
                .values()
                .find(|v| v.is_object() && v.get("url").and_then(Value::as_str).is_some())
        })?;
    let url = target.get("url")?.as_str()?.trim();
    if url.is_empty() {
        return None;
    }
    let sha256 = target
        .get("checksums")
        .and_then(|c| c.get("sha256"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    Some((url.to_owned(), sha256))
}

/// 解析 Paper Fill v3 builds 陣列，只保留 STABLE 且含 server 下載連結的建置（最新在前）。
pub fn parse_paper_fill_v3_builds(json: &str) -> CoreResult<Vec<PaperBuildDownload>> {
    let arr: Vec<Value> = serde_json::from_str(json)
        .map_err(|e| CoreError::http(format!("解析 Paper builds 失敗：{e}")))?;
    let mut builds: Vec<(u64, PaperBuildDownload)> = Vec::new();
    for item in arr {
        let Some(id_num) = item.get("id").and_then(Value::as_u64) else {
            continue;
        };
        let is_stable = item
            .get("channel")
            .and_then(Value::as_str)
            .is_some_and(|ch| ch.eq_ignore_ascii_case("STABLE"));
        if !is_stable {
            continue;
        }
        let Some((download_url, sha256)) = extract_paper_download(&item) else {
            continue;
        };
        builds.push((
            id_num,
            PaperBuildDownload {
                build_id: id_num.to_string(),
                download_url,
                sha256,
            },
        ));
    }
    builds.sort_by_key(|a| std::cmp::Reverse(a.0));
    Ok(builds.into_iter().map(|(_, b)| b).collect())
}

/// 解析 Paper 單一 Minecraft 版本的 build 編號清單（支援 Fill v3 陣列與舊版 v2 物件格式，最新在前）。
pub fn parse_paper_builds(json: &str) -> CoreResult<Vec<String>> {
    let trimmed = json.trim();
    if trimmed.starts_with('[') {
        return parse_paper_fill_v3_builds(trimmed)
            .map(|list| list.into_iter().map(|b| b.build_id).collect());
    }
    let root: Value = serde_json::from_str(trimmed)
        .map_err(|e| CoreError::http(format!("解析 Paper builds 失敗：{e}")))?;
    let mut builds: Vec<String> = root
        .get("builds")
        .and_then(Value::as_array)
        .ok_or_else(|| CoreError::http("Paper 回應缺少 builds 陣列"))?
        .iter()
        .filter_map(|v| {
            v.as_u64()
                .map(|n| n.to_string())
                .or_else(|| v.as_str().map(str::to_owned))
        })
        .collect();
    builds.reverse();
    Ok(builds)
}

/// 解析 Fabric／Quilt versions/game 正式穩定版本清單（維持官方最新在前順序）。
pub fn parse_fabric_game_versions(json: &str) -> CoreResult<Vec<String>> {
    let items: Vec<Value> = serde_json::from_str(json)
        .map_err(|e| CoreError::http(format!("解析 Fabric/Quilt MC 版本清單失敗：{e}")))?;
    Ok(items
        .into_iter()
        .filter(|item| item.get("stable").and_then(Value::as_bool).unwrap_or(false))
        .filter_map(|item| {
            item.get("version")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect())
}

/// 解析 Fabric／Quilt 載入器版本清單（穩定版優先）。
pub fn parse_fabric_loader_versions(json: &str) -> CoreResult<Vec<String>> {
    let items: Vec<Value> = serde_json::from_str(json)
        .map_err(|e| CoreError::http(format!("解析 Fabric/Quilt 載入器版本失敗：{e}")))?;
    let mut stable = Vec::new();
    let mut other = Vec::new();
    for item in items {
        let Some(ver) = item
            .get("loader")
            .and_then(|l| l.get("version"))
            .and_then(Value::as_str)
            .or_else(|| item.get("version").and_then(Value::as_str))
        else {
            continue;
        };
        let is_stable = item
            .get("loader")
            .and_then(|l| l.get("stable"))
            .and_then(Value::as_bool)
            .or_else(|| item.get("stable").and_then(Value::as_bool))
            .unwrap_or(true);
        if is_stable {
            stable.push(ver.to_owned());
        } else {
            other.push(ver.to_owned());
        }
    }
    if stable.is_empty() {
        Ok(other)
    } else {
        Ok(stable)
    }
}

/// 解析 Forge promotions_slim.json 取得支援的 Minecraft 版本清單（最新在前）。
pub fn parse_forge_mc_versions(json: &str) -> CoreResult<Vec<String>> {
    let root: Value = serde_json::from_str(json)
        .map_err(|e| CoreError::http(format!("解析 Forge promotions 失敗：{e}")))?;
    let promos = root
        .get("promos")
        .and_then(Value::as_object)
        .ok_or_else(|| CoreError::http("Forge promotions 缺少 promos 物件"))?;
    let mut versions: Vec<String> = promos
        .keys()
        .filter_map(|k| {
            k.strip_suffix("-recommended")
                .or_else(|| k.strip_suffix("-latest"))
        })
        .map(str::to_owned)
        .collect();
    versions.sort_by(|a, b| compare_mc_desc(a, b));
    versions.dedup();
    Ok(versions)
}

/// 解析 Forge promotions_slim.json 取得指定 Minecraft 版本的推薦與最新載入器版本。
pub fn parse_forge_loader_versions(json: &str, mc_version: &str) -> CoreResult<Vec<String>> {
    Ok(parse_forge_loader_entries(json, mc_version)?
        .into_iter()
        .map(|e| e.version)
        .collect())
}

/// 解析 Forge promotions_slim.json，僅保留 recommended / latest 並標註 `channel`。
/// 若兩者版本號相同，合併為單筆並標記 `channel = "recommended+latest"`。
pub fn parse_forge_loader_entries(
    json: &str,
    mc_version: &str,
) -> CoreResult<Vec<CachedLoaderVersion>> {
    let root: Value = serde_json::from_str(json)
        .map_err(|e| CoreError::http(format!("解析 Forge promotions 失敗：{e}")))?;
    let promos = root
        .get("promos")
        .and_then(Value::as_object)
        .ok_or_else(|| CoreError::http("Forge promotions 缺少 promos 物件"))?;
    let mc = mc_version.trim();
    let rec = promos
        .get(&format!("{mc}-recommended"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let latest = promos
        .get(&format!("{mc}-latest"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut out = Vec::new();
    match (rec, latest) {
        (Some(r), Some(l)) if r == l => {
            out.push(make_loader_entry(
                r.to_owned(),
                Some(mc.to_owned()),
                true,
                Some("recommended+latest"),
            ));
        }
        (Some(r), Some(l)) => {
            out.push(make_loader_entry(
                r.to_owned(),
                Some(mc.to_owned()),
                true,
                Some("recommended"),
            ));
            out.push(make_loader_entry(
                l.to_owned(),
                Some(mc.to_owned()),
                true,
                Some("latest"),
            ));
        }
        (Some(r), None) => {
            out.push(make_loader_entry(
                r.to_owned(),
                Some(mc.to_owned()),
                true,
                Some("recommended"),
            ));
        }
        (None, Some(l)) => {
            out.push(make_loader_entry(
                l.to_owned(),
                Some(mc.to_owned()),
                true,
                Some("latest"),
            ));
        }
        (None, None) => {}
    }
    Ok(out)
}

/// 解析 NeoForge maven 版本清單，回傳所有版本（最新在前）。
pub fn parse_neoforge_versions(json: &str) -> CoreResult<Vec<String>> {
    let root: Value = serde_json::from_str(json)
        .map_err(|e| CoreError::http(format!("解析 NeoForge 版本清單失敗：{e}")))?;
    let mut versions: Vec<String> = root
        .get("versions")
        .and_then(Value::as_array)
        .ok_or_else(|| CoreError::http("NeoForge 回應缺少 versions 陣列"))?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    versions.reverse();
    Ok(versions)
}

/// 判斷 Minecraft 版本是否支援 NeoForge（>= 1.20.1，含 26.x 以上）。
pub fn is_neoforge_compatible(mc_version: &str) -> bool {
    let trimmed = mc_version.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut parts = trimmed.split('.').map(|p| p.parse::<u32>());
    let Some(Ok(major)) = parts.next() else {
        return false;
    };
    let minor = match parts.next() {
        Some(Ok(v)) => v,
        None => 0,
        Some(Err(_)) => return false,
    };
    let patch = match parts.next() {
        Some(Ok(v)) => v,
        None => 0,
        Some(Err(_)) => return false,
    };
    major > 1 || (major == 1 && (minor > 20 || (minor == 20 && patch >= 1)))
}

/// 由單一 NeoForge 版本號推導對應的 Minecraft 版本（對齊 C# `MinecraftVersionSemantics.DeriveMinecraftVersionFromNeoForge`）。
///
/// - `47.x.y` → `1.20.1`
/// - `26.x.y.z`（`major >= 26`）→ `26.x.y`（若修訂號為 0 則為 `26.x`）
/// - `20.x.y`／`21.x.y`（`major >= 20`）→ `1.major` 或 `1.major.minor`
pub fn derive_mc_version_from_neoforge(neoforge_version: &str) -> Option<String> {
    let trimmed = neoforge_version.trim();
    if trimmed.is_empty() {
        return None;
    }
    let numeric_part = trimmed.split(['-', '+']).next()?.trim();
    let mut numbers = Vec::with_capacity(4);
    for seg in numeric_part.split('.') {
        if numbers.len() >= 4 || seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        numbers.push(seg.parse::<u32>().ok()?);
    }
    if !(3..=4).contains(&numbers.len()) {
        return None;
    }
    let major = numbers[0];
    let minor = numbers[1];
    if major == 47 {
        return Some("1.20.1".to_owned());
    }
    if major >= 26 {
        let patch = numbers[2];
        return Some(if patch > 0 {
            format!("{major}.{minor}.{patch}")
        } else {
            format!("{major}.{minor}")
        });
    }
    if major >= 20 {
        return Some(if minor == 0 {
            format!("1.{major}")
        } else {
            format!("1.{major}.{minor}")
        });
    }
    None
}

/// 由 NeoForge 版本號清單推導並排序對應的 Minecraft 版本清單（最新在前、去重）。
pub fn neoforge_mc_versions(all_versions: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for ver in all_versions {
        if let Some(mc) = derive_mc_version_from_neoforge(ver)
            && seen.insert(mc.clone())
        {
            out.push(mc);
        }
    }
    out.sort_by(|a, b| compare_mc_desc(a, b));
    out
}

/// 判斷載入器版本是否包含預發行關鍵字。
fn contains_prerelease_keyword(version: &str) -> bool {
    let lower = version.to_ascii_lowercase();
    ["alpha", "beta", "snapshot", "rc", "pre", "prerelease"]
        .iter()
        .any(|kw| lower.contains(kw))
}

/// 從 Maven maven-metadata.xml 擷取所有 <version>...</version> 項目（保持原序並去重）。
fn parse_maven_metadata_versions(xml: &str) -> Vec<String> {
    let mut versions = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut cursor = xml;
    while let Some(start_idx) = cursor.find("<version>") {
        let after_open = &cursor[start_idx + "<version>".len()..];
        let Some(end_idx) = after_open.find("</version>") else {
            break;
        };
        let raw = after_open[..end_idx].trim();
        if !raw.is_empty() && seen.insert(raw.to_owned()) {
            versions.push(raw.to_owned());
        }
        cursor = &after_open[end_idx + "</version>".len()..];
    }
    versions
}

/// 解析 Forge maven-metadata.xml 取得所有支援的 Minecraft 正式版本（最新在前）。
pub fn parse_forge_maven_mc_versions(xml: &str) -> Vec<String> {
    let mut mc_versions = Vec::new();
    for raw in parse_maven_metadata_versions(xml) {
        if let Some((mc, loader_ver)) = raw.split_once('-')
            && !mc.is_empty()
            && !contains_prerelease_keyword(loader_ver)
        {
            mc_versions.push(mc.to_owned());
        }
    }
    mc_versions.sort_by(|a, b| compare_mc_desc(a, b));
    mc_versions.dedup();
    mc_versions
}

/// 解析 Forge maven-metadata.xml 取得指定 Minecraft 版本的穩定載入器版本。
pub fn parse_forge_maven_loader_versions(xml: &str, mc_version: &str) -> Vec<String> {
    let target = mc_version.trim();
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for raw in parse_maven_metadata_versions(xml) {
        if let Some((mc, loader_ver)) = raw.split_once('-')
            && mc.eq_ignore_ascii_case(target)
            && !contains_prerelease_keyword(loader_ver)
            && seen.insert(loader_ver.to_owned())
        {
            out.push(loader_ver.to_owned());
        }
    }
    out.sort_by(|a, b| compare_mc_desc(a, b));
    out.truncate(4);
    out
}

/// 篩選符合指定 Minecraft 版本的 NeoForge 載入器版本（支援 1.20.1 / 47.x、1.20.2+、1.21.x 與 26.x）。
pub fn filter_neoforge_for_mc(all_versions: &[String], mc_version: &str) -> Vec<String> {
    let trimmed = mc_version.trim();
    if !is_neoforge_compatible(trimmed) {
        return Vec::new();
    }
    let is_mc26_plus = trimmed
        .split('.')
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .is_some_and(|m| m >= 26);
    let prefixed = is_mc26_plus.then(|| format!("1.{trimmed}"));
    let mut matched: Vec<String> = all_versions
        .iter()
        .filter(|v| {
            let Some(derived) = derive_mc_version_from_neoforge(v) else {
                return false;
            };
            derived.eq_ignore_ascii_case(trimmed)
                || prefixed
                    .as_deref()
                    .is_some_and(|p| derived.eq_ignore_ascii_case(p))
        })
        .cloned()
        .collect();
    matched.sort_by(|a, b| compare_mc_desc(a, b));
    matched
}

/// 精簡 NeoForge 版本清單：僅保留「最新 1 筆穩定版 + 最新 3 筆預發行版」，並標註 `stable` 與 `channel`。
pub fn select_neoforge_compact_entries(
    all_versions: &[String],
    mc_version: &str,
) -> Vec<CachedLoaderVersion> {
    let mc = mc_version.trim();
    let matched = filter_neoforge_for_mc(all_versions, mc);
    let mut out = Vec::new();
    let mut stable_count = 0usize;
    let mut prerelease_count = 0usize;
    for ver in matched {
        let is_pre = contains_prerelease_keyword(&ver);
        if !is_pre {
            if stable_count >= 1 {
                continue;
            }
            stable_count += 1;
            out.push(make_loader_entry(
                ver,
                Some(mc.to_owned()),
                true,
                Some("stable"),
            ));
        } else {
            if prerelease_count >= 3 {
                continue;
            }
            prerelease_count += 1;
            out.push(make_loader_entry(
                ver,
                Some(mc.to_owned()),
                false,
                Some("prerelease"),
            ));
        }
        if stable_count >= 1 && prerelease_count >= 3 {
            break;
        }
    }
    out
}

/// 從 Maven maven-metadata.xml 擷取 <release> 或 <latest>。
pub fn parse_maven_metadata_release(xml: &str) -> Option<String> {
    extract_xml_tag(xml, "release").or_else(|| extract_xml_tag(xml, "latest"))
}

fn extract_xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)?;
    let val = xml[start..start + end].trim();
    (!val.is_empty()).then_some(val.to_owned())
}

pub(crate) fn compare_mc_desc(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ia = a.split('.').filter_map(|s| s.parse::<u32>().ok());
    let mut ib = b.split('.').filter_map(|s| s.parse::<u32>().ok());
    loop {
        match (ia.next(), ib.next()) {
            (Some(na), Some(nb)) => {
                let ord = nb.cmp(&na);
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            (Some(_), None) => return std::cmp::Ordering::Less,
            (None, Some(_)) => return std::cmp::Ordering::Greater,
            (None, None) => return b.cmp(a),
        }
    }
}
