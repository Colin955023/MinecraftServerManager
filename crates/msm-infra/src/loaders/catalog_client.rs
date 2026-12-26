//! 遠端載入器版本目錄用戶端（含記憶體與磁碟快取）。

use std::path::Path;
use std::time::Duration;

use msm_core::{CoreError, CoreResult, HttpPort};
use msm_domain::LoaderKind;

use crate::http::HttpDownloadClient;
use crate::loaders::catalog::allowed_hosts_for_loader;
use crate::loaders::parsers::{
    compare_mc_desc, make_loader_entry, neoforge_mc_versions, parse_fabric_game_versions,
    parse_fabric_loader_versions, parse_forge_loader_entries, parse_forge_mc_versions,
    parse_neoforge_versions, parse_paper_builds, parse_paper_versions,
    select_neoforge_compact_entries,
};
use crate::loaders::version_cache::{
    CachedLoaderVersion, has_official_server_jar, is_official_release_version,
    read_loader_build_entries_memory, read_loader_build_entries_stale, read_mc_versions_cache,
    write_loader_build_entries_memory, write_mc_versions_cache,
};
use crate::logging::AppLogger;

pub(crate) const MAX_API_JSON_BYTES: u64 = 16 * 1024 * 1024;
pub(crate) const HTTP_USER_AGENT: &str = "MinecraftServerManager/3.0";
pub(crate) const PAPER_FILL_V3_PROJECT_URL: &str = "https://fill.papermc.io/v3/projects/paper";

/// 遠端載入器版本目錄用戶端。
pub struct LoaderCatalogClient {
    http: HttpDownloadClient,
}

impl LoaderCatalogClient {
    pub fn new() -> CoreResult<Self> {
        Ok(Self {
            http: HttpDownloadClient::new(HTTP_USER_AGENT, Duration::from_secs(20))?,
        })
    }

    /// 取得指定載入器支援的 Minecraft 正式版本清單（最新在前）。
    pub fn fetch_minecraft_versions(&self, loader: LoaderKind) -> CoreResult<Vec<String>> {
        let hosts = allowed_hosts_for_loader(loader);
        match loader {
            LoaderKind::Paper => {
                let text =
                    self.http
                        .get_text(PAPER_FILL_V3_PROJECT_URL, hosts, MAX_API_JSON_BYTES)?;
                let mut candidates = parse_paper_versions(&text)?;
                candidates.retain(|v| has_official_server_jar(v));
                // 僅保留至少有一個含 HTTPS 下載連結之 STABLE build 的 Paper 版本，採 4 執行緒有限併發降低串列等待。
                let next_idx = std::sync::atomic::AtomicUsize::new(0);
                let ok_flags = std::sync::Mutex::new(vec![false; candidates.len()]);
                let worker_count = candidates.len().clamp(1, 4);
                std::thread::scope(|scope| {
                    for _ in 0..worker_count {
                        scope.spawn(|| {
                            loop {
                                let idx =
                                    next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                if idx >= candidates.len() {
                                    break;
                                }
                                let ver = &candidates[idx];
                                let builds_url =
                                    format!("{PAPER_FILL_V3_PROJECT_URL}/versions/{ver}/builds");
                                match self
                                    .http
                                    .get_text(&builds_url, hosts, MAX_API_JSON_BYTES)
                                    .and_then(|json| {
                                        crate::loaders::parsers::parse_paper_fill_v3_builds(&json)
                                    }) {
                                    Ok(builds)
                                        if builds
                                            .iter()
                                            .any(|b| b.download_url.starts_with("https://")) =>
                                    {
                                        if let Ok(mut guard) = ok_flags.lock() {
                                            guard[idx] = true;
                                        }
                                    }
                                    Ok(_) => {
                                        crate::logging::AppLogger::info(
                                            "catalog",
                                            format!("略過無 STABLE 下載連結的 Paper 版本：{ver}"),
                                        );
                                    }
                                    Err(err) => {
                                        crate::logging::AppLogger::warn_with_detail(
                                            "catalog",
                                            format!(
                                                "檢查 Paper {ver} 下載建置失敗，略過不寫入快取"
                                            ),
                                            &err,
                                        );
                                    }
                                }
                            }
                        });
                    }
                });
                let flags = ok_flags.into_inner().unwrap_or_default();
                let verified: Vec<String> = candidates
                    .into_iter()
                    .zip(flags)
                    .filter_map(|(v, ok)| ok.then_some(v))
                    .collect();
                Ok(verified)
            }
            LoaderKind::Vanilla => {
                let text = self.http.get_text(
                    crate::loaders::catalog::MOJANG_VERSION_MANIFEST_URL,
                    hosts,
                    MAX_API_JSON_BYTES,
                )?;
                let urls = crate::loaders::java_requirement::parse_manifest_release_urls(&text)?;
                let mut versions: Vec<String> = urls
                    .into_iter()
                    .filter(|(v, url)| {
                        is_official_release_version(v)
                            && has_official_server_jar(v)
                            && url.starts_with("https://")
                    })
                    .map(|(v, _)| v)
                    .collect();
                versions.sort_unstable_by(|a, b| compare_mc_desc(a, b));
                versions.dedup();
                Ok(versions)
            }
            LoaderKind::Fabric => {
                let text = self.http.get_text(
                    "https://meta.fabricmc.net/v2/versions/game",
                    hosts,
                    MAX_API_JSON_BYTES,
                )?;
                parse_fabric_game_versions(&text)
            }
            LoaderKind::Quilt => {
                let text = self.http.get_text(
                    "https://meta.quiltmc.org/v3/versions/game",
                    hosts,
                    MAX_API_JSON_BYTES,
                )?;
                parse_fabric_game_versions(&text)
            }
            LoaderKind::Forge => {
                let text = self.http.get_text(
                    "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json",
                    hosts,
                    MAX_API_JSON_BYTES,
                )?;
                parse_forge_mc_versions(&text)
            }
            LoaderKind::NeoForge => {
                let text = self.http.get_text(
                    "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge",
                    hosts,
                    MAX_API_JSON_BYTES,
                )?;
                let all = parse_neoforge_versions(&text)?;
                Ok(neoforge_mc_versions(&all))
            }
            _ => Err(CoreError::validation(format!(
                "不支援查詢載入器 {} 的版本清單",
                loader.descriptor().display_name
            ))),
        }
    }

