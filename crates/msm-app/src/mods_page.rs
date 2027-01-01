use msm_infra::logging::AppLogger;
use std::fs;
use std::path::{Path, PathBuf};

use msm_core::{CoreError, CoreResult};
use msm_domain::LoaderKind;
use msm_infra::mods::{
    InstalledModInfo, LocalModScanner, ModDependencyRef, ModIndexPersistence, ModListExportFormat,
    ModListExporter, ModrinthClient, ModrinthProjectHit, ModrinthVersionInfo,
    compute_file_sha512_cached,
};
use msm_infra::{SafeFileSystem, ServerRegistryStore};

fn resolve_project_title(titles: &std::collections::HashMap<String, String>, id: &str) -> String {
    titles
        .get(&id.to_ascii_lowercase())
        .cloned()
        .unwrap_or_else(|| id.to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModTargetServer {
    pub name: String,
    pub loader_kind: LoaderKind,
    pub loader_display: String,
    pub mc_version: String,
    pub content_dir_name: String,
    pub content_dir: PathBuf,
}

pub fn resolve_mod_target(servers_root: &Path, server_name: &str) -> CoreResult<ModTargetServer> {
    let trimmed = server_name.trim();
    let is_en = crate::i18n::is_english_active();
    if trimmed.is_empty() {
        return Err(CoreError::validation(crate::i18n::tr_active(
            "尚未選取伺服器",
            "No server selected",
        )));
    }
    let store = ServerRegistryStore::new(servers_root);
    let cfg = store.find_by_str(trimmed)?.ok_or_else(|| {
        CoreError::validation(if is_en {
            format!("Server not found: {trimmed}")
        } else {
            format!("找不到伺服器：{trimmed}")
        })
    })?;

    let content_dir_name = cfg.content_dir_name().to_owned();
    let content_dir = PathBuf::from(cfg.path()).join(&content_dir_name);
    Ok(ModTargetServer {
        name: cfg.name().as_str().to_owned(),
        loader_kind: cfg.loader_type(),
        loader_display: cfg.loader_type().descriptor().display_name.to_owned(),
        mc_version: cfg.minecraft_version().as_str().to_owned(),
        content_dir_name,
        content_dir,
    })
}

pub fn scan_server_mods(
    servers_root: &Path,
    server_name: &str,
    keyword: &str,
) -> CoreResult<(ModTargetServer, Vec<InstalledModInfo>)> {
    let target = resolve_mod_target(servers_root, server_name)?;
    let mut items = LocalModScanner::scan_directory(&target.content_dir)?;
    let kw = keyword.trim().to_ascii_lowercase();
    if !kw.is_empty() {
        items.retain(|m| {
            m.name.to_ascii_lowercase().contains(&kw)
                || m.id.to_ascii_lowercase().contains(&kw)
                || m.file_name.to_ascii_lowercase().contains(&kw)
        });
    }
    Ok((target, items))
}

pub fn toggle_server_mod(content_dir: &Path, file_name: &str) -> CoreResult<PathBuf> {
    let file_path = validate_mod_file_path(content_dir, file_name)?;
    LocalModScanner::toggle_enabled(&file_path)
}

pub fn delete_server_mod(content_dir: &Path, file_name: &str) -> CoreResult<()> {
    let is_en = crate::i18n::is_english_active();
    let file_path = validate_mod_file_path(content_dir, file_name)?;
    if !file_path.is_file() {
        return Err(CoreError::validation(if is_en {
            format!("Mod file not found: {file_name}")
        } else {
            format!("找不到模組檔案：{file_name}")
        }));
    }
    SafeFileSystem::remove_file_checked(&file_path).map_err(|e| {
        CoreError::io(if is_en {
            format!("Failed to delete mod file {file_name}: {e}")
        } else {
            format!("刪除模組檔案失敗 {file_name}：{e}")
        })
    })
}

pub fn export_server_mods_to_file(
    servers_root: &Path,
    server_name: &str,
    format_index: i32,
    output_file: &Path,
) -> CoreResult<PathBuf> {
    let (target, items) = scan_server_mods(servers_root, server_name, "")?;
    let format = ModListExportFormat::from_index(format_index)?;
    ModListExporter::export_with_loader_for_language(
        &items,
        format,
        output_file,
        target.loader_kind,
        crate::i18n::is_english_active(),
    )?;
    Ok(output_file.to_path_buf())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueItemStatus {
    Pending,
    Completed,
    Failed,
}

impl QueueItemStatus {
    pub const fn status_code(self) -> i32 {
        match self {
            Self::Pending => 0,
            Self::Completed => 1,
            Self::Failed => 2,
        }
    }

    pub fn status_label(self) -> &'static str {
        match self {
            Self::Pending => crate::i18n::tr_active("待安裝", "Pending"),
            Self::Completed => crate::i18n::tr_active("已完成", "Completed"),
            Self::Failed => crate::i18n::tr_active("失敗", "Failed"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModQueueItem {
    pub id: u64,
    pub project_id: String,
    pub version_id: String,
    pub display_name: String,
    pub source_path: String,
    pub status: QueueItemStatus,
    pub detail: String,
}

#[derive(Debug, Clone, Default)]
pub struct QueueCompatibilityReport {
    pub missing_required: Vec<(String, String)>,
    pub conflicts: Vec<String>,
    pub checked_count: usize,
}

pub type QueueItemOutcome = (u64, QueueItemStatus, String);

#[derive(Debug, Clone, Default)]
pub struct ModInstallQueue {
    next_id: u64,
    items: Vec<ModQueueItem>,
}

impl ModInstallQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn items(&self) -> &[ModQueueItem] {
        &self.items
    }

    pub fn enqueue_local_jar(&mut self, jar_path: &Path) -> CoreResult<u64> {
        let is_en = crate::i18n::is_english_active();
        if !jar_path.is_file() {
            return Err(CoreError::validation(if is_en {
                format!("JAR file not found: {}", jar_path.display())
            } else {
                format!("找不到指定的 JAR 檔案：{}", jar_path.display())
            }));
        }
        let Some(file_name) = jar_path.file_name().and_then(|s| s.to_str()) else {
            return Err(CoreError::validation(crate::i18n::tr_active(
                "檔案名稱無效",
                "Invalid file name",
            )));
        };
        if !file_name.to_ascii_lowercase().ends_with(".jar") {
            return Err(CoreError::validation(crate::i18n::tr_active(
                "只支援加入 .jar 模組或外掛檔案",
                "Only .jar mod or plugin files are supported",
            )));
        }

        let source_str = jar_path.to_string_lossy().into_owned();
        if let Some(existing) = self.items.iter().find(|item| {
            item.status == QueueItemStatus::Pending
                && item.source_path.eq_ignore_ascii_case(&source_str)
        }) {
            return Ok(existing.id);
        }

        self.next_id += 1;
        let id = self.next_id;
        self.items.push(ModQueueItem {
            id,
            project_id: String::new(),
            version_id: String::new(),
            display_name: file_name.to_owned(),
            source_path: source_str,
            status: QueueItemStatus::Pending,
            detail: crate::i18n::tr_active(
                "本機 JAR 檔案，等待複製安裝",
                "Local JAR file, waiting to be copied",
            )
            .to_owned(),
        });
        Ok(id)
    }

    pub fn enqueue_modrinth_project(
        &mut self,
        project_id: &str,
        version_id: &str,
        display_name: &str,
    ) -> CoreResult<(u64, bool)> {
        let is_en = crate::i18n::is_english_active();
        let pid = project_id.trim();
        if pid.is_empty() {
            return Err(CoreError::validation(crate::i18n::tr_active(
                "無效的 Modrinth 專案 ID",
                "Invalid Modrinth project ID",
            )));
        }
        let vid = version_id.trim();
        let label = if display_name.trim().is_empty() {
            pid
        } else {
            display_name.trim()
        };
        let detail = if vid.is_empty() {
            crate::i18n::tr_active(
                "Modrinth 線上專案（自動選取最新相容版）",
                "Modrinth project (auto-select latest compatible)",
            )
            .to_owned()
        } else if is_en {
            format!("Modrinth version ({vid})")
        } else {
            format!("Modrinth 指定版本（{vid}）")
        };
        if let Some(existing) = self.items.iter_mut().find(|item| {
            item.status == QueueItemStatus::Pending && item.project_id.eq_ignore_ascii_case(pid)
        }) {
            let replaced = existing.version_id != vid;
            existing.version_id = vid.to_owned();
            existing.display_name = label.to_owned();
            existing.detail = detail;
            return Ok((existing.id, replaced));
        }
        self.next_id += 1;
        let id = self.next_id;
        self.items.push(ModQueueItem {
            id,
            project_id: pid.to_owned(),
            version_id: vid.to_owned(),
            display_name: label.to_owned(),
            source_path: String::new(),
            status: QueueItemStatus::Pending,
            detail,
        });
        Ok((id, false))
    }

    pub fn snapshot_full_pending_items(&self) -> Vec<ModQueueItem> {
        self.items
            .iter()
            .filter(|i| i.status == QueueItemStatus::Pending)
            .cloned()
            .collect()
    }

    pub fn apply_item_outcomes(&mut self, outcomes: &[QueueItemOutcome]) {
        for (id, status, detail) in outcomes {
            if let Some(item) = self.items.iter_mut().find(|i| i.id == *id) {
                item.status = *status;
                item.detail = detail.clone();
            }
        }
    }

    pub fn process_pending_snapshot(
        pending: &[(u64, String)],
        content_dir: &Path,
    ) -> CoreResult<(usize, Vec<QueueItemOutcome>)> {
        let stable_dir = SafeFileSystem::resolve_stable_directory(content_dir, true)?;
        let mut installed = 0usize;
        let is_en = crate::i18n::is_english_active();
        let mut outcomes = Vec::with_capacity(pending.len());
        for (id, source_path) in pending {
            if source_path.trim().is_empty() {
                outcomes.push((
                    *id,
                    QueueItemStatus::Failed,
                    crate::i18n::tr_active(
                        "尚未提供來源 JAR 檔案路徑",
                        "Source JAR path not provided",
                    )
                    .to_owned(),
                ));
                continue;
            }
            let src = PathBuf::from(source_path);
            let Some(file_name) = src.file_name().and_then(|s| s.to_str()) else {
                outcomes.push((
                    *id,
                    QueueItemStatus::Failed,
                    crate::i18n::tr_active("來源檔名無效", "Invalid source file name").to_owned(),
                ));
                continue;
            };
            if !src.is_file() {
                outcomes.push((
                    *id,
                    QueueItemStatus::Failed,
                    crate::i18n::tr_active("來源檔案不存在", "Source file does not exist")
                        .to_owned(),
                ));
                continue;
            }
            let safe_file_name = match SafeFileSystem::sanitize_single_file_name(file_name) {
                Ok(n) => n,
                Err(_) => {
                    outcomes.push((
                        *id,
                        QueueItemStatus::Failed,
                        crate::i18n::tr_active("來源檔名無效", "Invalid source file name")
                            .to_owned(),
                    ));
                    continue;
                }
            };
            if msm_win32::is_reparse_point(&src).unwrap_or(true) {
                outcomes.push((
                    *id,
                    QueueItemStatus::Failed,
                    crate::i18n::tr_active(
                        "拒絕複製符號連結或特殊檔案",
                        "Refused to copy symbolic link or special file",
                    )
                    .to_owned(),
                ));
                continue;
            }
            let dst = stable_dir.join(&safe_file_name);
            if dst.exists() {
                outcomes.push((
                    *id,
                    QueueItemStatus::Failed,
                    if is_en {
                        format!("Target file already exists: {safe_file_name}")
                    } else {
                        format!("目標已存在同名檔案：{safe_file_name}")
                    },
                ));
                continue;
            }
            match SafeFileSystem::copy_file_checked(&src, &dst) {
                Ok(_) => {
                    outcomes.push((
                        *id,
                        QueueItemStatus::Completed,
                        if is_en {
                            format!("Installed to {}", dst.display())
                        } else {
                            format!("已安裝至 {}", dst.display())
                        },
                    ));
                    installed += 1;
                }
                Err(err) => {
                    outcomes.push((
                        *id,
                        QueueItemStatus::Failed,
                        if is_en {
                            format!("Copy failed: {err}")
                        } else {
                            format!("複製失敗：{err}")
                        },
                    ));
                }
            }
        }
        Ok((installed, outcomes))
    }

    pub fn remove_item(&mut self, id: u64) {
        self.items.retain(|i| i.id != id);
    }

    pub fn clear_finished(&mut self) {
        self.items.retain(|i| i.status == QueueItemStatus::Pending);
    }
}

fn validate_mod_file_path(content_dir: &Path, file_name: &str) -> CoreResult<PathBuf> {
    let is_en = crate::i18n::is_english_active();
    let safe_name = SafeFileSystem::sanitize_single_file_name(file_name).map_err(|_| {
        CoreError::validation(crate::i18n::tr_active(
            "模組檔名無效或包含非法路徑",
            "Invalid mod file name or path",
        ))
    })?;
    let lower = safe_name.to_ascii_lowercase();
    if !lower.ends_with(".jar") && !lower.ends_with(".jar.disabled") {
        return Err(CoreError::validation(if is_en {
            format!("Unsupported mod file name: {safe_name}")
        } else {
            format!("不支援的模組檔名：{safe_name}")
        }));
    }
    Ok(content_dir.join(safe_name))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModUpdateCandidate {
    pub local_file_name: String,
    pub mod_name: String,
    pub current_version: String,
    pub latest_version: String,
    pub version_id: String,
    pub download_url: String,
    pub download_filename: String,
    pub sha512: Option<String>,
    pub file_size: u64,
    pub missing_dep_ids: Vec<String>,
    pub conflicts: Vec<String>,
    pub dep_summary: String,
    pub is_major_upgrade: bool,
    pub major_upgrade_note: String,
}

pub fn search_modrinth_paged(
    servers_root: &Path,
    server_name: &str,
    query: &str,
    sort_index: i32,
    offset: usize,
) -> CoreResult<Vec<ModrinthProjectHit>> {
    let target = resolve_mod_target(servers_root, server_name)?;
    let loader_slug = target.loader_display.to_ascii_lowercase();
    let project_type = if target.content_dir_name == "plugins" {
        "plugin"
    } else {
        "mod"
    };
    let sort_key = match sort_index {
        1 => "downloads",
        2 => "updated",
        3 => "newest",
        _ => "relevance",
    };
    let client = ModrinthClient::new()?;
    client.search_projects_paged(&msm_infra::mods::ModrinthSearchRequest {
        query,
        loader_slug: &loader_slug,
        mc_version: &target.mc_version,
        project_type,
        sort_index: sort_key,
        offset,
        limit: 20,
    })
}

pub fn install_modrinth_version_with_progress<F>(
    servers_root: &Path,
    server_name: &str,
    project_id: &str,
    version_id: &str,
    release_channel: &str,
    on_progress: F,
) -> CoreResult<(PathBuf, usize, Vec<String>)>
where
    F: Fn(usize, usize, &str) + Send + Sync,
{
    let target = resolve_mod_target(servers_root, server_name)?;
    let client = ModrinthClient::new()?;
    let local_items = LocalModScanner::scan_directory(&target.content_dir).unwrap_or_default();
    let mut installed_ids =
        resolve_enabled_local_project_tokens(Some(&client), &local_items, &|| false);
    install_modrinth_version_with_context(
        &target,
        &client,
        &mut installed_ids,
        project_id,
        version_id,
        release_channel,
        &on_progress,
    )
}

fn install_modrinth_version_with_context(
    target: &ModTargetServer,
    client: &ModrinthClient,
    installed_ids: &mut std::collections::HashSet<String>,
    project_id: &str,
    version_id: &str,
    release_channel: &str,
    on_progress: &(dyn Fn(usize, usize, &str) + Send + Sync),
) -> CoreResult<(PathBuf, usize, Vec<String>)> {
    let loader_slug = target.loader_display.to_ascii_lowercase();
    let versions =
        client.get_project_versions_shared(project_id, &loader_slug, &target.mc_version)?;
    let ch = release_channel.trim();
    let chosen = if version_id.trim().is_empty() {
        if ch.is_empty() || ch.eq_ignore_ascii_case("all") {
            versions
                .iter()
                .find(|v| v.matches_release_channel("release"))
                .or_else(|| versions.first())
        } else {
            versions.iter().find(|v| v.matches_release_channel(ch))
        }
    } else {
        versions
            .iter()
            .find(|v| v.id == version_id.trim())
            .or_else(|| versions.first())
    }
    .ok_or_else(|| {
        let ch_lbl = if ch.is_empty() { "all" } else { ch };
        CoreError::http(if crate::i18n::is_english_active() {
            format!(
                "No compatible version found for {} {} (channel: {ch_lbl})",
                target.loader_display, target.mc_version
            )
        } else {
            format!(
                "找不到符合 {} {}（通道：{ch_lbl}）的相容版本",
                target.loader_display, target.mc_version
            )
        })
    })?;
    let is_en = crate::i18n::is_english_active();
    let file = chosen
        .files
        .iter()
        .find(|f| f.primary)
        .or_else(|| chosen.files.first())
        .ok_or_else(|| {
            CoreError::http(crate::i18n::tr_active(
                "此版本沒有可下載的檔案",
                "No downloadable files available for this version",
            ))
        })?;
    let main_prog = if is_en {
        format!("Downloading main file: {}", file.filename)
    } else {
        format!("正在下載主檔：{}", file.filename)
    };
    on_progress(0, 1, &main_prog);
    let installed_path = client.download_version_file(file, &target.content_dir)?;
    installed_ids.insert(project_id.trim().to_ascii_lowercase());
    if !chosen.project_id.trim().is_empty() {
        installed_ids.insert(chosen.project_id.trim().to_ascii_lowercase());
    }

    let mut visited_deps = std::collections::HashSet::new();
    let deps = client.resolve_required_dependencies_recursive_bounded(
        &msm_infra::mods::DependencyResolutionRequest {
            root_project_id: project_id,
            root_version: chosen,
            loader_slug: &loader_slug,
            mc_version: &target.mc_version,
            max_depth: 4,
            max_nodes: 64,
        },
        &mut visited_deps,
        &|| false,
    );
    let pending_dep_files: Vec<(String, msm_infra::mods::ModrinthVersionFile)> = deps
        .into_iter()
        .filter(|(dep_id, _)| !installed_ids.contains(&dep_id.to_ascii_lowercase()))
        .filter_map(|(dep_id, dep_ver)| {
            dep_ver
                .files
                .iter()
                .find(|f| f.primary)
                .or_else(|| dep_ver.files.first())
                .cloned()
                .map(|f| (dep_id, f))
        })
        .collect();
    let total_files = 1 + pending_dep_files.len();
    let dl_one = if is_en {
        format!("Downloaded 1 / {total_files}")
    } else {
        format!("已下載 1 / {total_files}")
    };
    on_progress(1, total_files, &dl_one);
    let dep_installed = std::sync::atomic::AtomicUsize::new(0);
    let dep_done_gate: std::sync::Mutex<usize> = std::sync::Mutex::new(1);
    let installed_dep_ids: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let failed_deps: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    if !pending_dep_files.is_empty() {
        let next_idx = std::sync::atomic::AtomicUsize::new(0);
        let workers = pending_dep_files.len().min(4);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        let i = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= pending_dep_files.len() {
                            break;
                        }
                        let (dep_id, dep_file) = &pending_dep_files[i];
                        match client.download_version_file(dep_file, &target.content_dir) {
                            Ok(_) => {
                                dep_installed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                if let Ok(mut guard) = installed_dep_ids.lock() {
                                    guard.push(dep_id.to_ascii_lowercase());
                                }
                            }
                            Err(err) => {
                                msm_infra::AppLogger::warn_with_detail(
                                    "modrinth_deps",
                                    format!("Failed to install required dependency {dep_id}"),
                                    &err,
                                );
                                if let Ok(mut guard) = failed_deps.lock() {
                                    if is_en {
                                        guard.push(format!("{dep_id} ({err})"));
                                    } else {
                                        guard.push(format!("{dep_id}（{err}）"));
                                    }
                                }
                            }
                        }
                        if let Ok(mut done_guard) = dep_done_gate.lock() {
                            *done_guard += 1;
                            let done = *done_guard;
                            let dl_msg = if is_en {
                                format!("Downloaded {done} / {total_files}")
                            } else {
                                format!("已下載 {done} / {total_files}")
                            };
                            on_progress(done, total_files, &dl_msg);
                        }
                    }
                });
            }
        });
    }
    for dep_lower in installed_dep_ids.into_inner().unwrap_or_default() {
        installed_ids.insert(dep_lower);
    }
    Ok((
        installed_path,
        dep_installed.into_inner(),
        failed_deps.into_inner().unwrap_or_default(),
    ))
}

