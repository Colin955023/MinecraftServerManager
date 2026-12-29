//! 伺服器目錄自動偵測（載入器類型、啟動目標與記憶體設定）。

use std::fs;
use std::path::{Path, PathBuf};

use msm_domain::{LoaderKind, LoaderLayout, ServerDefaults};

use crate::config::analyze_server_startup_scripts;

/// 伺服器目錄偵測快照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedServerInfo {
    pub loader_type: LoaderKind,
    pub minecraft_version: Option<String>,
    pub launch_target: Option<String>,
    pub memory_max_mb: Option<u32>,
    pub memory_min_mb: Option<u32>,
    pub jvm_args: Vec<String>,
    pub startup_scripts: Vec<PathBuf>,
}

/// 掃描既有伺服器資料夾推測核心與設定。
pub struct ServerInspector;

impl ServerInspector {
    pub fn inspect_directory(server_dir: &Path) -> DetectedServerInfo {
        let loader_type = detect_loader_kind(server_dir);
        let launch_target = crate::loaders::detect_launch_target(server_dir, loader_type);
        let extracted = analyze_server_startup_scripts(server_dir, launch_target.as_deref());
        let minecraft_version = detect_minecraft_version(server_dir);
        DetectedServerInfo {
            loader_type,
            minecraft_version,
            launch_target,
            memory_max_mb: extracted.memory_max_mb,
            memory_min_mb: extracted.memory_min_mb,
            jvm_args: extracted.jvm_args,
            startup_scripts: extracted.matched_scripts,
        }
    }
}

fn detect_loader_kind(server_dir: &Path) -> LoaderKind {
    for loader in [
        LoaderKind::NeoForge,
        LoaderKind::Forge,
        LoaderKind::Quilt,
        LoaderKind::Fabric,
    ] {
        let layout = loader.layout();
        let mut segment_sets = vec![layout.library_segments];
        if !layout.library_alt_segments.is_empty() {
            segment_sets.push(layout.library_alt_segments);
        }
        for segments in segment_sets {
            let lib_dir = segments.iter().fold(
                server_dir.join(ServerDefaults::LIBRARIES_DIR),
                |acc, seg| acc.join(seg),
            );
            if lib_dir.is_dir() {
                return loader;
            }
        }
    }

    if let Ok(entries) = fs::read_dir(server_dir) {
        let mut jar_names: Vec<String> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                if !path.is_file() {
                    return None;
                }
                let name = path.file_name()?.to_str()?;
                if name.to_ascii_lowercase().ends_with(".jar") {
                    Some(name.to_owned())
                } else {
                    None
                }
            })
            .collect();
        jar_names.sort_unstable();

        // 依明確優先序判斷，避免目錄走訪順序讓 server.jar 蓋過 paper-*.jar 等核心檔案。
        if jar_names.iter().any(|n| LoaderLayout::is_paper_jar_name(n)) {
            return LoaderKind::Paper;
        }
        if jar_names.iter().any(|n| {
            LoaderKind::Fabric.layout().is_launch_jar_name(n)
                || n.to_ascii_lowercase().starts_with("fabric-server-mc.")
        }) {
            return LoaderKind::Fabric;
        }
        if jar_names
            .iter()
            .any(|n| LoaderKind::Quilt.layout().is_launch_jar_name(n))
        {
            return LoaderKind::Quilt;
        }
        if jar_names
            .iter()
            .any(|n| LoaderKind::NeoForge.layout().is_launch_jar_name(n))
        {
            return LoaderKind::NeoForge;
        }
        if jar_names
            .iter()
            .any(|n| LoaderKind::Forge.layout().is_launch_jar_name(n))
        {
            return LoaderKind::Forge;
        }
        // Fabric 執行檔啟動器在建立時會存成 server.jar，未首次解壓前透過 install.properties 辨識。
        if jar_names
            .iter()
            .any(|n| n.eq_ignore_ascii_case(ServerDefaults::SERVER_JAR_FILE))
            && let Ok(meta) = crate::loaders::integrity::read_jar_metadata(
                &server_dir.join(ServerDefaults::SERVER_JAR_FILE),
            )
        {
            if meta.is_fabric_executable_launcher() {
                return LoaderKind::Fabric;
            }
            if meta.is_paper_jar() {
                return LoaderKind::Paper;
            }
        }
        // Paper 核心在安裝時會存成 server.jar，因此在判定 Vanilla 前先檢查 Paper 特徵。
        if has_paper_markers(server_dir) {
            return LoaderKind::Paper;
        }
        if jar_names
            .iter()
            .any(|n| LoaderLayout::is_vanilla_server_jar_name(n))
        {
            return LoaderKind::Vanilla;
        }
    }

    if has_paper_markers(server_dir) {
        return LoaderKind::Paper;
    }
    LoaderKind::Unknown
}

