//! 伺服器目錄結構與啟動目標完整性檢查。

use std::fs;
use std::path::Path;

use msm_domain::{LoaderKind, LoaderLayout, ServerDefaults};

/// 結構完整性檢查結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerIntegrityReport {
    pub is_valid: bool,
    pub launch_target: Option<String>,
    pub missing_items: Vec<String>,
    pub warnings: Vec<String>,
}

/// 伺服器檔案結構檢查器。
pub struct ServerIntegrityService;

impl ServerIntegrityService {
    /// 依載入器配置檢查核心 JAR、libraries/、win_args.txt、start_server.bat、user_jvm_args.txt 與 eula.txt。
    pub fn inspect(server_dir: &Path, loader: LoaderKind) -> ServerIntegrityReport {
        let mut missing_items = Vec::new();
        let mut warnings = Vec::new();

        if !server_dir.is_dir() {
            return ServerIntegrityReport {
                is_valid: false,
                launch_target: None,
                missing_items: vec!["伺服器根目錄不存在".to_owned()],
                warnings,
            };
        }

        let launch_target = detect_launch_target(server_dir, loader);
        if launch_target.is_none() {
            missing_items.push(format!(
                "找不到 {} 的核心啟動檔或引數檔",
                loader.descriptor().display_name
            ));
        }

        let desc = loader.descriptor();
        if !desc.layout.library_segments.is_empty() {
            let lib_dir = desc.layout.library_segments.iter().fold(
                server_dir.join(ServerDefaults::LIBRARIES_DIR),
                |acc, seg| acc.join(seg),
            );
            if !lib_dir.is_dir() {
                missing_items.push(format!(
                    "缺少函式庫目錄：{}",
                    desc.layout.library_relative_path()
                ));
            }
        }

        if desc.uses_user_jvm_args_file
            && !server_dir
                .join(ServerDefaults::USER_JVM_ARGS_FILE)
                .is_file()
        {
            warnings.push(format!("缺少 {}", ServerDefaults::USER_JVM_ARGS_FILE));
        }
        if !server_dir
            .join(ServerDefaults::START_SERVER_BAT_FILE)
            .is_file()
        {
            warnings.push(format!("缺少 {}", ServerDefaults::START_SERVER_BAT_FILE));
        }
        if !server_dir.join(ServerDefaults::EULA_FILE).is_file() {
            warnings.push(format!("缺少 {}", ServerDefaults::EULA_FILE));
        }

        ServerIntegrityReport {
            is_valid: missing_items.is_empty(),
            launch_target,
            missing_items,
            warnings,
        }
    }
}

/// 偵測伺服器目錄內的啟動目標（JAR 檔名或 @libraries/.../win_args.txt）。
pub fn detect_launch_target(server_dir: &Path, loader: LoaderKind) -> Option<String> {
    if loader.descriptor().uses_win_args_library
        && let Some(argfile) = find_win_args_file(server_dir, loader)
    {
        return Some(format!("@{argfile}"));
    }

    let entries = fs::read_dir(server_dir).ok()?;
    let mut jar_names = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !name.to_ascii_lowercase().ends_with(".jar") {
            continue;
        }
        jar_names.push(name.to_owned());
    }
    jar_names.sort();

    let layout = loader.layout();
    if !layout.launcher_jar_file_name.is_empty()
        && let Some(exact) = jar_names
            .iter()
            .find(|n| n.eq_ignore_ascii_case(layout.launcher_jar_file_name))
    {
        return Some(exact.clone());
    }
    if let Some(prefixed) = jar_names.iter().find(|n| layout.is_launch_jar_name(n)) {
        return Some(prefixed.clone());
    }
    if let Some(vanilla) = jar_names
        .iter()
        .find(|n| LoaderLayout::is_vanilla_server_jar_name(n))
    {
        return Some(vanilla.clone());
    }
    None
}

fn find_win_args_file(server_dir: &Path, loader: LoaderKind) -> Option<String> {
    let base = loader.layout().library_segments.iter().fold(
        server_dir.join(ServerDefaults::LIBRARIES_DIR),
        |acc, seg| acc.join(seg),
    );
    if !base.is_dir() {
        return None;
    }
    let mut stack = vec![base];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(ServerDefaults::WIN_ARGS_FILE))
                && let Ok(rel) = path.strip_prefix(server_dir)
            {
                return Some(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    None
}