#[derive(Debug, Clone, Default)]
pub struct ModUpdateCheckOutcome {
    pub updates: Vec<ModUpdateCandidate>,
    pub checked_count: usize,
    pub matched_modrinth_count: usize,
    pub compatibility_warnings: Vec<String>,
}

pub fn check_modrinth_updates_for_selection(
    servers_root: &Path,
    server_name: &str,
    selected_file_names: &[String],
    release_channel: &str,
) -> CoreResult<ModUpdateCheckOutcome> {
    let target = resolve_mod_target(servers_root, server_name)?;
    let all_items = LocalModScanner::scan_directory(&target.content_dir)?;
    if all_items.is_empty() {
        return Ok(ModUpdateCheckOutcome::default());
    }

    let selected_set: std::collections::HashSet<String> = selected_file_names
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if selected_set.is_empty() {
        return Err(CoreError::validation(crate::i18n::tr_active(
            "請先勾選至少一個要檢查更新的模組",
            "Select at least one mod to check for updates",
        )));
    }

    let InstalledModHashSnapshot {
        mut all_installed_tokens,
        all_hashes,
        hash_to_mod,
        selected_hash_set,
    } = collect_installed_tokens_and_hashes(&target.content_dir, &all_items, &selected_set);
    if selected_hash_set.is_empty() {
        return Err(CoreError::validation(crate::i18n::tr_active(
            "找不到已勾選的本機模組檔案",
            "Selected local mod files were not found",
        )));
    }

    let loader_slug = target.loader_display.to_ascii_lowercase();
    let client = ModrinthClient::new()?;
    let all_resolved =
        client.check_updates_by_sha512(&all_hashes, &loader_slug, &target.mc_version)?;
    enrich_installed_tokens_from_modrinth(
        &client,
        &all_items,
        &all_hashes,
        &hash_to_mod,
        &all_resolved,
        &mut all_installed_tokens,
    );

    let raw_updates_map: std::collections::HashMap<String, ModrinthVersionInfo> = all_resolved
        .into_iter()
        .filter(|(h, _)| selected_hash_set.contains(h))
        .collect();
    let matched_modrinth_count = raw_updates_map.len();
    let ch = release_channel.trim();
    let enforce_channel =
        !ch.is_empty() && !ch.eq_ignore_ascii_case("all") && !ch.eq_ignore_ascii_case("alpha");
    let updates_map: std::collections::HashMap<String, ModrinthVersionInfo> = if enforce_channel {
        let mut filtered = std::collections::HashMap::with_capacity(raw_updates_map.len());
        for (old_hash, latest_ver) in raw_updates_map {
            if latest_ver.matches_release_channel(ch) {
                filtered.insert(old_hash, latest_ver);
            } else if !latest_ver.project_id.trim().is_empty()
                && let Ok(vers) = client.get_project_versions_shared(
                    &latest_ver.project_id,
                    &loader_slug,
                    &target.mc_version,
                )
                && let Some(current_pos) = vers.iter().position(|v| {
                    v.files.iter().any(|f| {
                        f.sha512
                            .as_deref()
                            .is_some_and(|h| h.eq_ignore_ascii_case(&old_hash))
                    })
                })
                // Only inspect versions newer than current_pos to prevent recommending downgrades.
                && let Some(best) = vers[..current_pos]
                    .iter()
                    .find(|v| v.matches_release_channel(ch))
            {
                filtered.insert(old_hash, best.clone());
            }
        }
        filtered
    } else {
        raw_updates_map
    };

    let RawUpdateCandidatesResult {
        raw_dep_entries,
        all_title_ids,
    } = build_raw_update_candidates(
        &client,
        &all_items,
        &hash_to_mod,
        updates_map,
        &all_installed_tokens,
        &loader_slug,
        &target.mc_version,
    );
    let (mut candidates, compatibility_warnings) =
        finalize_update_candidates(&client, raw_dep_entries, &all_title_ids);

    candidates.sort_unstable_by(|a, b| {
        a.mod_name
            .to_ascii_lowercase()
            .cmp(&b.mod_name.to_ascii_lowercase())
    });

    Ok(ModUpdateCheckOutcome {
        updates: candidates,
        checked_count: selected_hash_set.len(),
        matched_modrinth_count,
        compatibility_warnings,
    })
}