/// 檢查伺服器目錄是否包含 Paper / Paperclip 特徵（支援 server.jar 命名、26.1+ 維度目錄與備份還原後偵測）。
fn has_paper_markers(server_dir: &Path) -> bool {
    if server_dir
        .join(ServerDefaults::LIBRARIES_DIR)
        .join("io")
        .join("papermc")
        .is_dir()
    {
        return true;
    }
    for marker in [
        "config/paper-global.yml",
        "config/paper-world-defaults.yml",
        "paper.yml",
        "bukkit.yml",
        "spigot.yml",
        "world/dimensions/minecraft/overworld/paper-world.yml",
    ] {
        if server_dir.join(marker).is_file() {
            return true;
        }
    }
    let versions_dir = server_dir.join("versions");
    if let Ok(ver_entries) = fs::read_dir(&versions_dir) {
        for ver_entry in ver_entries.flatten() {
            let p = ver_entry.path();
            if p.is_dir()
                && let Ok(inner) = fs::read_dir(&p)
            {
                for item in inner.flatten() {
                    if let Some(name) = item.file_name().to_str()
                        && name.to_ascii_lowercase().starts_with("paper")
                        && name.to_ascii_lowercase().ends_with(".jar")
                    {
                        return true;
                    }
                }
            }
        }
    }
    let server_jar = server_dir.join(ServerDefaults::SERVER_JAR_FILE);
    if server_jar.is_file()
        && let Ok(meta) = crate::loaders::integrity::read_jar_metadata(&server_jar)
        && meta.is_paper_jar()
    {
        return true;
    }
    server_dir.join(ServerDefaults::PLUGINS_DIR).is_dir()
}

/// 嘗試從伺服器目錄的檔案名稱、versions/、libraries/ 或 logs/latest.log 自動推斷 Minecraft 版本。
pub fn detect_minecraft_version(server_dir: &Path) -> Option<String> {
    // 1. 檢查根目錄 JAR 檔名（例如 paper-1.21.4-100.jar、forge-1.20.1-47.2.0.jar、fabric-server-mc.1.21.1-loader...jar）
    if let Ok(entries) = fs::read_dir(server_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|s| s.to_str())
                && name.to_ascii_lowercase().ends_with(".jar")
                && let Some(ver) = extract_mc_version_token(name)
            {
                return Some(ver);
            }
        }
    }

    // 2. 檢查 versions/ 子目錄名稱（Paper / Vanilla bundler 解出的版本目錄）
    let versions_dir = server_dir.join("versions");
    if let Ok(entries) = fs::read_dir(&versions_dir) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str()
                && let Some(ver) = extract_mc_version_token(name)
            {
                return Some(ver);
            }
        }
    }

    // 3. 檢查 libraries/ 內的 Forge / NeoForge / Vanilla 版本目錄
    for rel in [
        "libraries/net/minecraftforge/forge",
        "libraries/net/neoforged/forge",
        "libraries/net/neoforged/neoforge",
        "libraries/net/minecraft/server",
    ] {
        let dir = server_dir.join(rel);
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                if let Some(name) = entry.file_name().to_str() {
                    if rel.ends_with("neoforged/neoforge")
                        && let Some(mc) = crate::loaders::derive_mc_version_from_neoforge(name)
                    {
                        return Some(mc);
                    }
                    if let Some(ver) = extract_mc_version_token(name) {
                        return Some(ver);
                    }
                }
            }
        }
    }

    // 3.5 若為尚未解壓的 bundler 或 Fabric 執行檔 server.jar，從內部中繼資訊讀取版本
    let server_jar = server_dir.join(ServerDefaults::SERVER_JAR_FILE);
    if server_jar.is_file()
        && let Ok(meta) = crate::loaders::integrity::read_jar_metadata(&server_jar)
    {
        if let Some(gv) = meta.fabric_game_version.as_deref()
            && let Some(ver) = extract_mc_version_token(gv)
        {
            return Some(ver);
        }
        if let Some(first_ver) = meta.versions_list.first()
            && let Some(ver) = extract_mc_version_token(first_ver)
        {
            return Some(ver);
        }
    }

    // 4. 檢查 logs/latest.log 內的 "Starting minecraft server version X.Y.Z"（串流讀取前 200 行，避免全檔載入記憶體）
    let latest_log = server_dir
        .join(ServerDefaults::LOGS_DIR)
        .join(ServerDefaults::LATEST_LOG_FILE);
    if let Ok(file) = fs::File::open(&latest_log) {
        use std::io::{BufRead, BufReader};
        let reader = BufReader::new(file);
        for line in reader.lines().take(200).map_while(Result::ok) {
            if let Some(idx) = line.find("Starting minecraft server version ") {
                let rest = &line[idx + "Starting minecraft server version ".len()..];
                let token = rest.split_whitespace().next().unwrap_or("");
                if let Some(ver) = extract_mc_version_token(token) {
                    return Some(ver);
                }
            }
        }
    }

    None
}

