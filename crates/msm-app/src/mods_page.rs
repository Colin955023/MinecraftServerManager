//! 模組／外掛管理頁控制器：本機掃描、啟用停用、刪除、4 格式匯出與安裝佇列。

use msm_infra::logging::AppLogger;
use std::fs;
use std::path::{Path, PathBuf};

use msm_core::{CoreError, CoreResult};
use msm_domain::LoaderKind;
use msm_infra::mods::{
    DependencyPlan, InstalledModInfo, LocalModScanner, ModDependencyPlanner, ModDependencyRef,
    ModIndexPersistence, ModListExportFormat, ModListExporter, ModrinthClient, ModrinthProjectHit,
    ModrinthVersionInfo, compute_file_sha512_cached,
};
use msm_infra::{SafeFileSystem, ServerRegistryStore};

/// 目標伺服器的模組／外掛目錄資訊。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModTargetServer {
    pub name: String,
    pub loader_kind: LoaderKind,
    pub loader_display: String,
    pub mc_version: String,
    pub content_dir_name: String,
    pub content_dir: PathBuf,
}

/// 依名稱解析目標伺服器與其 mods/ 或 plugins/ 目錄。
pub fn resolve_mod_target(servers_root: &Path, server_name: &str) -> CoreResult<ModTargetServer> {
    let trimmed = server_name.trim();
    if trimmed.is_empty() {
        return Err(CoreError::validation("尚未選取伺服器"));
    }
    let store = ServerRegistryStore::new(servers_root);
    let cfg = store
        .find_by_str(trimmed)?
        .ok_or_else(|| CoreError::validation(format!("找不到伺服器：{trimmed}")))?;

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

/// 依目標伺服器的載入器與 MC 版本搜尋 Modrinth 專案。
pub fn search_modrinth_for_server(
    servers_root: &Path,
    server_name: &str,
    query: &str,
) -> CoreResult<Vec<ModrinthProjectHit>> {
    let target = resolve_mod_target(servers_root, server_name)?;
    let loader_slug = target.loader_display.to_ascii_lowercase();
    let project_type = if target.content_dir_name == "plugins" {
        "plugin"
    } else {
        "mod"
    };
    let client = ModrinthClient::new()?;
    let mut hits =
        client.search_projects(query, &loader_slug, &target.mc_version, project_type, 20)?;
    if loader_slug == "quilt" && hits.is_empty() {
        hits = client.search_projects(query, "fabric", &target.mc_version, project_type, 20)?;
    }
    Ok(hits)
}

/// 從 Modrinth 下載並安裝指定專案的最新相容版本（驗證 SHA-512），並自動解析安裝必裝相依模組。
pub fn install_modrinth_project(
    servers_root: &Path,
    server_name: &str,
    project_id: &str,
) -> CoreResult<PathBuf> {
    let target = resolve_mod_target(servers_root, server_name)?;
    let loader_slug = target.loader_display.to_ascii_lowercase();
    let client = ModrinthClient::new()?;
    let mut versions = client.get_project_versions(project_id, &loader_slug, &target.mc_version)?;
    if versions.is_empty() && loader_slug == "quilt" {
        versions = client.get_project_versions(project_id, "fabric", &target.mc_version)?;
    }
    let latest = versions.first().ok_or_else(|| {
        CoreError::http(format!(
            "找不到符合 {} {} 的相容版本",
            target.loader_display, target.mc_version
        ))
    })?;
    let file = latest
        .files
        .iter()
        .find(|f| f.primary)
        .or_else(|| latest.files.first())
        .ok_or_else(|| CoreError::http("此版本沒有可下載的檔案"))?;
    let installed_path = client.download_version_file(file, &target.content_dir)?;

    // 依 ModDependencyPlanner 自動下載缺少的必裝相依專案（單層，失敗僅記錄警告不回滾主模組）
    let installed_ids: Vec<String> = LocalModScanner::scan_directory(&target.content_dir)
        .unwrap_or_default()
        .into_iter()
        .map(|m| m.id)
        .collect();
    let dep_plan = ModDependencyPlanner::plan(&installed_ids, &latest.dependencies);
    for dep_id in dep_plan.required_to_install {
        let mut dep_versions = client
            .get_project_versions(&dep_id, &loader_slug, &target.mc_version)
            .unwrap_or_default();
        if dep_versions.is_empty() && loader_slug == "quilt" {
            dep_versions = client
                .get_project_versions(&dep_id, "fabric", &target.mc_version)
                .unwrap_or_default();
        }
        if let Some(dep_file) = dep_versions.first().and_then(|v| {
            v.files
                .iter()
                .find(|f| f.primary)
                .or_else(|| v.files.first())
        }) && let Err(err) = client.download_version_file(dep_file, &target.content_dir)
        {
            msm_infra::AppLogger::warn(
                "modrinth_deps",
                format!("安裝必裝相依模組 {dep_id} 失敗：{err}"),
            );
        }
    }
    Ok(installed_path)
}

/// 掃描目標伺服器已安裝的模組／外掛，並依關鍵字（不分大小寫）篩選。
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

/// 切換模組／外掛啟用狀態（.jar ↔ .jar.disabled）。
pub fn toggle_server_mod(content_dir: &Path, file_name: &str) -> CoreResult<PathBuf> {
    let file_path = validate_mod_file_path(content_dir, file_name)?;
    LocalModScanner::toggle_enabled(&file_path)
}

/// 刪除指定模組／外掛檔案（限單層合法檔名）。
pub fn delete_server_mod(content_dir: &Path, file_name: &str) -> CoreResult<()> {
    let file_path = validate_mod_file_path(content_dir, file_name)?;
    if !file_path.is_file() {
        return Err(CoreError::validation(format!(
            "找不到模組檔案：{file_name}"
        )));
    }
    fs::remove_file(&file_path)
        .map_err(|e| CoreError::io(format!("刪除模組檔案失敗 {file_name}：{e}")))
}

/// 匯出目標伺服器模組清單至使用者指定的完整檔案路徑（0=TXT, 1=JSON, 2=HTML, 3=XLSX）。
pub fn export_server_mods_to_file(
    servers_root: &Path,
    server_name: &str,
    format_index: i32,
    output_file: &Path,
) -> CoreResult<PathBuf> {
    let (target, items) = scan_server_mods(servers_root, server_name, "")?;
    let format = ModListExportFormat::from_index(format_index)?;
    ModListExporter::export_with_loader(&items, format, output_file, target.loader_kind)?;
    Ok(output_file.to_path_buf())
}

/// 安裝佇列項目狀態。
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

    pub const fn status_label(self) -> &'static str {
        match self {
            Self::Pending => "待安裝",
            Self::Completed => "已完成",
            Self::Failed => "失敗",
        }
    }
}