struct InstalledModHashSnapshot {
    all_installed_tokens: std::collections::HashSet<String>,
    all_hashes: Vec<String>,
    hash_to_mod: std::collections::HashMap<String, usize>,
    selected_hash_set: std::collections::HashSet<String>,
}

fn collect_installed_tokens_and_hashes(
    content_dir: &Path,
    all_items: &[InstalledModInfo],
    selected_set: &std::collections::HashSet<String>,
) -> InstalledModHashSnapshot {
    let mut all_installed_tokens: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    let mut hash_to_mod: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut selected_hash_set: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut all_hashes: Vec<String> = Vec::with_capacity(all_items.len());
    let mut mod_cache = match ModIndexPersistence::open(content_dir) {
        Ok(cache) => Some(cache),
        Err(err) => {
            AppLogger::warn(
                "mods",
                format!(
                    "Failed to open mod index cache ({}): {err}",
                    content_dir.display()
                ),
            );
            None
        }
    };
    let mut cache_dirty = false;

    let mut uncached_indices: Vec<(usize, u64, i64)> = Vec::new();
    let mut resolved_hashes: Vec<(usize, String)> = Vec::with_capacity(all_items.len());
    for (i, item) in all_items.iter().enumerate() {
        if item.enabled {
            all_installed_tokens.insert(item.id.to_ascii_lowercase());
            all_installed_tokens.insert(item.name.to_ascii_lowercase());
            for emb in &item.embedded_ids {
                all_installed_tokens.insert(emb.to_ascii_lowercase());
            }
        }
        let Ok(meta) = fs::metadata(&item.path) else {
            continue;
        };
        let size = meta.len();
        let mtime_ticks = meta
            .modified()
            .ok()
            .map(msm_infra::java::detector::system_time_to_dotnet_ticks)
            .unwrap_or(0);
        if let Some(hit) = mod_cache
            .as_ref()
            .and_then(|c| c.get_hash(&item.file_name, "sha512", size, mtime_ticks))
            .filter(|h| !h.is_empty())
        {
            resolved_hashes.push((i, hit.to_owned()));
        } else {
            uncached_indices.push((i, size, mtime_ticks));
        }
    }
    if !uncached_indices.is_empty() {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(1, 4)
            .min(uncached_indices.len());
        let next_idx = std::sync::atomic::AtomicUsize::new(0);
        let computed_buf: std::sync::Mutex<Vec<(usize, u64, i64, String)>> =
            std::sync::Mutex::new(Vec::with_capacity(uncached_indices.len()));
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        let pos = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if pos >= uncached_indices.len() {
                            break;
                        }
                        let (i, size, mtime_ticks) = uncached_indices[pos];
                        let item = &all_items[i];
                        match compute_file_sha512_cached(&item.path, &item.file_name, None) {
                            Ok((hash, _)) => {
                                if let Ok(mut out) = computed_buf.lock() {
                                    out.push((i, size, mtime_ticks, hash));
                                }
                            }
                            Err(err) => AppLogger::warn_with_detail(
                                "mods",
                                format!("Failed to compute mod hash: {}", item.file_name),
                                &err,
                            ),
                        }
                    }
                });
            }
        });
        for (i, size, mtime_ticks, hash) in computed_buf.into_inner().unwrap_or_default() {
            if let Some(ref mut cache) = mod_cache {
                cache.put_hash(&all_items[i].file_name, "sha512", &hash, size, mtime_ticks);
                cache_dirty = true;
            }
            resolved_hashes.push((i, hash));
        }
    }
    for (i, hash) in resolved_hashes {
        let item = &all_items[i];
        let lower = hash.to_ascii_lowercase();
        all_hashes.push(lower.clone());
        if selected_set.contains(&item.file_name.to_ascii_lowercase()) {
            selected_hash_set.insert(lower.clone());
        }
        hash_to_mod.insert(lower, i);
    }
    if cache_dirty
        && let Some(ref cache) = mod_cache
        && let Err(err) = cache.save()
    {
        AppLogger::warn("mods", format!("Failed to save mod index cache: {err}"));
    }
    InstalledModHashSnapshot {
        all_installed_tokens,
        all_hashes,
        hash_to_mod,
        selected_hash_set,
    }
}