    /// 優先讀取記憶體或磁碟快取（12 小時 TTL）取得 Minecraft 版本清單；缺少、過期或 force_reload 時才連線抓取並寫回快取。
    pub fn fetch_minecraft_versions_cached(
        &self,
        cache_dir: &Path,
        loader: LoaderKind,
        force_reload: bool,
    ) -> CoreResult<Vec<String>> {
        if !force_reload && let Some(cached) = read_mc_versions_cache(cache_dir, loader, false) {
            return Ok(cached.into_iter().map(|e| e.version).collect());
        }
        match self.fetch_minecraft_versions(loader) {
            Ok(versions) if !versions.is_empty() => {
                let entries: Vec<CachedLoaderVersion> = versions
                    .iter()
                    .map(|v| make_loader_entry(v.clone(), Some(v.clone()), true, None))
                    .collect();
                write_mc_versions_cache(cache_dir, loader, &entries);
                Ok(versions)
            }
            Ok(other) => {
                if let Some(stale) = read_mc_versions_cache(cache_dir, loader, true) {
                    AppLogger::warn(
                        "loader_catalog",
                        format!(
                            "抓取 {} 版本清單為空，改用過期快取",
                            loader.descriptor().display_name
                        ),
                    );
                    Ok(stale.into_iter().map(|e| e.version).collect())
                } else {
                    Ok(other)
                }
            }
            Err(err) => {
                if let Some(stale) = read_mc_versions_cache(cache_dir, loader, true) {
                    AppLogger::warn(
                        "loader_catalog",
                        format!(
                            "抓取 {} 版本清單失敗（{err}），改用過期快取",
                            loader.descriptor().display_name
                        ),
                    );
                    Ok(stale.into_iter().map(|e| e.version).collect())
                } else {
                    AppLogger::warn(
                        "loader_catalog",
                        format!(
                            "抓取 {} 版本清單失敗：{err}",
                            loader.descriptor().display_name
                        ),
                    );
                    Err(err)
                }
            }
        }
    }