/// 單筆模組安裝佇列項目（同時支援本機 `.jar` 與 Modrinth 線上專案）。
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

/// 佇列相容性／相依性／衝突檢查報告（以 O(I + Q + D) 雜湊索引計算）。
#[derive(Debug, Clone, Default)]
pub struct QueueCompatibilityReport {
    pub missing_required: Vec<(String, String)>, // (project_id, display_title)
    pub conflicts: Vec<String>,
    pub checked_count: usize,
}

/// 單一佇列項目的背景安裝結果 `(id, status, detail)`。
pub type QueueItemOutcome = (u64, QueueItemStatus, String);

/// 模組與相依項目安裝佇列。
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

    pub fn pending_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| i.status == QueueItemStatus::Pending)
            .count()
    }

    /// 將本機 .jar 加入安裝佇列（自動去重同路徑待安裝項目）。
    pub fn enqueue_local_jar(&mut self, jar_path: &Path) -> CoreResult<u64> {
        if !jar_path.is_file() {
            return Err(CoreError::validation(format!(
                "找不到指定的 JAR 檔案：{}",
                jar_path.display()
            )));
        }
        let Some(file_name) = jar_path.file_name().and_then(|s| s.to_str()) else {
            return Err(CoreError::validation("檔案名稱無效"));
        };
        if !file_name.to_ascii_lowercase().ends_with(".jar") {
            return Err(CoreError::validation("只支援加入 .jar 模組或外掛檔案"));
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
            detail: "本機 JAR 檔案，等待複製安裝".to_owned(),
        });
        Ok(id)
    }

    /// 將 Modrinth 線上專案／版本加入安裝佇列（若同 project_id 已在佇列則更新為新選版本）。
    pub fn enqueue_modrinth_project(
        &mut self,
        project_id: &str,
        version_id: &str,
        display_name: &str,
    ) -> CoreResult<(u64, bool)> {
        let pid = project_id.trim();
        if pid.is_empty() {
            return Err(CoreError::validation("無效的 Modrinth 專案 ID"));
        }
        let vid = version_id.trim();
        let label = if display_name.trim().is_empty() {
            pid
        } else {
            display_name.trim()
        };
        if let Some(existing) = self.items.iter_mut().find(|item| {
            item.status == QueueItemStatus::Pending && item.project_id.eq_ignore_ascii_case(pid)
        }) {
            let replaced = existing.version_id != vid;
            existing.version_id = vid.to_owned();
            existing.display_name = label.to_owned();
            existing.detail = if vid.is_empty() {
                "Modrinth 線上專案（自動選取最新相容版）".to_owned()
            } else {
                format!("Modrinth 指定版本（{vid}）")
            };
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
            detail: if vid.is_empty() {
                "Modrinth 線上專案（自動選取最新相容版）".to_owned()
            } else {
                format!("Modrinth 指定版本（{vid}）")
            },
        });
        Ok((id, false))
    }

    /// 擷取待安裝項目完整快照，供背景相容檢查與執行使用。
    pub fn snapshot_full_pending_items(&self) -> Vec<ModQueueItem> {
        self.items
            .iter()
            .filter(|i| i.status == QueueItemStatus::Pending)
            .cloned()
            .collect()
    }

    /// 依已安裝專案與相依宣告規劃必裝清單，並將缺少的必裝項目加入佇列。
    pub fn enqueue_planned_dependencies(
        &mut self,
        installed_ids: &[String],
        dependencies: &[ModDependencyRef],
    ) -> DependencyPlan {
        let plan = ModDependencyPlanner::plan(installed_ids, dependencies);
        for req_id in &plan.required_to_install {
            let exists = self.items.iter().any(|item| {
                item.status == QueueItemStatus::Pending
                    && item.project_id.eq_ignore_ascii_case(req_id)
            });
            if exists {
                continue;
            }
            self.next_id += 1;
            self.items.push(ModQueueItem {
                id: self.next_id,
                project_id: req_id.clone(),
                version_id: String::new(),
                display_name: req_id.clone(),
                source_path: String::new(),
                status: QueueItemStatus::Pending,
                detail: "必裝相依項目（將自動下載安裝）".to_owned(),
            });
        }
        plan
    }

    /// 擷取目前所有待安裝項目快照 `(id, source_path)` 供背景執行，避免整份覆蓋競態。
    pub fn snapshot_pending_items(&self) -> Vec<(u64, String)> {
        self.items
            .iter()
            .filter(|i| i.status == QueueItemStatus::Pending)
            .map(|i| (i.id, i.source_path.clone()))
            .collect()
    }

    /// 依項目 `id` 套用背景安裝結果（不影響執行期間使用者新增、移除或清空的其他項目）。
    pub fn apply_item_outcomes(&mut self, outcomes: &[QueueItemOutcome]) {
        for (id, status, detail) in outcomes {
            if let Some(item) = self.items.iter_mut().find(|i| i.id == *id) {
                item.status = *status;
                item.detail = detail.clone();
            }
        }
    }

    /// 在背景執行緒處理待安裝項目快照，回傳 `(成功數, 各項目結果)`。
    pub fn process_pending_snapshot(
        pending: &[(u64, String)],
        content_dir: &Path,
    ) -> CoreResult<(usize, Vec<QueueItemOutcome>)> {
        let stable_dir = SafeFileSystem::resolve_stable_directory(content_dir, true)?;
        let mut installed = 0usize;
        let mut outcomes = Vec::with_capacity(pending.len());
        for (id, source_path) in pending {
            if source_path.trim().is_empty() {
                outcomes.push((
                    *id,
                    QueueItemStatus::Failed,
                    "尚未提供來源 JAR 檔案路徑".to_owned(),
                ));
                continue;
            }
            let src = PathBuf::from(source_path);
            let Some(file_name) = src.file_name().and_then(|s| s.to_str()) else {
                outcomes.push((*id, QueueItemStatus::Failed, "來源檔名無效".to_owned()));
                continue;
            };
            if !src.is_file() {
                outcomes.push((*id, QueueItemStatus::Failed, "來源檔案不存在".to_owned()));
                continue;
            }
            let dst = stable_dir.join(file_name);
            if dst.exists() {
                outcomes.push((
                    *id,
                    QueueItemStatus::Failed,
                    format!("目標已存在同名檔案：{file_name}"),
                ));
                continue;
            }
            match fs::copy(&src, &dst) {
                Ok(_) => {
                    outcomes.push((
                        *id,
                        QueueItemStatus::Completed,
                        format!("已安裝至 {}", dst.display()),
                    ));
                    installed += 1;
                }
                Err(err) => {
                    outcomes.push((*id, QueueItemStatus::Failed, format!("複製失敗：{err}")));
                }
            }
        }
        Ok((installed, outcomes))
    }

    /// 執行所有待安裝項目，回傳成功複製安裝的數量。
    pub fn process_pending(&mut self, content_dir: &Path) -> CoreResult<usize> {
        let stable_dir = SafeFileSystem::resolve_stable_directory(content_dir, true)?;
        let mut installed = 0usize;

        for item in &mut self.items {
            if item.status != QueueItemStatus::Pending {
                continue;
            }
            if item.source_path.trim().is_empty() {
                item.status = QueueItemStatus::Failed;
                item.detail = "尚未提供來源 JAR 檔案路徑".to_owned();
                continue;
            }
            let src = PathBuf::from(&item.source_path);
            let Some(file_name) = src.file_name().and_then(|s| s.to_str()) else {
                item.status = QueueItemStatus::Failed;
                item.detail = "來源檔名無效".to_owned();
                continue;
            };
            if !src.is_file() {
                item.status = QueueItemStatus::Failed;
                item.detail = "來源檔案不存在".to_owned();
                continue;
            }

            let dst = stable_dir.join(file_name);
            if dst.exists() {
                item.status = QueueItemStatus::Failed;
                item.detail = format!("目標已存在同名檔案：{file_name}");
                continue;
            }

            match fs::copy(&src, &dst) {
                Ok(_) => {
                    item.status = QueueItemStatus::Completed;
                    item.detail = format!("已安裝至 {}", dst.display());
                    installed += 1;
                }
                Err(err) => {
                    item.status = QueueItemStatus::Failed;
                    item.detail = format!("複製失敗：{err}");
                }
            }
        }

        Ok(installed)
    }

    pub fn remove_item(&mut self, id: u64) {
        self.items.retain(|i| i.id != id);
    }

    pub fn clear_finished(&mut self) {
        self.items.retain(|i| i.status == QueueItemStatus::Pending);
    }
}