fn enrich_installed_tokens_from_modrinth(
    client: &ModrinthClient,
    all_items: &[InstalledModInfo],
    all_hashes: &[String],
    hash_to_mod: &std::collections::HashMap<String, usize>,
    all_resolved: &std::collections::HashMap<String, ModrinthVersionInfo>,
    all_installed_tokens: &mut std::collections::HashSet<String>,
) {
    for (hash, ver) in all_resolved {
        let is_enabled = hash_to_mod
            .get(hash)
            .and_then(|&idx| all_items.get(idx))
            .is_some_and(|m| m.enabled);
        if is_enabled && !ver.project_id.trim().is_empty() {
            all_installed_tokens.insert(ver.project_id.to_ascii_lowercase());
        }
    }
    let missing_enabled_hashes: Vec<String> = all_hashes
        .iter()
        .filter(|h| {
            !all_resolved.contains_key(*h)
                && hash_to_mod
                    .get(*h)
                    .and_then(|&idx| all_items.get(idx))
                    .is_some_and(|m| m.enabled)
        })
        .cloned()
        .collect();
    if !missing_enabled_hashes.is_empty() {
        match client.lookup_versions_by_sha512(&missing_enabled_hashes) {
            Ok(extra_resolved) => {
                for ver in extra_resolved.into_values() {
                    if !ver.project_id.trim().is_empty() {
                        all_installed_tokens.insert(ver.project_id.to_ascii_lowercase());
                    }
                }
            }
            Err(err) => {
                AppLogger::warn_with_detail(
                    "mods",
                    "Failed to look up SHA-512 for enabled local mods",
                    &err,
                );
            }
        }
    }
}

struct RawUpdateCandidateEntry {
    candidate: ModUpdateCandidate,
    req_ids: Vec<String>,
    conflict_ids: Vec<String>,
}

struct RawUpdateCandidatesResult {
    raw_dep_entries: Vec<RawUpdateCandidateEntry>,
    all_title_ids: Vec<String>,
}

fn build_raw_update_candidates(
    client: &ModrinthClient,
    all_items: &[InstalledModInfo],
    hash_to_mod: &std::collections::HashMap<String, usize>,
    updates_map: std::collections::HashMap<String, ModrinthVersionInfo>,
    all_installed_tokens: &std::collections::HashSet<String>,
    loader_slug: &str,
    mc_version: &str,
) -> RawUpdateCandidatesResult {
    let mut raw_dep_entries: Vec<RawUpdateCandidateEntry> = Vec::new();
    let mut all_title_ids: Vec<String> = Vec::new();

    let installed_list: Vec<String> = all_installed_tokens.iter().cloned().collect();
    let mut shared_visited: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (old_hash, latest_ver) in updates_map {
        let Some(&local_idx) = hash_to_mod.get(&old_hash) else {
            continue;
        };
        let local = &all_items[local_idx];
        let Some(file) = latest_ver
            .files
            .iter()
            .find(|f| f.primary)
            .or_else(|| latest_ver.files.first())
        else {
            continue;
        };
        let same_hash = file
            .sha512
            .as_deref()
            .is_some_and(|h| h.eq_ignore_ascii_case(&old_hash));
        let same_ver_and_name = !latest_ver.version_number.trim().is_empty()
            && latest_ver
                .version_number
                .trim()
                .eq_ignore_ascii_case(local.version.trim())
            && file
                .filename
                .eq_ignore_ascii_case(local.file_name.trim_end_matches(".disabled"));
        if same_hash || same_ver_and_name {
            continue;
        }

        let dep_plan =
            msm_infra::mods::ModDependencyPlanner::plan(&installed_list, &latest_ver.dependencies);
        let mut req_ids = dep_plan.required_to_install.clone();
        let mut req_seen: std::collections::HashSet<String> =
            req_ids.iter().map(|id| id.to_ascii_lowercase()).collect();
        let mut conflict_ids = dep_plan.conflicts;
        let mut conflict_seen: std::collections::HashSet<String> = conflict_ids
            .iter()
            .map(|id| id.to_ascii_lowercase())
            .collect();
        if !req_ids.is_empty() {
            let transitive = client.resolve_required_dependencies_recursive_bounded(
                &msm_infra::mods::DependencyResolutionRequest {
                    root_project_id: &latest_ver.project_id,
                    root_version: &latest_ver,
                    loader_slug,
                    mc_version,
                    max_depth: 3,
                    max_nodes: 64,
                },
                &mut shared_visited,
                &|| false,
            );
            for (dep_pid, dep_ver) in transitive {
                let key = dep_pid.to_ascii_lowercase();
                if !all_installed_tokens.contains(&key) && req_seen.insert(key) {
                    req_ids.push(dep_pid);
                }
                for sub_dep in &dep_ver.dependencies {
                    if sub_dep.dependency_type == msm_infra::mods::DependencyKind::Incompatible {
                        let skey = sub_dep.project_id.to_ascii_lowercase();
                        if all_installed_tokens.contains(&skey) && conflict_seen.insert(skey) {
                            conflict_ids.push(sub_dep.project_id.clone());
                        }
                    }
                }
            }
        }
        all_title_ids.extend(req_ids.iter().cloned());
        all_title_ids.extend(conflict_ids.iter().cloned());

        let is_major_upgrade =
            msm_infra::mods::detect_major_version_jump(&local.version, &latest_ver.version_number);
        let major_upgrade_note = if is_major_upgrade {
            crate::i18n::tr_active(
                "⚠ 跨主版本升級（建議先備份存檔）",
                "⚠ Major version upgrade (world backup recommended)",
            )
            .to_owned()
        } else {
            String::new()
        };

        raw_dep_entries.push(RawUpdateCandidateEntry {
            candidate: ModUpdateCandidate {
                local_file_name: local.file_name.clone(),
                mod_name: local.name.clone(),
                current_version: local.version.clone(),
                latest_version: latest_ver.version_number.clone(),
                version_id: latest_ver.id.clone(),
                download_url: file.url.clone(),
                download_filename: file.filename.clone(),
                sha512: file.sha512.clone(),
                file_size: file.size,
                missing_dep_ids: req_ids.clone(),
                conflicts: Vec::new(),
                dep_summary: String::new(),
                is_major_upgrade,
                major_upgrade_note,
            },
            req_ids,
            conflict_ids,
        });
    }

    RawUpdateCandidatesResult {
        raw_dep_entries,
        all_title_ids,
    }
}

