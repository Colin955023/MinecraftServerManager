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

        let desc = loader.descriptor();
        // 僅掃描一次 win_args.txt 並於啟動目標偵測與嚴格結構檢查間共用，避免重複遞迴走訪 libraries/。
        let win_args_rel = if desc.uses_win_args_library {
            find_win_args_file(server_dir, loader)
        } else {
            None
        };
        let launch_target =
            detect_launch_target_with_win_args(server_dir, loader, win_args_rel.as_deref());
        if launch_target.is_none() {
            missing_items.push(format!("找不到 {} 的核心啟動檔或引數檔", desc.display_name));
        }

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

        // Forge / NeoForge 嚴格結構檢查：驗證 win_args.txt 非空有效、-cp 參照 JAR 存在、
        // 以及 libraries/net/minecraft/server 是否存在。
        if desc.uses_win_args_library {
            let mc_server_lib = server_dir
                .join(ServerDefaults::LIBRARIES_DIR)
                .join("net")
                .join("minecraft")
                .join("server");
            if !mc_server_lib.is_dir() {
                missing_items.push("缺少 libraries/net/minecraft/server".to_owned());
            }

            if let Some(argfile_rel) = win_args_rel.as_deref() {
                let argfile_path = server_dir.join(argfile_rel);
                match crate::fs::SafeFileSystem::read_bytes_bounded(&argfile_path, 4 * 1024 * 1024)
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                {
                    Ok(content) if !content.trim().is_empty() => {
                        let missing_jars = verify_win_args_classpath_jars(server_dir, &content);
                        if !missing_jars.is_empty() {
                            let sample = missing_jars
                                .iter()
                                .take(3)
                                .cloned()
                                .collect::<Vec<_>>()
                                .join("、");
                            missing_items.push(format!(
                                "缺少 {} 個必要函式庫 JAR（{}）",
                                missing_jars.len(),
                                sample
                            ));
                        }
                    }
                    _ => {
                        missing_items.push(format!("引數檔為空或無法讀取：{argfile_rel}"));
                    }
                }
            } else {
                missing_items.push(format!("缺少 {}", ServerDefaults::WIN_ARGS_FILE));
            }

            if !server_dir
                .join(ServerDefaults::USER_JVM_ARGS_FILE)
                .is_file()
            {
                missing_items.push(format!("缺少 {}", ServerDefaults::USER_JVM_ARGS_FILE));
            }
            if !server_dir
                .join(ServerDefaults::START_SERVER_BAT_FILE)
                .is_file()
            {
                missing_items.push(format!("缺少 {}", ServerDefaults::START_SERVER_BAT_FILE));
            }
            if !server_dir.join(ServerDefaults::EULA_FILE).is_file() {
                missing_items.push(format!("缺少 {}", ServerDefaults::EULA_FILE));
            } else if !is_eula_accepted(server_dir) {
                missing_items.push("尚未同意 EULA（eula.txt 並非 eula=true）".to_owned());
            }
        } else {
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
            } else if !is_eula_accepted(server_dir) {
                warnings.push("尚未同意 EULA（eula.txt 並非 eula=true）".to_owned());
            }
        }

        ServerIntegrityReport {
            is_valid: missing_items.is_empty(),
            launch_target,
            missing_items,
            warnings,
        }
    }
}

/// 檢查 win_args.txt 內的 `-cp` / `-classpath` / `-p` / `--module-path` 參照 JAR 是否真實存在（Windows 僅以 `;` 分隔避免切斷 `C:\`）。
fn verify_win_args_classpath_jars(server_dir: &Path, content: &str) -> Vec<String> {
    let mut missing = Vec::new();
    let tokens = split_argfile_tokens(content);
    let mut i = 0usize;
    while i < tokens.len() {
        let tok = tokens[i].as_str();
        let is_cp_flag = matches!(
            tok,
            "-cp" | "-classpath" | "--class-path" | "-p" | "--module-path"
        );
        if is_cp_flag && i + 1 < tokens.len() {
            let value = tokens[i + 1].trim_matches(['"', '\'']);
            for entry in value.split(';') {
                let cleaned = entry.trim().trim_matches(['"', '\'']);
                if cleaned.is_empty() || !cleaned.to_ascii_lowercase().ends_with(".jar") {
                    continue;
                }
                let p = Path::new(cleaned);
                let resolved = if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    server_dir.join(cleaned)
                };
                if !resolved.is_file() {
                    missing.push(cleaned.to_owned());
                }
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    missing
}

fn split_argfile_tokens(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in content.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => cur.push(ch),
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// 檢查指定伺服器目錄內的 `eula.txt` 是否已明確同意（包含非註解之 `eula=true`）。
pub fn is_eula_accepted(server_dir: &Path) -> bool {
    let eula_path = server_dir.join(ServerDefaults::EULA_FILE);
    let Ok(bytes) = crate::fs::SafeFileSystem::read_bytes_bounded(&eula_path, 64 * 1024) else {
        return false;
    };
    let content = String::from_utf8_lossy(&bytes);
    content.lines().any(|raw| {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            return false;
        }
        if let Some((k, v)) = line.split_once('=') {
            k.trim().eq_ignore_ascii_case("eula") && v.trim().eq_ignore_ascii_case("true")
        } else {
            false
        }
    })
}

/// 偵測伺服器目錄內的啟動目標（JAR 檔名或 @libraries/.../win_args.txt）。
pub fn detect_launch_target(server_dir: &Path, loader: LoaderKind) -> Option<String> {
    let win_args_rel = if loader.descriptor().uses_win_args_library {
        find_win_args_file(server_dir, loader)
    } else {
        None
    };
    detect_launch_target_with_win_args(server_dir, loader, win_args_rel.as_deref())
}

fn detect_launch_target_with_win_args(
    server_dir: &Path,
    loader: LoaderKind,
    win_args_rel: Option<&str>,
) -> Option<String> {
    if loader.descriptor().uses_win_args_library
        && let Some(argfile) = win_args_rel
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
    jar_names.sort_unstable();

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
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    const MAX_DEPTH: usize = 16;

    let base = loader.layout().library_segments.iter().fold(
        server_dir.join(ServerDefaults::LIBRARIES_DIR),
        |acc, seg| acc.join(seg),
    );
    if !base.is_dir() || msm_win32::is_reparse_point(&base).unwrap_or(true) {
        return None;
    }
    let mut stack = vec![(base, 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                continue;
            }
            if meta.is_dir() {
                if depth < MAX_DEPTH {
                    stack.push((path, depth + 1));
                }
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