/// 格式化檔案大小標籤。
pub fn format_mod_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn validate_mod_file_path(content_dir: &Path, file_name: &str) -> CoreResult<PathBuf> {
    let safe_name = SafeFileSystem::sanitize_single_file_name(file_name)
        .map_err(|_| CoreError::validation("模組檔名無效或包含非法路徑"))?;
    let lower = safe_name.to_ascii_lowercase();
    if !lower.ends_with(".jar") && !lower.ends_with(".jar.disabled") {
        return Err(CoreError::validation(format!(
            "不支援的模組檔名：{safe_name}"
        )));
    }
    Ok(content_dir.join(safe_name))
}

/// Modrinth 批次更新檢查結果項目。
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
    pub project_id: String,
    pub missing_dep_ids: Vec<String>,
    pub missing_dep_names: Vec<String>,
    pub conflicts: Vec<String>,
    pub dep_summary: String,
}

/// 依排序索引與分頁位移搜尋 Modrinth 專案（sort_index: 0=relevance, 1=downloads, 2=updated, 3=newest）。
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
    let mut hits = client.search_projects_paged(&msm_infra::mods::ModrinthSearchRequest {
        query,
        loader_slug: &loader_slug,
        mc_version: &target.mc_version,
        project_type,
        sort_index: sort_key,
        offset,
        limit: 20,
    })?;
    if loader_slug == "quilt" && hits.is_empty() {
        hits = client.search_projects_paged(&msm_infra::mods::ModrinthSearchRequest {
            query,
            loader_slug: "fabric",
            mc_version: &target.mc_version,
            project_type,
            sort_index: sort_key,
            offset,
            limit: 20,
        })?;
    }
    Ok(hits)
}