fn finalize_update_candidates(
    client: &ModrinthClient,
    raw_dep_entries: Vec<RawUpdateCandidateEntry>,
    all_title_ids: &[String],
) -> (Vec<ModUpdateCandidate>, Vec<String>) {
    let titles = client.resolve_project_titles(all_title_ids);
    let resolve_name = |id: &str| resolve_project_title(&titles, id);
    let mut candidates = Vec::new();
    let mut compatibility_warnings = Vec::new();
    for RawUpdateCandidateEntry {
        candidate: mut cand,
        req_ids,
        conflict_ids,
    } in raw_dep_entries
    {
        let req_names: Vec<String> = req_ids.iter().map(|id| resolve_name(id)).collect();
        let conflict_names: Vec<String> = conflict_ids.iter().map(|id| resolve_name(id)).collect();
        let lang = crate::i18n::active_language();
        let sep = lang.list_sep();
        let mut parts = Vec::new();
        if !req_names.is_empty() {
            let joined = req_names.join(sep);
            if lang.is_english() {
                compatibility_warnings.push(format!(
                    "{} v{} requires missing dependencies: {joined}",
                    cand.mod_name, cand.latest_version
                ));
                parts.push(format!("Auto-install deps: {joined}"));
            } else {
                compatibility_warnings.push(format!(
                    "{} v{} 需要缺少的必裝相依：{joined}",
                    cand.mod_name, cand.latest_version
                ));
                parts.push(format!("將自動補裝依賴：{joined}"));
            }
        }
        if !conflict_names.is_empty() {
            let joined = conflict_names.join(sep);
            if lang.is_english() {
                compatibility_warnings.push(format!(
                    "{} v{} conflicts with installed mods: {joined}",
                    cand.mod_name, cand.latest_version
                ));
                parts.push(format!("⚠ Conflict: {joined}"));
            } else {
                compatibility_warnings.push(format!(
                    "{} v{} 與現有本地模組不相容：{joined}",
                    cand.mod_name, cand.latest_version
                ));
                parts.push(format!("⚠ 衝突：{joined}"));
            }
        }
        if cand.is_major_upgrade && !cand.major_upgrade_note.is_empty() {
            if lang.is_english() {
                compatibility_warnings.push(format!(
                    "{} ({} -> {}): {}",
                    cand.mod_name,
                    cand.current_version,
                    cand.latest_version,
                    cand.major_upgrade_note
                ));
            } else {
                compatibility_warnings.push(format!(
                    "{}（{} → {}）：{}",
                    cand.mod_name,
                    cand.current_version,
                    cand.latest_version,
                    cand.major_upgrade_note
                ));
            }
            parts.push(cand.major_upgrade_note.clone());
        }
        cand.conflicts = conflict_names;
        cand.dep_summary = parts.join(if lang.is_english() { " | " } else { " ｜ " });
        candidates.push(cand);
    }
    (candidates, compatibility_warnings)
}

#[derive(Debug, Clone)]
pub struct ModrinthVersionWithDeps {
    pub version: ModrinthVersionInfo,
    pub dependency_summary: String,
    pub has_conflict: bool,
}

pub fn list_modrinth_project_versions_with_deps(
    servers_root: &Path,
    server_name: &str,
    project_id: &str,
    release_channel: &str,
) -> CoreResult<Vec<ModrinthVersionWithDeps>> {
    let target = resolve_mod_target(servers_root, server_name)?;
    let loader_slug = target.loader_display.to_ascii_lowercase();
    let client = ModrinthClient::new()?;
    let mut versions =
        client.get_project_versions_shared(project_id, &loader_slug, &target.mc_version)?;
    if versions.is_empty() {
        for &fallback_loader in msm_infra::mods::effective_loaders_for_query(&loader_slug)
            .iter()
            .skip(1)
        {
            versions = client.get_project_versions_shared(
                project_id,
                fallback_loader,
                &target.mc_version,
            )?;
            if !versions.is_empty() {
                break;
            }
        }
    }
    let ch = release_channel.trim();
    let versions: Vec<msm_infra::mods::ModrinthVersionInfo> =
        if !ch.is_empty() && !ch.eq_ignore_ascii_case("all") {
            versions
                .iter()
                .filter(|v| v.matches_release_channel(ch))
                .cloned()
                .collect()
        } else {
            versions.iter().cloned().collect()
        };
    let client = Some(client);
    let local_items = match LocalModScanner::scan_directory(&target.content_dir) {
        Ok(items) => items,
        Err(err) => {
            AppLogger::warn_with_detail(
                "mods",
                "Failed to scan local mods directory for dependency check",
                &err,
            );
            Vec::new()
        }
    };
    let installed_ids: Vec<String> =
        resolve_enabled_local_project_tokens(client.as_ref(), &local_items, &|| false)
            .into_iter()
            .collect();
    let mut dep_ids_to_resolve = Vec::new();
    let plans: Vec<_> = versions
        .iter()
        .map(|ver| {
            let plan =
                msm_infra::mods::ModDependencyPlanner::plan(&installed_ids, &ver.dependencies);
            dep_ids_to_resolve.extend(plan.required_to_install.iter().cloned());
            dep_ids_to_resolve.extend(plan.conflicts.iter().cloned());
            plan
        })
        .collect();
    let titles = client
        .as_ref()
        .map(|c| c.resolve_project_titles(&dep_ids_to_resolve))
        .unwrap_or_default();
    let resolve_name = |id: &str| resolve_project_title(&titles, id);

    let lang = crate::i18n::active_language();
    let is_en = lang.is_english();
    let sep = lang.list_sep();
    Ok(versions
        .iter()
        .zip(plans)
        .map(|(ver, plan)| {
            let mut parts: Vec<String> = Vec::new();
            let req_total = ver
                .dependencies
                .iter()
                .filter(|d| d.dependency_type == msm_infra::mods::DependencyKind::Required)
                .count();
            if req_total == 0 {
                parts.push(lang.tr("無必裝相依", "No required dependencies").to_owned());
            } else if plan.required_to_install.is_empty() {
                parts.push(if is_en {
                    format!("{req_total} required (satisfied locally)")
                } else {
                    format!("必裝相依 {req_total} 個（本機已滿足）")
                });
            } else {
                let req_names: Vec<String> = plan
                    .required_to_install
                    .iter()
                    .map(|id| resolve_name(id))
                    .collect();
                parts.push(if is_en {
                    format!(
                        "{req_total} required ({} to auto-install: {})",
                        req_names.len(),
                        req_names.join(sep)
                    )
                } else {
                    format!(
                        "必裝相依 {req_total} 個（將自動補裝 {} 個：{}）",
                        req_names.len(),
                        req_names.join(sep)
                    )
                });
            }
            if !plan.optional_suggestions.is_empty() {
                parts.push(if is_en {
                    format!("{} optional", plan.optional_suggestions.len())
                } else {
                    format!("建議選裝 {} 個", plan.optional_suggestions.len())
                });
            }
            let has_conflict = !plan.conflicts.is_empty();
            if has_conflict {
                let conflict_names: Vec<String> =
                    plan.conflicts.iter().map(|id| resolve_name(id)).collect();
                parts.push(if is_en {
                    format!("⚠ Conflicts with local: {}", conflict_names.join(sep))
                } else {
                    format!("⚠ 與本機模組衝突：{}", conflict_names.join(sep))
                });
            }
            ModrinthVersionWithDeps {
                version: ver.clone(),
                dependency_summary: parts.join(if is_en { " | " } else { " ｜ " }),
                has_conflict,
            }
        })
        .collect())
}

pub fn resolved_update_target_filename(local_file_name: &str, download_filename: &str) -> String {
    let keep_disabled = local_file_name.to_ascii_lowercase().ends_with(".disabled");
    if keep_disabled
        && !download_filename
            .to_ascii_lowercase()
            .ends_with(".disabled")
    {
        format!("{download_filename}.disabled")
    } else {
        download_filename.to_owned()
    }
}

fn apply_modrinth_update_with_context(
    target: &ModTargetServer,
    client: &ModrinthClient,
    candidate: &ModUpdateCandidate,
) -> CoreResult<PathBuf> {
    let target_filename =
        resolved_update_target_filename(&candidate.local_file_name, &candidate.download_filename);
    let file = msm_infra::mods::ModrinthVersionFile {
        filename: candidate.download_filename.clone(),
        url: candidate.download_url.clone(),
        sha512: candidate.sha512.clone(),
        size: candidate.file_size,
        primary: true,
    };
    let downloaded_path = client.download_version_file(&file, &target.content_dir)?;
    let new_path = if target_filename != candidate.download_filename {
        let disabled_path = target.content_dir.join(&target_filename);
        if let Err(err) = SafeFileSystem::rename_file_checked(&downloaded_path, &disabled_path) {
            AppLogger::warn(
                "mods",
                format!(
                    "Failed to rename updated file to preserve disabled state ({} -> {}): {err}",
                    downloaded_path.display(),
                    disabled_path.display()
                ),
            );
            if let Err(rm_err) = SafeFileSystem::remove_file_checked(&downloaded_path) {
                AppLogger::warn(
                    "mods",
                    format!(
                        "Failed to roll back downloaded update file ({}): {rm_err}",
                        downloaded_path.display()
                    ),
                );
            }
            let msg = if crate::i18n::is_english_active() {
                format!(
                    "Failed to preserve disabled state after update; aborted to avoid silently re-enabling: {err}"
                )
            } else {
                format!("更新保留停用狀態改名失敗，已中止以避免靜默重新啟用：{err}")
            };
            return Err(CoreError::io(msg));
        }
        disabled_path
    } else {
        downloaded_path
    };
    if !candidate
        .local_file_name
        .eq_ignore_ascii_case(&target_filename)
    {
        let old_path = target.content_dir.join(&candidate.local_file_name);
        if old_path.is_file()
            && let Err(err) = SafeFileSystem::remove_file_checked(&old_path)
        {
            AppLogger::warn(
                "mods",
                format!(
                    "Failed to remove old mod file after update ({}): {err}",
                    old_path.display()
                ),
            );
            let msg = if crate::i18n::is_english_active() {
                format!(
                    "The new version was saved, but old file {} could not be removed. Stop the server and delete it manually to avoid duplicate versions: {err}",
                    candidate.local_file_name
                )
            } else {
                format!(
                    "新版本已寫入但舊檔案 {} 無法移除，請關閉伺服器後手動刪除避免雙版本衝突：{err}",
                    candidate.local_file_name
                )
            };
            return Err(CoreError::io(msg));
        }
    }
    Ok(new_path)
}