/// 從字串中擷取形如 1.21.4、1.20 或年份版號 26.1／26.4.1 的 Minecraft 正式版本號碼。
pub(crate) fn extract_mc_version_token(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 3 < bytes.len() {
        let prev_ok = i == 0 || !bytes[i - 1].is_ascii_digit();
        if prev_ok && bytes[i] == b'1' && bytes[i + 1] == b'.' && bytes[i + 2].is_ascii_digit() {
            let mut end = i + 2;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            let minor: u32 = text[i + 2..end].parse().unwrap_or(0);
            if (7..=99).contains(&minor) {
                if end + 1 < bytes.len() && bytes[end] == b'.' && bytes[end + 1].is_ascii_digit() {
                    end += 1;
                    while end < bytes.len() && bytes[end].is_ascii_digit() {
                        end += 1;
                    }
                }
                let next_ok = end == bytes.len() || !bytes[end].is_ascii_digit();
                if next_ok {
                    return Some(text[i..end].to_owned());
                }
            }
        } else if prev_ok
            && i + 4 <= bytes.len()
            && bytes[i].is_ascii_digit()
            && bytes[i + 1].is_ascii_digit()
            && bytes[i + 2] == b'.'
            && bytes[i + 3].is_ascii_digit()
        {
            let year: u32 = text[i..i + 2].parse().unwrap_or(0);
            if (26..=99).contains(&year) {
                let mut end = i + 3;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                if end + 1 < bytes.len() && bytes[end] == b'.' && bytes[end + 1].is_ascii_digit() {
                    end += 1;
                    while end < bytes.len() && bytes[end].is_ascii_digit() {
                        end += 1;
                    }
                }
                let next_ok = end == bytes.len() || !bytes[end].is_ascii_digit();
                if next_ok {
                    return Some(text[i..end].to_owned());
                }
            }
        }
        i += 1;
    }
    None
}