/// 查詢指定 Modrinth 專案符合目前伺服器載入器與 MC 版本的所有可安裝版本（供版本選擇器使用）。
pub fn list_modrinth_project_versions(
    servers_root: &Path,
    server_name: &str,
    project_id: &str,
) -> CoreResult<Vec<ModrinthVersionInfo>> {
    let target = resolve_mod_target(servers_root, server_name)?;
    let loader_slug = target.loader_display.to_ascii_lowercase();
    let client = ModrinthClient::new()?;
    let mut versions = client.get_project_versions(project_id, &loader_slug, &target.mc_version)?;
    if versions.is_empty() && loader_slug == "quilt" {
        versions = client.get_project_versions(project_id, "fabric", &target.mc_version)?;
    }
    Ok(versions)
}

/// 下載並安裝指定 Modrinth 版本（若 version_id 為空則取最新相容版），並遞迴解析安裝多層必裝相依模組（最多 4 層）。
pub fn install_modrinth_version(
    servers_root: &Path,
    server_name: &str,
    project_id: &str,
    version_id: &str,
) -> CoreResult<(PathBuf, usize)> {
    let target = resolve_mod_target(servers_root, server_name)?;
    let loader_slug = target.loader_display.to_ascii_lowercase();
    let client = ModrinthClient::new()?;
    let mut versions = client.get_project_versions(project_id, &loader_slug, &target.mc_version)?;
    if versions.is_empty() && loader_slug == "quilt" {
        versions = client.get_project_versions(project_id, "fabric", &target.mc_version)?;
    }
    let chosen = if version_id.trim().is_empty() {
        versions.first()
    } else {
        versions
            .iter()
            .find(|v| v.id == version_id.trim())
            .or_else(|| versions.first())
    }
    .ok_or_else(|| {
        CoreError::http(format!(
            "找不到符合 {} {} 的相容版本",
            target.loader_display, target.mc_version
        ))
    })?;
    let file = chosen
        .files
        .iter()
        .find(|f| f.primary)
        .or_else(|| chosen.files.first())
        .ok_or_else(|| CoreError::http("此版本沒有可下載的檔案"))?;
    let installed_path = client.download_version_file(file, &target.content_dir)?;

    let installed_ids: std::collections::HashSet<String> =
        LocalModScanner::scan_directory(&target.content_dir)
            .unwrap_or_default()
            .into_iter()
            .map(|m| m.id.to_ascii_lowercase())
            .collect();
    let effective_loader = if loader_slug == "quilt" {
        "fabric"
    } else {
        &loader_slug
    };
    let deps = client.resolve_required_dependencies_recursive(
        project_id,
        chosen,
        effective_loader,
        &target.mc_version,
        4,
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
    let dep_installed = std::sync::atomic::AtomicUsize::new(0);
    if !pending_dep_files.is_empty() {
        let next_idx = std::sync::atomic::AtomicUsize::new(0);
        let workers = pending_dep_files.len().min(4);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    let Ok(dep_client) = ModrinthClient::new() else {
                        return;
                    };
                    loop {
                        let i = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= pending_dep_files.len() {
                            break;
                        }
                        let (dep_id, dep_file) = &pending_dep_files[i];
                        match dep_client.download_version_file(dep_file, &target.content_dir) {
                            Ok(_) => {
                                dep_installed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            }
                            Err(err) => msm_infra::AppLogger::warn(
                                "modrinth_deps",
                                format!("安裝必裝相依模組 {dep_id} 失敗：{err}"),
                            ),
                        }
                    }
                });
            }
        });
    }
    Ok((installed_path, dep_installed.into_inner()))
}