pub fn batch_set_mods_enabled(
    content_dir: &Path,
    enable: bool,
) -> CoreResult<(usize, Vec<(String, String)>)> {
    let items = LocalModScanner::scan_directory(content_dir)?;
    let mut changed = 0usize;
    let mut failed = Vec::new();
    for item in items {
        if item.enabled != enable {
            match LocalModScanner::toggle_enabled(&item.path) {
                Ok(_) => changed += 1,
                Err(err) => {
                    AppLogger::warn_with_detail(
                        "mods",
                        format!("Batch mod toggle failed: {}", item.file_name),
                        &err,
                    );
                    failed.push((item.file_name, err.to_string()));
                }
            }
        }
    }
    Ok((changed, failed))
}

type LocalJarHashCacheKey = (String, u64, u128);

static LOCAL_JAR_SHA512_CACHE: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<LocalJarHashCacheKey, String>>,
> = std::sync::OnceLock::new();

fn cached_local_jar_sha512(path: &Path) -> CoreResult<String> {
    let meta = fs::metadata(path).map_err(|e| {
        CoreError::io(format!(
            "Failed to read local JAR metadata ({}): {e}",
            path.display()
        ))
    })?;
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let key: LocalJarHashCacheKey = (
        path.to_string_lossy().to_ascii_lowercase(),
        meta.len(),
        mtime_nanos,
    );
    let cache = LOCAL_JAR_SHA512_CACHE
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(hit) = guard.get(&key)
    {
        return Ok(hit.clone());
    }
    let hash = msm_infra::mods::compute_file_sha512(path)?;
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 512
            && let Some(evict_key) = guard.keys().next().cloned()
        {
            guard.remove(&evict_key);
        }
        guard.insert(key, hash.clone());
    }
    Ok(hash)
}

#[derive(Debug, Clone, Default)]
pub struct BatchModUpdateOutcome {
    pub updated_files: Vec<String>,
    pub failed_items: Vec<(String, String)>,
    pub installed_deps: usize,
    pub failed_deps: Vec<(String, String)>,
}

pub fn apply_modrinth_updates_batch_with_progress<F>(
    servers_root: &Path,
    server_name: &str,
    candidates: &[ModUpdateCandidate],
    on_progress: F,
) -> CoreResult<BatchModUpdateOutcome>
where
    F: Fn(usize, usize, &str) + Send + Sync,
{
    if candidates.is_empty() {
        return Ok(BatchModUpdateOutcome::default());
    }
    let target = resolve_mod_target(servers_root, server_name)?;
    let loader_slug = target.loader_display.to_ascii_lowercase();
    let total_updates = candidates.len();

    on_progress(
        0,
        total_updates,
        crate::i18n::tr_active("開始更新模組...", "Starting mod updates..."),
    );
    let shared_client = ModrinthClient::new()?;
    let ParallelModUpdateResult {
        updated_files,
        failed_items,
        dep_ids_map,
    } = execute_parallel_mod_updates(&target, &shared_client, candidates, &on_progress);

    if updated_files.is_empty() && !failed_items.is_empty() {
        let msg = if crate::i18n::is_english_active() {
            format!("All selected mod updates failed: {}", failed_items[0].1)
        } else {
            format!("所有勾選模組更新失敗：{}", failed_items[0].1)
        };
        return Err(CoreError::http(msg));
    }

    let local_items = LocalModScanner::scan_directory(&target.content_dir).unwrap_or_default();
    let installed_ids =
        resolve_enabled_local_project_tokens(Some(&shared_client), &local_items, &|| false);
    let pending_deps: Vec<String> = dep_ids_map
        .into_iter()
        .filter(|(lower, _)| !installed_ids.contains(lower))
        .map(|(_, orig)| orig)
        .collect();

    let (installed_deps, failed_deps) = install_pending_update_dependencies(
        &target,
        &shared_client,
        &loader_slug,
        &pending_deps,
        total_updates,
        &on_progress,
    );

    Ok(BatchModUpdateOutcome {
        updated_files,
        failed_items,
        installed_deps,
        failed_deps,
    })
}

struct ParallelModUpdateResult {
    updated_files: Vec<String>,
    failed_items: Vec<(String, String)>,
    dep_ids_map: std::collections::HashMap<String, String>,
}

fn execute_parallel_mod_updates<F>(
    target: &ModTargetServer,
    shared_client: &ModrinthClient,
    candidates: &[ModUpdateCandidate],
    on_progress: &F,
) -> ParallelModUpdateResult
where
    F: Fn(usize, usize, &str) + Send + Sync,
{
    let total_updates = candidates.len();
    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let done_count = std::sync::atomic::AtomicUsize::new(0);
    let updated_files_mutex: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let failed_items_mutex: std::sync::Mutex<Vec<(String, String)>> =
        std::sync::Mutex::new(Vec::new());
    let dep_ids_mutex: std::sync::Mutex<std::collections::HashMap<String, String>> =
        std::sync::Mutex::new(std::collections::HashMap::new());
    let worker_count = total_updates.min(4);

    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            scope.spawn(|| {
                loop {
                    let i = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= total_updates {
                        break;
                    }
                    let cand = &candidates[i];
                    match apply_modrinth_update_with_context(target, shared_client, cand) {
                        Ok(_) => {
                            if let Ok(mut guard) = updated_files_mutex.lock() {
                                guard.push(cand.local_file_name.to_ascii_lowercase());
                            }
                            if let Ok(mut guard) = dep_ids_mutex.lock() {
                                for req_id in &cand.missing_dep_ids {
                                    guard
                                        .entry(req_id.to_ascii_lowercase())
                                        .or_insert_with(|| req_id.clone());
                                }
                            }
                        }
                        Err(err) => {
                            AppLogger::error_with_detail(
                                "mods",
                                format!("Parallel mod update failed for {}", cand.mod_name),
                                &err,
                            );
                            if let Ok(mut guard) = failed_items_mutex.lock() {
                                guard.push((cand.mod_name.clone(), err.to_string()));
                            }
                        }
                    }
                    let done = done_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                    let msg = if crate::i18n::is_english_active() {
                        format!("Downloaded updates {done} / {total_updates}")
                    } else {
                        format!("已下載更新 {done} / {total_updates}")
                    };
                    on_progress(done, total_updates, &msg);
                }
            });
        }
    });

    ParallelModUpdateResult {
        updated_files: updated_files_mutex.into_inner().unwrap_or_default(),
        failed_items: failed_items_mutex.into_inner().unwrap_or_default(),
        dep_ids_map: dep_ids_mutex.into_inner().unwrap_or_default(),
    }
}

fn install_pending_update_dependencies<F>(
    target: &ModTargetServer,
    shared_client: &ModrinthClient,
    loader_slug: &str,
    pending_deps: &[String],
    total_updates: usize,
    on_progress: &F,
) -> (usize, Vec<(String, String)>)
where
    F: Fn(usize, usize, &str) + Send + Sync,
{
    let installed_deps = std::sync::atomic::AtomicUsize::new(0);
    let failed_deps: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());
    if pending_deps.is_empty() {
        return (0, Vec::new());
    }

    let total_deps = pending_deps.len();
    let dep_done = std::sync::atomic::AtomicUsize::new(0);
    let dep_idx = std::sync::atomic::AtomicUsize::new(0);
    let dep_workers = total_deps.min(4);
    std::thread::scope(|scope| {
        for _ in 0..dep_workers {
            scope.spawn(|| {
                loop {
                    let i = dep_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= total_deps {
                        break;
                    }
                    let dep_id = &pending_deps[i];
                    match shared_client.get_project_versions_shared(
                        dep_id,
                        loader_slug,
                        &target.mc_version,
                    ) {
                        Ok(versions) => {
                            if let Some(ver) = versions.first()
                                && let Some(file) = ver
                                    .files
                                    .iter()
                                    .find(|f| f.primary)
                                    .or_else(|| ver.files.first())
                            {
                                match shared_client
                                    .download_version_file(file, &target.content_dir)
                                {
                                    Ok(_) => {
                                        installed_deps
                                            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                    }
                                    Err(err) => {
                                        AppLogger::warn_with_detail(
                                            "modrinth_deps",
                                            format!(
                                                "Failed to install required dependency {dep_id} during update"
                                            ),
                                            &err,
                                        );
                                        if let Ok(mut g) = failed_deps.lock() {
                                            g.push((dep_id.clone(), err.to_string()));
                                        }
                                    }
                                }
                            } else {
                                AppLogger::warn(
                                    "modrinth_deps",
                                    format!(
                                        "No compatible download found for required dependency {dep_id} (MC {} / {loader_slug})",
                                        target.mc_version
                                    ),
                                );
                                if let Ok(mut g) = failed_deps.lock() {
                                    g.push((
                                        dep_id.clone(),
                                        crate::i18n::tr_active(
                                            "找不到相容版本或下載檔",
                                            "No compatible version or download found",
                                        )
                                        .to_owned(),
                                    ));
                                }
                            }
                        }
                        Err(err) => {
                            AppLogger::warn_with_detail(
                                "modrinth_deps",
                                format!(
                                    "Failed to query compatible versions for required dependency {dep_id}"
                                ),
                                &err,
                            );
                            if let Ok(mut g) = failed_deps.lock() {
                                g.push((dep_id.clone(), err.to_string()));
                            }
                        }
                    }
                    let d = dep_done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                    let msg = if crate::i18n::is_english_active() {
                        format!("Installing dependencies {d} / {total_deps}")
                    } else {
                        format!("正在補裝依賴 {d} / {total_deps}")
                    };
                    on_progress(total_updates + d, total_updates + total_deps, &msg);
                }
            });
        }
    });

    (
        installed_deps.into_inner(),
        failed_deps.into_inner().unwrap_or_default(),
    )
}