/// 計算指定伺服器目錄的磁碟佔用總位元組數（串流走訪、零排序、略過 Reparse Point）。
pub fn calculate_directory_size_bytes(dir: &Path) -> u64 {
    const MAX_ENTRIES: usize = 100_000;
    const MAX_DEPTH: usize = 64;
    use msm_win32::FILE_ATTRIBUTE_REPARSE_POINT;

    let mut total = 0u64;
    let mut visited = 0usize;
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    while let Some((cur, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > MAX_ENTRIES {
                return total;
            }
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
            if meta.is_dir() {
                stack.push((entry.path(), depth + 1));
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// 將位元組數格式化為人類可讀大小標籤（B / KB / MB / GB）。
pub fn format_size_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// 全區伺服器掃描結果摘要。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ServerScanReport {
    /// 已在 servers.json 登記的伺服器數量。
    pub already_managed: usize,
    /// 本次新掃描並自動補登至 servers.json 的伺服器名稱清單。
    pub newly_added: Vec<String>,
    /// 無法辨識或名稱不合法而跳過的資料夾摘要。
    pub skipped: Vec<String>,
}

impl ServerInspector {
    /// 掃描 servers/ 根目錄下所有子資料夾，對比 servers.json 並自動補登未登記的有效伺服器。
    pub fn scan_servers_root(servers_root: &Path) -> msm_core::CoreResult<ServerScanReport> {
        use crate::config::ServerRegistryStore;
        use msm_domain::{MinecraftVersion, ServerConfig, ServerConfigParams, ServerName};
        use std::collections::HashSet;

        let store = ServerRegistryStore::new(servers_root);
        let existing: Vec<ServerConfig> = store
            .snapshot()?
            .into_values()
            .filter_map(|p| p.to_domain(servers_root))
            .collect();
        let mut known_paths: HashSet<String> = HashSet::new();
        let mut known_names: HashSet<String> = HashSet::new();
        for cfg in &existing {
            known_names.insert(cfg.name().as_str().to_ascii_lowercase());
            if let Ok(canon) = fs::canonicalize(cfg.path()) {
                known_paths.insert(canon.to_string_lossy().to_ascii_lowercase());
            } else {
                known_paths.insert(cfg.path().to_ascii_lowercase());
            }
        }

        let mut report = ServerScanReport::default();
        if !servers_root.is_dir() {
            return Ok(report);
        }

        let mut entries: Vec<_> = fs::read_dir(servers_root)
            .map_err(|e| msm_core::CoreError::io(format!("讀取伺服器存放區失敗：{e}")))?
            .flatten()
            .collect();
        entries.sort_unstable_by_key(|e| e.file_name());

        for entry in entries {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            use std::os::windows::fs::MetadataExt;
            if (meta.file_attributes() & msm_win32::FILE_ATTRIBUTE_REPARSE_POINT) != 0
                || !meta.is_dir()
            {
                continue;
            }
            let Some(folder_name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if folder_name.starts_with('.') {
                continue;
            }
            let canon_key = fs::canonicalize(&path)
                .map(|p| p.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_else(|_| path.to_string_lossy().to_ascii_lowercase());
            if known_paths.contains(&canon_key)
                || known_names.contains(&folder_name.to_ascii_lowercase())
            {
                report.already_managed += 1;
                continue;
            }

            let Ok(server_name) = ServerName::parse(folder_name) else {
                report
                    .skipped
                    .push(format!("{folder_name}（名稱不符規則）"));
                continue;
            };

            let detected = Self::inspect_directory(&path);
            let has_valid_files = detected.launch_target.is_some()
                || detected.loader_type != LoaderKind::Unknown
                || path.join(ServerDefaults::SERVER_PROPERTIES_FILE).is_file()
                || path.join(ServerDefaults::EULA_FILE).is_file();
            if !has_valid_files {
                report
                    .skipped
                    .push(format!("{folder_name}（非有效伺服器目錄）"));
                continue;
            }

            let mc_str = detected
                .minecraft_version
                .unwrap_or_else(|| "1.21.4".to_owned());
            let Ok(mc_version) = MinecraftVersion::parse(&mc_str) else {
                report
                    .skipped
                    .push(format!("{folder_name}（版本無效：{mc_str}）"));
                continue;
            };

            let cfg = ServerConfig::new(ServerConfigParams {
                name: server_name,
                minecraft_version: mc_version,
                loader_type: detected.loader_type,
                loader_version: String::new(),
                memory_max_mb: detected
                    .memory_max_mb
                    .unwrap_or(ServerDefaults::DEFAULT_MEMORY_MAX_MB),
                memory_min_mb: detected.memory_min_mb,
                path: path.to_string_lossy().into_owned(),
                jvm_args: Vec::new(),
                backup_path: String::new(),
                java_path: String::new(),
                backup_interval_hours: 0,
            })?;
            store.set(&cfg)?;
            known_names.insert(folder_name.to_ascii_lowercase());
            known_paths.insert(canon_key);
            report.newly_added.push(folder_name.to_owned());
        }

        Ok(report)
    }
}