    /// 優先讀取快取取得含 `channel`／`stable` 標註的載入器建置條目；缺少或 force_reload 時才連線抓取。
    pub fn fetch_loader_build_entries_cached(
        &self,
        cache_dir: &Path,
        loader: LoaderKind,
        mc_version: &str,
        force_reload: bool,
    ) -> CoreResult<Vec<CachedLoaderVersion>> {
        if !force_reload
            && let Some(cached) = read_loader_build_entries_memory(cache_dir, loader, mc_version)
        {
            return Ok(cached);
        }
        match self.fetch_loader_build_entries(loader, mc_version) {
            Ok(entries) if !entries.is_empty() => {
                let existing = read_loader_build_entries_memory(cache_dir, loader, mc_version);
                if existing.as_deref() != Some(entries.as_slice()) {
                    write_loader_build_entries_memory(cache_dir, loader, mc_version, &entries);
                }
                Ok(entries)
            }
            Ok(other) => {
                if let Some(stale) = read_loader_build_entries_stale(cache_dir, loader, mc_version)
                {
                    AppLogger::warn(
                        "loader_catalog",
                        format!(
                            "抓取 {}（{mc_version}）建置版本為空，改用過期快取",
                            loader.descriptor().display_name
                        ),
                    );
                    Ok(stale)
                } else {
                    Ok(other)
                }
            }
            Err(err) => {
                if let Some(stale) = read_loader_build_entries_stale(cache_dir, loader, mc_version)
                {
                    AppLogger::warn(
                        "loader_catalog",
                        format!(
                            "抓取 {}（{mc_version}）建置版本失敗（{err}），改用過期快取",
                            loader.descriptor().display_name
                        ),
                    );
                    Ok(stale)
                } else {
                    AppLogger::warn(
                        "loader_catalog",
                        format!(
                            "抓取 {}（{mc_version}）建置版本失敗：{err}",
                            loader.descriptor().display_name
                        ),
                    );
                    Err(err)
                }
            }
        }
    }

    /// 優先讀取記憶體快取取得載入器建置版本清單；缺少或 force_reload 時才連線抓取。
    pub fn fetch_loader_versions_cached(
        &self,
        cache_dir: &Path,
        loader: LoaderKind,
        mc_version: &str,
        force_reload: bool,
    ) -> CoreResult<Vec<String>> {
        Ok(self
            .fetch_loader_build_entries_cached(cache_dir, loader, mc_version, force_reload)?
            .into_iter()
            .map(|e| e.version)
            .collect())
    }

    /// 取得指定載入器與 Minecraft 版本對應的載入器版本清單（最新在前）。
    pub fn fetch_loader_versions(
        &self,
        loader: LoaderKind,
        mc_version: &str,
    ) -> CoreResult<Vec<String>> {
        Ok(self
            .fetch_loader_build_entries(loader, mc_version)?
            .into_iter()
            .map(|e| e.version)
            .collect())
    }

    /// 取得指定載入器與 Minecraft 版本對應的快取條目（含 Forge recommended/latest 與 NeoForge stable/prerelease 標註）。
    pub fn fetch_loader_build_entries(
        &self,
        loader: LoaderKind,
        mc_version: &str,
    ) -> CoreResult<Vec<CachedLoaderVersion>> {
        let mc = mc_version.trim();
        if mc.is_empty() {
            return Err(CoreError::validation("Minecraft 版本不可為空"));
        }
        let hosts = allowed_hosts_for_loader(loader);
        match loader {
            LoaderKind::Paper => {
                let url = format!("{PAPER_FILL_V3_PROJECT_URL}/versions/{mc}/builds");
                let text = self.http.get_text(&url, hosts, MAX_API_JSON_BYTES)?;
                Ok(parse_paper_builds(&text)?
                    .into_iter()
                    .map(|v| make_loader_entry(v, Some(mc.to_owned()), true, None))
                    .collect())
            }
            LoaderKind::Fabric | LoaderKind::Quilt => {
                let url = if loader == LoaderKind::Fabric {
                    "https://meta.fabricmc.net/v2/versions/loader"
                } else {
                    "https://meta.quiltmc.org/v3/versions/loader"
                };
                let text = self.http.get_text(url, hosts, MAX_API_JSON_BYTES)?;
                Ok(parse_fabric_loader_versions(&text)?
                    .into_iter()
                    .map(|v| make_loader_entry(v, None, true, None))
                    .collect())
            }
            LoaderKind::Forge => {
                let text = self.http.get_text(
                    "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json",
                    hosts,
                    MAX_API_JSON_BYTES,
                )?;
                parse_forge_loader_entries(&text, mc)
            }
            LoaderKind::NeoForge => {
                let text = self.http.get_text(
                    "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge",
                    hosts,
                    MAX_API_JSON_BYTES,
                )?;
                let all = parse_neoforge_versions(&text)?;
                Ok(select_neoforge_compact_entries(&all, mc))
            }
            _ => Err(CoreError::validation(format!(
                "不支援查詢載入器 {} 的建置版本",
                loader.descriptor().display_name
            ))),
        }
    }
}