pub fn resolve_enabled_local_project_tokens(
    client: Option<&ModrinthClient>,
    local_items: &[InstalledModInfo],
    should_cancel: &dyn Fn() -> bool,
) -> std::collections::HashSet<String> {
    let mut tokens: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut installed_enabled_hashes: Vec<String> = Vec::new();
    let mut index_caches: std::collections::HashMap<
        PathBuf,
        Option<(msm_infra::mods::ModIndexPersistence, bool)>,
    > = std::collections::HashMap::new();
    for m in local_items {
        if !m.enabled {
            continue;
        }
        if !m.id.trim().is_empty() {
            tokens.insert(m.id.to_ascii_lowercase());
        }
        if !m.name.trim().is_empty() {
            tokens.insert(m.name.to_ascii_lowercase());
        }
        for emb in &m.embedded_ids {
            if !emb.trim().is_empty() {
                tokens.insert(emb.to_ascii_lowercase());
            }
        }
        let hash_res = if let (Some(parent), Some(fname)) =
            (m.path.parent(), m.path.file_name().and_then(|s| s.to_str()))
            && let Ok(meta) = fs::metadata(&m.path)
        {
            let mtime_ticks = meta
                .modified()
                .ok()
                .map(msm_infra::java::detector::system_time_to_dotnet_ticks)
                .unwrap_or(0);
            let file_size = meta.len();
            let slot = index_caches.entry(parent.to_path_buf()).or_insert_with(|| {
                match msm_infra::mods::ModIndexPersistence::open(parent) {
                    Ok(c) => Some((c, false)),
                    Err(err) => {
                        AppLogger::warn_with_detail(
                            "mods",
                            format!(
                                "Failed to open mod index cache ({}); falling back to in-memory hash cache",
                                parent.display()
                            ),
                            &err,
                        );
                        None
                    }
                }
            });
            if let Some((cache, dirty)) = slot.as_mut() {
                if let Some(hit) = cache.get_hash(fname, "sha512", file_size, mtime_ticks) {
                    Ok(hit.to_owned())
                } else {
                    match msm_infra::mods::compute_file_sha512(&m.path) {
                        Ok(h) => {
                            cache.put_hash(fname, "sha512", &h, file_size, mtime_ticks);
                            *dirty = true;
                            Ok(h)
                        }
                        Err(err) => Err(err),
                    }
                }
            } else {
                cached_local_jar_sha512(&m.path)
            }
        } else {
            cached_local_jar_sha512(&m.path)
        };
        match hash_res {
            Ok(h) => installed_enabled_hashes.push(h),
            Err(err) => AppLogger::warn_with_detail(
                "mods",
                format!("Failed to hash enabled mod: {}", m.file_name),
                &err,
            ),
        }
    }
    for (dir, slot) in index_caches {
        if let Some((cache, true)) = slot
            && let Err(err) = cache.save()
        {
            AppLogger::warn_with_detail(
                "mods",
                format!("Failed to save mod hash index cache ({})", dir.display()),
                &err,
            );
        }
    }
    if let Some(c) = client
        && !installed_enabled_hashes.is_empty()
        && !should_cancel()
    {
        match c.lookup_versions_by_sha512(&installed_enabled_hashes) {
            Ok(resolved_installed) => {
                for ver in resolved_installed.into_values() {
                    if !ver.project_id.trim().is_empty() {
                        tokens.insert(ver.project_id.to_ascii_lowercase());
                    }
                }
            }
            Err(err) => {
                AppLogger::warn_with_detail(
                    "mods",
                    "Batch SHA-512 lookup for enabled local mods failed",
                    &err,
                );
            }
        }
    }
    tokens
}

pub fn analyze_queue_compatibility_cancellable(
    servers_root: &Path,
    server_name: &str,
    queue_items: &[ModQueueItem],
    should_cancel: &dyn Fn() -> bool,
) -> CoreResult<QueueCompatibilityReport> {
    if queue_items.is_empty() {
        return Ok(QueueCompatibilityReport::default());
    }
    let target = resolve_mod_target(servers_root, server_name)?;
    let loader_slug = target.loader_display.to_ascii_lowercase();
    let client = ModrinthClient::new()?;

    let local_items = LocalModScanner::scan_directory(&target.content_dir).unwrap_or_default();
    let mut known_tokens =
        resolve_enabled_local_project_tokens(Some(&client), &local_items, should_cancel);
    let Some(QueueCompatibilityDeps {
        deps_to_plan,
        online_project_ids,
    }) = collect_queue_compatibility_deps(
        &client,
        &target,
        &loader_slug,
        queue_items,
        &mut known_tokens,
        should_cancel,
    )
    else {
        return Ok(QueueCompatibilityReport::default());
    };

    Ok(build_queue_compatibility_report(
        &client,
        &known_tokens,
        deps_to_plan,
        online_project_ids,
        queue_items.len(),
    ))
}

struct QueueCompatibilityDeps {
    deps_to_plan: Vec<(String, Vec<ModDependencyRef>)>,
    online_project_ids: Vec<String>,
}

fn collect_queue_compatibility_deps(
    client: &ModrinthClient,
    target: &ModTargetServer,
    loader_slug: &str,
    queue_items: &[ModQueueItem],
    known_tokens: &mut std::collections::HashSet<String>,
    should_cancel: &dyn Fn() -> bool,
) -> Option<QueueCompatibilityDeps> {
    let mut local_hashes: Vec<String> = Vec::new();
    let mut online_to_check: Vec<&ModQueueItem> = Vec::new();
    for item in queue_items {
        if !item.project_id.trim().is_empty() {
            known_tokens.insert(item.project_id.to_ascii_lowercase());
            online_to_check.push(item);
        } else if !item.source_path.trim().is_empty()
            && let Ok(hash) = cached_local_jar_sha512(Path::new(&item.source_path))
        {
            local_hashes.push(hash);
        }
    }

    let mut deps_to_plan: Vec<(String, Vec<ModDependencyRef>)> = Vec::new();
    if !local_hashes.is_empty() {
        match client.lookup_versions_by_sha512(&local_hashes) {
            Ok(resolved) => {
                for ver in resolved.into_values() {
                    if !ver.project_id.trim().is_empty() {
                        known_tokens.insert(ver.project_id.to_ascii_lowercase());
                    }
                    deps_to_plan.push((ver.project_id, ver.dependencies));
                }
            }
            Err(err) => {
                AppLogger::warn_with_detail(
                    "mods",
                    "Batch SHA-512 lookup for queued local JARs failed",
                    &err,
                );
            }
        }
    }

    let mut shared_visited: std::collections::HashSet<String> = std::collections::HashSet::new();
    let online_project_ids: Vec<String> = online_to_check
        .iter()
        .filter(|item| !item.project_id.trim().is_empty())
        .map(|item| item.project_id.clone())
        .collect();
    for item in online_to_check {
        if should_cancel() {
            return None;
        }
        match client.get_project_versions_shared(&item.project_id, loader_slug, &target.mc_version)
        {
            Ok(versions) => {
                let picked = if item.version_id.trim().is_empty() {
                    versions.first()
                } else {
                    versions
                        .iter()
                        .find(|v| v.id == item.version_id.trim())
                        .or_else(|| versions.first())
                };
                if let Some(ver) = picked {
                    deps_to_plan.push((item.display_name.clone(), ver.dependencies.clone()));
                    let transitive = client.resolve_required_dependencies_recursive_bounded(
                        &msm_infra::mods::DependencyResolutionRequest {
                            root_project_id: &item.project_id,
                            root_version: ver,
                            loader_slug,
                            mc_version: &target.mc_version,
                            max_depth: 3,
                            max_nodes: 64,
                        },
                        &mut shared_visited,
                        should_cancel,
                    );
                    for (dep_pid, dep_ver) in transitive {
                        deps_to_plan.push((dep_pid, dep_ver.dependencies));
                    }
                }
            }
            Err(err) => {
                AppLogger::warn_with_detail(
                    "mods",
                    format!(
                        "Compatibility check failed to fetch versions for project '{}'",
                        item.project_id
                    ),
                    &err,
                );
            }
        }
    }

    Some(QueueCompatibilityDeps {
        deps_to_plan,
        online_project_ids,
    })
}