/// Modrinth 更新檢查完整結果（含可更新清單與以「全部本地模組」為基準的相容性／相依性報告）。
#[derive(Debug, Clone, Default)]
pub struct ModUpdateCheckOutcome {
    pub updates: Vec<ModUpdateCandidate>,
    pub checked_count: usize,
    pub matched_modrinth_count: usize,
    pub compatibility_warnings: Vec<String>,
}

/// 針對「使用者勾選的模組」執行 Modrinth 更新檢查，同時一律比對「全部本地已安裝模組」的相依性與衝突。
pub fn check_modrinth_updates_for_selection(
    servers_root: &Path,
    server_name: &str,
    selected_file_names: &[String],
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
        return Err(CoreError::validation("請先勾選至少一個要檢查更新的模組"));
    }

    let mut all_installed_tokens: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    let mut hash_to_mod: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut selected_hash_set: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut all_hashes: Vec<String> = Vec::with_capacity(all_items.len());
    let mut mod_cache = match ModIndexPersistence::open(&target.content_dir) {
        Ok(cache) => Some(cache),
        Err(err) => {
            AppLogger::warn(
                "mods",
                format!(
                    "開啟模組索引快取失敗 ({})：{err}",
                    target.content_dir.display()
                ),
            );
            None
        }
    };
    let mut cache_dirty = false;

    // 先快速查閱快取命中，未命中項目以 thread::scope 平行計算 SHA-512 後寫回快取。
    let mut uncached_indices: Vec<(usize, u64, i64)> = Vec::new();
    let mut resolved_hashes: Vec<(usize, String)> = Vec::with_capacity(all_items.len());
    for (i, item) in all_items.iter().enumerate() {
        all_installed_tokens.insert(item.id.to_ascii_lowercase());
        all_installed_tokens.insert(item.name.to_ascii_lowercase());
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
                        if let Ok((hash, _)) =
                            compute_file_sha512_cached(&item.path, &item.file_name, None)
                            && let Ok(mut out) = computed_buf.lock()
                        {
                            out.push((i, size, mtime_ticks, hash));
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
        AppLogger::warn("mods", format!("寫入模組索引快取失敗：{err}"));
    }

    if selected_hash_set.is_empty() {
        return Err(CoreError::validation("找不到已勾選的本機模組檔案"));
    }

    let loader_slug = target.loader_display.to_ascii_lowercase();
    let client = ModrinthClient::new()?;
    // 單次呼叫 Modrinth API 取得全部本地模組對應專案 ID 與最新版本，再直接篩選出已勾選子集合（消除重複 POST）
    let all_resolved =
        client.check_updates_by_sha512(&all_hashes, &loader_slug, &target.mc_version)?;
    for ver in all_resolved.values() {
        if !ver.project_id.trim().is_empty() {
            all_installed_tokens.insert(ver.project_id.to_ascii_lowercase());
        }
    }

    let updates_map: std::collections::HashMap<String, ModrinthVersionInfo> = all_resolved
        .into_iter()
        .filter(|(h, _)| selected_hash_set.contains(h))
        .collect();
    let matched_modrinth_count = updates_map.len();

    let mut candidates = Vec::new();
    let mut raw_dep_entries: Vec<(ModUpdateCandidate, Vec<String>, Vec<String>)> = Vec::new();
    let mut all_title_ids: Vec<String> = Vec::new();

    let installed_list: Vec<String> = all_installed_tokens.iter().cloned().collect();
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
        all_title_ids.extend(dep_plan.required_to_install.iter().cloned());
        all_title_ids.extend(dep_plan.conflicts.iter().cloned());

        raw_dep_entries.push((
            ModUpdateCandidate {
                local_file_name: local.file_name.clone(),
                mod_name: local.name.clone(),
                current_version: local.version.clone(),
                latest_version: latest_ver.version_number.clone(),
                version_id: latest_ver.id.clone(),
                download_url: file.url.clone(),
                download_filename: file.filename.clone(),
                sha512: file.sha512.clone(),
                file_size: file.size,
                project_id: latest_ver.project_id.clone(),
                missing_dep_ids: dep_plan.required_to_install.clone(),
                missing_dep_names: Vec::new(),
                conflicts: Vec::new(),
                dep_summary: String::new(),
            },
            dep_plan.required_to_install,
            dep_plan.conflicts,
        ));
    }

    let titles = client.resolve_project_titles(&all_title_ids);
    let resolve_name = |id: &str| -> String {
        titles
            .get(&id.to_ascii_lowercase())
            .cloned()
            .unwrap_or_else(|| id.to_owned())
    };
    let mut compatibility_warnings = Vec::new();
    for (mut cand, req_ids, conflict_ids) in raw_dep_entries {
        let req_names: Vec<String> = req_ids.iter().map(|id| resolve_name(id)).collect();
        let conflict_names: Vec<String> = conflict_ids.iter().map(|id| resolve_name(id)).collect();
        let mut parts = Vec::new();
        if !req_names.is_empty() {
            compatibility_warnings.push(format!(
                "{} v{} 需要缺少的必裝相依：{}",
                cand.mod_name,
                cand.latest_version,
                req_names.join("、")
            ));
            parts.push(format!("將自動補裝依賴：{}", req_names.join("、")));
        }
        if !conflict_names.is_empty() {
            compatibility_warnings.push(format!(
                "{} v{} 與現有本地模組不相容：{}",
                cand.mod_name,
                cand.latest_version,
                conflict_names.join("、")
            ));
            parts.push(format!("⚠ 衝突：{}", conflict_names.join("、")));
        }
        cand.missing_dep_names = req_names;
        cand.conflicts = conflict_names;
        cand.dep_summary = parts.join(" ｜ ");
        candidates.push(cand);
    }

    candidates.sort_by(|a, b| {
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

/// Modrinth 版本預覽（附帶與目前全部本地模組比對後的相依性摘要）。
#[derive(Debug, Clone)]
pub struct ModrinthVersionWithDeps {
    pub version: ModrinthVersionInfo,
    pub dependency_summary: String,
    pub has_conflict: bool,
}

/// 取得專案相容版本並立即比對本機全部已安裝模組的必裝相依與衝突。
pub fn list_modrinth_project_versions_with_deps(
    servers_root: &Path,
    server_name: &str,
    project_id: &str,
) -> CoreResult<Vec<ModrinthVersionWithDeps>> {
    let target = resolve_mod_target(servers_root, server_name)?;
    let versions = list_modrinth_project_versions(servers_root, server_name, project_id)?;
    let installed_ids: Vec<String> = LocalModScanner::scan_directory(&target.content_dir)
        .unwrap_or_default()
        .into_iter()
        .flat_map(|m| [m.id.to_ascii_lowercase(), m.name.to_ascii_lowercase()])
        .collect();

    let client = ModrinthClient::new().ok();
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
    let resolve_name = |id: &str| -> String {
        titles
            .get(&id.to_ascii_lowercase())
            .cloned()
            .unwrap_or_else(|| id.to_owned())
    };

    Ok(versions
        .into_iter()
        .zip(plans)
        .map(|(ver, plan)| {
            let mut parts: Vec<String> = Vec::new();
            let req_total = ver
                .dependencies
                .iter()
                .filter(|d| d.dependency_type == msm_infra::mods::DependencyKind::Required)
                .count();
            if req_total == 0 {
                parts.push("無必裝相依".to_owned());
            } else if plan.required_to_install.is_empty() {
                parts.push(format!("必裝相依 {req_total} 個（本機已滿足）"));
            } else {
                let req_names: Vec<String> = plan
                    .required_to_install
                    .iter()
                    .map(|id| resolve_name(id))
                    .collect();
                parts.push(format!(
                    "必裝相依 {req_total} 個（將自動補裝 {} 個：{}）",
                    req_names.len(),
                    req_names.join("、")
                ));
            }
            if !plan.optional_suggestions.is_empty() {
                parts.push(format!("建議選裝 {} 個", plan.optional_suggestions.len()));
            }
            let has_conflict = !plan.conflicts.is_empty();
            if has_conflict {
                let conflict_names: Vec<String> =
                    plan.conflicts.iter().map(|id| resolve_name(id)).collect();
                parts.push(format!("⚠ 與本機模組衝突：{}", conflict_names.join("、")));
            }
            ModrinthVersionWithDeps {
                version: ver,
                dependency_summary: parts.join(" ｜ "),
                has_conflict,
            }
        })
        .collect())
}

/// 套用單筆 Modrinth 更新（先驗證下載新檔，再安全移除舊檔）。
pub fn apply_modrinth_update(
    servers_root: &Path,
    server_name: &str,
    candidate: &ModUpdateCandidate,
) -> CoreResult<PathBuf> {
    let target = resolve_mod_target(servers_root, server_name)?;
    let client = ModrinthClient::new()?;
    let file = msm_infra::mods::ModrinthVersionFile {
        filename: candidate.download_filename.clone(),
        url: candidate.download_url.clone(),
        sha512: candidate.sha512.clone(),
        size: candidate.file_size,
        primary: true,
    };
    let new_path = client.download_version_file(&file, &target.content_dir)?;
    if !candidate
        .local_file_name
        .eq_ignore_ascii_case(&candidate.download_filename)
    {
        let old_path = target.content_dir.join(&candidate.local_file_name);
        if old_path.is_file()
            && let Err(err) = fs::remove_file(&old_path)
        {
            AppLogger::warn(
                "mods",
                format!("更新後移除舊模組檔失敗 ({})：{err}", old_path.display()),
            );
        }
    }
    Ok(new_path)
}

/// 批次全部啟用或全部停用指定目錄內的模組／外掛。
pub fn batch_set_mods_enabled(content_dir: &Path, enable: bool) -> CoreResult<usize> {
    let items = LocalModScanner::scan_directory(content_dir)?;
    let mut changed = 0usize;
    for item in items {
        if item.enabled != enable && LocalModScanner::toggle_enabled(&item.path).is_ok() {
            changed += 1;
        }
    }
    Ok(changed)
}

type LocalJarHashCacheKey = (String, u64, u128);

static LOCAL_JAR_SHA512_CACHE: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<LocalJarHashCacheKey, String>>,
> = std::sync::OnceLock::new();

fn cached_local_jar_sha512(path: &Path) -> CoreResult<String> {
    let meta = fs::metadata(path)
        .map_err(|e| CoreError::io(format!("讀取本機 JAR 屬性失敗 ({})：{e}", path.display())))?;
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
        if guard.len() >= 512 {
            guard.clear();
        }
        guard.insert(key, hash.clone());
    }
    Ok(hash)
}

/// 批次更新結果（含成功項目、失敗項目與補裝依賴數，避免部分失敗被 UI 當成全數成功）。
#[derive(Debug, Clone, Default)]
pub struct BatchModUpdateOutcome {
    pub updated_files: Vec<String>,
    pub failed_items: Vec<(String, String)>,
    pub installed_deps: usize,
}

/// 批次套用已勾選的 Modrinth 更新（最多 4 執行緒平行下載並驗證 SHA-512）並自動補齊缺失的必裝依賴。
pub fn apply_modrinth_updates_batch(
    servers_root: &Path,
    server_name: &str,
    candidates: &[ModUpdateCandidate],
) -> CoreResult<BatchModUpdateOutcome> {
    if candidates.is_empty() {
        return Ok(BatchModUpdateOutcome::default());
    }
    let target = resolve_mod_target(servers_root, server_name)?;
    let loader_slug = target.loader_display.to_ascii_lowercase();

    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let updated_files_mutex: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let failed_items_mutex: std::sync::Mutex<Vec<(String, String)>> =
        std::sync::Mutex::new(Vec::new());
    let dep_ids_mutex: std::sync::Mutex<std::collections::HashSet<String>> =
        std::sync::Mutex::new(std::collections::HashSet::new());
    let worker_count = candidates.len().min(4);

    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            scope.spawn(|| {
                loop {
                    let i = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= candidates.len() {
                        break;
                    }
                    let cand = &candidates[i];
                    match apply_modrinth_update(servers_root, server_name, cand) {
                        Ok(_) => {
                            if let Ok(mut guard) = updated_files_mutex.lock() {
                                guard.push(cand.local_file_name.to_ascii_lowercase());
                            }
                            if let Ok(mut guard) = dep_ids_mutex.lock() {
                                for req_id in &cand.missing_dep_ids {
                                    guard.insert(req_id.to_ascii_lowercase());
                                }
                            }
                        }
                        Err(err) => {
                            AppLogger::error_with_detail(
                                "mods",
                                format!("平行更新模組 {} 失敗", cand.mod_name),
                                &err,
                            );
                            if let Ok(mut guard) = failed_items_mutex.lock() {
                                guard.push((cand.mod_name.clone(), err.to_string()));
                            }
                        }
                    }
                }
            });
        }
    });

    let updated_files = updated_files_mutex.into_inner().unwrap_or_default();
    let failed_items = failed_items_mutex.into_inner().unwrap_or_default();
    if updated_files.is_empty() && !failed_items.is_empty() {
        return Err(CoreError::http(format!(
            "所有勾選模組更新失敗：{}",
            failed_items[0].1
        )));
    }

    let installed_ids: std::collections::HashSet<String> =
        LocalModScanner::scan_directory(&target.content_dir)
            .unwrap_or_default()
            .into_iter()
            .map(|m| m.id.to_ascii_lowercase())
            .collect();
    let pending_deps: Vec<String> = dep_ids_mutex
        .into_inner()
        .unwrap_or_default()
        .into_iter()
        .filter(|id| !installed_ids.contains(id))
        .collect();

    let installed_deps = std::sync::atomic::AtomicUsize::new(0);
    if !pending_deps.is_empty() {
        let dep_idx = std::sync::atomic::AtomicUsize::new(0);
        let dep_workers = pending_deps.len().min(4);
        std::thread::scope(|scope| {
            for _ in 0..dep_workers {
                scope.spawn(|| {
                    let dep_client = match ModrinthClient::new() {
                        Ok(c) => c,
                        Err(err) => {
                            AppLogger::warn_with_detail(
                                "modrinth_deps",
                                "建立依賴下載用戶端失敗",
                                &err,
                            );
                            return;
                        }
                    };
                    loop {
                        let i = dep_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= pending_deps.len() {
                            break;
                        }
                        let dep_id = &pending_deps[i];
                        match dep_client.get_project_versions(
                            dep_id,
                            &loader_slug,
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
                                    match dep_client
                                        .download_version_file(file, &target.content_dir)
                                    {
                                        Ok(_) => {
                                            installed_deps
                                                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                        }
                                        Err(err) => AppLogger::warn_with_detail(
                                            "modrinth_deps",
                                            format!("更新時補裝必裝依賴 {dep_id} 失敗"),
                                            &err,
                                        ),
                                    }
                                }
                            }
                            Err(err) => AppLogger::warn_with_detail(
                                "modrinth_deps",
                                format!("查詢必裝依賴 {dep_id} 相容版本失敗"),
                                &err,
                            ),
                        }
                    }
                });
            }
        });
    }

    Ok(BatchModUpdateOutcome {
        updated_files,
        failed_items,
        installed_deps: installed_deps.into_inner(),
    })
}