fn build_queue_compatibility_report(
    client: &ModrinthClient,
    known_tokens: &std::collections::HashSet<String>,
    deps_to_plan: Vec<(String, Vec<ModDependencyRef>)>,
    online_project_ids: Vec<String>,
    checked_count: usize,
) -> QueueCompatibilityReport {
    let mut missing_set: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut missing_orig_ids: Vec<String> = Vec::new();
    let mut conflict_entries: Vec<(String, String)> = Vec::new();
    let mut title_ids: Vec<String> = Vec::new();
    for (owner, deps) in deps_to_plan {
        for dep in deps {
            let pid_lower = dep.project_id.to_ascii_lowercase();
            match dep.dependency_type {
                msm_infra::mods::DependencyKind::Required => {
                    if !known_tokens.contains(&pid_lower) && missing_set.insert(pid_lower) {
                        title_ids.push(dep.project_id.clone());
                        missing_orig_ids.push(dep.project_id);
                    }
                }
                msm_infra::mods::DependencyKind::Incompatible
                    if known_tokens.contains(&pid_lower) =>
                {
                    title_ids.push(dep.project_id.clone());
                    conflict_entries.push((owner.clone(), dep.project_id));
                }
                _ => {}
            }
        }
    }

    let mut all_query_ids = title_ids;
    all_query_ids.extend(online_project_ids.iter().cloned());
    let titles = client.resolve_project_titles(&all_query_ids);
    let server_sides = client.resolve_project_server_sides(&online_project_ids);
    let resolve_name = |id: &str| resolve_project_title(&titles, id);
    let missing_required: Vec<(String, String)> = missing_orig_ids
        .into_iter()
        .map(|orig_id| {
            let title = resolve_name(&orig_id);
            (orig_id, title)
        })
        .collect();
    let is_en = crate::i18n::is_english_active();
    let mut conflicts: Vec<String> = conflict_entries
        .into_iter()
        .map(|(owner, target_id)| {
            let target_name = resolve_name(&target_id);
            if is_en {
                format!("{owner} conflicts with {target_name}")
            } else {
                format!("{owner} 與 {target_name} 衝突")
            }
        })
        .collect();
    let mut warned_client_only: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    for pid in online_project_ids {
        let lower = pid.to_ascii_lowercase();
        if server_sides
            .get(&lower)
            .is_some_and(|s| s.eq_ignore_ascii_case("unsupported"))
            && warned_client_only.insert(lower)
        {
            let name = resolve_name(&pid);
            conflicts.push(if is_en {
                format!(
                    "{name} is marked client-only (server_side=unsupported) and may fail to load on a server"
                )
            } else {
                format!("{name} 標記為僅限用戶端（server_side=unsupported），伺服器端可能無法載入")
            });
        }
    }

    QueueCompatibilityReport {
        missing_required,
        conflicts,
        checked_count,
    }
}

pub fn resolve_modrinth_project_url(
    servers_root: &Path,
    server_name: &str,
    file_name: &str,
    fallback_name: &str,
) -> (String, bool) {
    let encoded = msm_infra::mods::encode_query_component(fallback_name);
    let fallback_url = format!("https://modrinth.com/mods?q={encoded}");
    let Ok(target) = resolve_mod_target(servers_root, server_name) else {
        return (fallback_url, false);
    };
    let Ok(jar_path) = validate_mod_file_path(&target.content_dir, file_name) else {
        return (fallback_url, false);
    };
    let Ok(hash) = cached_local_jar_sha512(&jar_path) else {
        return (fallback_url, false);
    };
    let Ok(client) = ModrinthClient::new() else {
        return (fallback_url, false);
    };
    let Ok(map) = client.lookup_versions_by_sha512(std::slice::from_ref(&hash)) else {
        return (fallback_url, false);
    };
    let Some(ver) = map.get(&hash.to_ascii_lowercase()) else {
        return (fallback_url, false);
    };
    let pid = ver.project_id.trim();
    if pid.is_empty() {
        return (fallback_url, false);
    }
    let section = if target.loader_display.eq_ignore_ascii_case("paper") {
        "plugin"
    } else {
        "mod"
    };
    (format!("https://modrinth.com/{section}/{pid}"), true)
}

pub type ModListLookupResult = (Vec<(String, String, String)>, Vec<String>);

pub fn lookup_mod_list_matches(
    servers_root: &Path,
    server_name: &str,
    list_file: &Path,
) -> CoreResult<ModListLookupResult> {
    let queries = msm_infra::mods::parse_mod_list_file(list_file)?;
    if queries.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let target = resolve_mod_target(servers_root, server_name)?;
    let loader_slug = target.loader_display.to_ascii_lowercase();
    let client = ModrinthClient::new()?;
    let mut matched = Vec::new();
    let mut unmatched = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    let project_type = if target.loader_display.eq_ignore_ascii_case("paper") {
        "plugin"
    } else {
        "mod"
    };
    let mut iter = queries.into_iter();
    for query in iter.by_ref().take(100) {
        let req = msm_infra::mods::ModrinthSearchRequest {
            query: &query,
            loader_slug: &loader_slug,
            mc_version: &target.mc_version,
            project_type,
            limit: 3,
            offset: 0,
            sort_index: "relevance",
        };
        match client.search_projects_paged(&req) {
            Ok(hits) if !hits.is_empty() => {
                let hit = &hits[0];
                if seen_ids.insert(hit.project_id.to_ascii_lowercase()) {
                    matched.push((hit.project_id.clone(), String::new(), hit.title.clone()));
                }
            }
            Ok(_) => unmatched.push(query),
            Err(err) => {
                AppLogger::warn_with_detail(
                    "mods",
                    format!("Mod list lookup failed for {query}"),
                    &err,
                );
                unmatched.push(query);
            }
        }
    }
    unmatched.extend(iter);
    Ok((matched, unmatched))
}

pub fn process_mixed_queue_snapshot<F>(
    servers_root: &Path,
    server_name: &str,
    pending: &[ModQueueItem],
    mut on_progress: F,
) -> CoreResult<(usize, Vec<QueueItemOutcome>)>
where
    F: FnMut(usize, usize, &str),
{
    let target = resolve_mod_target(servers_root, server_name)?;
    let has_online = pending
        .iter()
        .any(|i| !i.project_id.trim().is_empty() && i.source_path.trim().is_empty());
    let shared_client = if has_online {
        Some(ModrinthClient::new()?)
    } else {
        None
    };
    let mut installed_ids = if let Some(ref client) = shared_client {
        let local_items = LocalModScanner::scan_directory(&target.content_dir).unwrap_or_default();
        resolve_enabled_local_project_tokens(Some(client), &local_items, &|| false)
    } else {
        std::collections::HashSet::new()
    };

    let total = pending.len();
    let mut succeeded = 0usize;
    let mut outcomes = Vec::with_capacity(total);
    for (idx, item) in pending.iter().enumerate() {
        on_progress(idx, total, &item.display_name);
        if !item.project_id.trim().is_empty() && item.source_path.trim().is_empty() {
            let Some(ref client) = shared_client else {
                outcomes.push((
                    item.id,
                    QueueItemStatus::Failed,
                    "Failed to initialize Modrinth client".to_owned(),
                ));
                continue;
            };
            match install_modrinth_version_with_context(
                &target,
                client,
                &mut installed_ids,
                &item.project_id,
                &item.version_id,
                "release",
                &|_, _, _| {},
            ) {
                Ok((_, dep_count, failed_deps)) => {
                    succeeded += 1;
                    let is_en = crate::i18n::is_english_active();
                    let detail = if !failed_deps.is_empty() {
                        if is_en {
                            format!(
                                "Installed main file, but {} required dependencies failed: {}",
                                failed_deps.len(),
                                failed_deps.join("; ")
                            )
                        } else {
                            format!(
                                "已安裝主檔，但 {} 個必裝相依失敗：{}",
                                failed_deps.len(),
                                failed_deps.join("；")
                            )
                        }
                    } else if dep_count > 0 {
                        if is_en {
                            format!(
                                "Installed from Modrinth (with {dep_count} required dependencies)"
                            )
                        } else {
                            format!("已從 Modrinth 安裝（含 {dep_count} 個必裝相依性）")
                        }
                    } else {
                        crate::i18n::tr_active("已從 Modrinth 安裝完成", "Installed from Modrinth")
                            .to_owned()
                    };
                    outcomes.push((item.id, QueueItemStatus::Completed, detail));
                }
                Err(err) => {
                    outcomes.push((item.id, QueueItemStatus::Failed, err.to_string()));
                }
            }
        } else {
            let local_pair = [(item.id, item.source_path.clone())];
            match ModInstallQueue::process_pending_snapshot(&local_pair, &target.content_dir) {
                Ok((ok_count, sub)) => {
                    succeeded += ok_count;
                    outcomes.extend(sub);
                }
                Err(err) => {
                    outcomes.push((item.id, QueueItemStatus::Failed, err.to_string()));
                }
            }
        }
        on_progress(idx + 1, total, &item.display_name);
    }
    Ok((succeeded, outcomes))
}