/// 針對安裝佇列（同時涵蓋本機 `.jar` 與 Modrinth 線上專案）執行低消耗 O(I+Q+D) 相容／相依／衝突檢查。
pub fn analyze_queue_compatibility(
    servers_root: &Path,
    server_name: &str,
    queue_items: &[ModQueueItem],
) -> CoreResult<QueueCompatibilityReport> {
    if queue_items.is_empty() {
        return Ok(QueueCompatibilityReport::default());
    }
    let target = resolve_mod_target(servers_root, server_name)?;
    let loader_slug = target.loader_display.to_ascii_lowercase();
    let client = ModrinthClient::new()?;

    // O(I + Q) 雜湊集合快照（同時涵蓋已安裝模組與佇列內項目）
    let mut known_tokens: std::collections::HashSet<String> = std::collections::HashSet::new();
    let local_items = LocalModScanner::scan_directory(&target.content_dir).unwrap_or_default();
    for m in &local_items {
        if !m.id.trim().is_empty() {
            known_tokens.insert(m.id.to_ascii_lowercase());
        }
        if !m.name.trim().is_empty() {
            known_tokens.insert(m.name.to_ascii_lowercase());
        }
    }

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
    // 批次反查本機 JAR（每批最多 50 筆）
    if !local_hashes.is_empty()
        && let Ok(resolved) = client.lookup_versions_by_sha512(&local_hashes)
    {
        for ver in resolved.into_values() {
            if !ver.project_id.trim().is_empty() {
                known_tokens.insert(ver.project_id.to_ascii_lowercase());
            }
            deps_to_plan.push((ver.project_id, ver.dependencies));
        }
    }

    // 線上佇列項目查詢相容版本相依（使用統一 loader 篩選）
    for item in online_to_check {
        if let Ok(versions) =
            client.get_project_versions(&item.project_id, &loader_slug, &target.mc_version)
        {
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
            }
        }
    }

    let mut missing_set: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut conflict_entries: Vec<(String, String)> = Vec::new();
    let mut title_ids: Vec<String> = Vec::new();
    for (owner, deps) in deps_to_plan {
        for dep in deps {
            let pid_lower = dep.project_id.to_ascii_lowercase();
            match dep.dependency_type {
                msm_infra::mods::DependencyKind::Required => {
                    if !known_tokens.contains(&pid_lower) && missing_set.insert(pid_lower) {
                        title_ids.push(dep.project_id);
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

    let titles = client.resolve_project_titles(&title_ids);
    let resolve_name = |id: &str| -> String {
        titles
            .get(&id.to_ascii_lowercase())
            .cloned()
            .unwrap_or_else(|| id.to_owned())
    };
    let missing_required: Vec<(String, String)> = missing_set
        .into_iter()
        .map(|id| {
            let title = resolve_name(&id);
            (id, title)
        })
        .collect();
    let conflicts: Vec<String> = conflict_entries
        .into_iter()
        .map(|(owner, target_id)| format!("{owner} 與 {} 衝突", resolve_name(&target_id)))
        .collect();

    Ok(QueueCompatibilityReport {
        missing_required,
        conflicts,
        checked_count: queue_items.len(),
    })
}

/// 執行混合安裝佇列（同時支援本機 `.jar` 複製與 Modrinth 線上專案／必裝依賴下載）。
pub fn process_mixed_queue_snapshot(
    servers_root: &Path,
    server_name: &str,
    pending: &[ModQueueItem],
) -> CoreResult<(usize, Vec<QueueItemOutcome>)> {
    let target = resolve_mod_target(servers_root, server_name)?;
    let mut succeeded = 0usize;
    let mut outcomes = Vec::with_capacity(pending.len());
    for item in pending {
        if !item.project_id.trim().is_empty() && item.source_path.trim().is_empty() {
            match install_modrinth_version(
                servers_root,
                server_name,
                &item.project_id,
                &item.version_id,
            ) {
                Ok((_, dep_count)) => {
                    succeeded += 1;
                    let detail = if dep_count > 0 {
                        format!("已從 Modrinth 安裝（含 {dep_count} 個必裝依賴）")
                    } else {
                        "已從 Modrinth 安裝完成".to_owned()
                    };
                    outcomes.push((item.id, QueueItemStatus::Completed, detail));
                }
                Err(err) => {
                    outcomes.push((item.id, QueueItemStatus::Failed, err.to_string()));
                }
            }
        } else {
            let local_pair = [(item.id, item.source_path.clone())];
            let (ok_count, sub) =
                ModInstallQueue::process_pending_snapshot(&local_pair, &target.content_dir)?;
            succeeded += ok_count;
            outcomes.extend(sub);
        }
    }
    Ok((succeeded, outcomes))
}
