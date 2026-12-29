//! start_server.bat 與 user_jvm_args.txt 安全生成與驗證。

use std::path::Path;

use msm_core::{CoreError, CoreResult, JvmOptionPolicy};
use msm_domain::{LoaderKind, ServerDefaults};

use crate::fs::SafeFileSystem;

const VALID_JAVA_EXES: &[&str] = &["java", "java.exe", "javaw", "javaw.exe"];

/// 啟動腳本與 Java 路徑安全驗證器。
pub struct SafeScriptValidator;

impl SafeScriptValidator {
    /// 判斷純檔名是否為允許的 Java 執行檔名稱。
    pub fn is_java_executable_name(file_name: &str) -> bool {
        VALID_JAVA_EXES
            .iter()
            .any(|name| file_name.eq_ignore_ascii_case(name))
    }

    /// 僅允許標準本機磁碟機絕對路徑（例如 C:\...），拒絕 UNC 與裝置路徑。
    pub fn is_local_drive_absolute_path(path: &str) -> bool {
        let bytes = path.as_bytes();
        if bytes.len() < 3 {
            return false;
        }
        if path.starts_with(r"\\") || path.starts_with("//") {
            return false;
        }
        bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/')
    }

    /// 驗證單一 JVM 參數清單不包含命令執行選項或批次特殊字元。
    pub fn validate_jvm_args(args: &[String]) -> CoreResult<()> {
        for arg in args {
            if JvmOptionPolicy::is_rejected_custom_argument(arg) {
                return Err(CoreError::validation(format!(
                    "JVM 參數未通過安全性檢查：{arg}"
                )));
            }
        }
        Ok(())
    }

    /// 驗證 JVM 啟動命令本身：接受純指令名稱（如 `java.exe`），否則必須為本機磁碟絕對路徑且檔名符合白名單。
    pub fn validate_java_command(java_path: &str) -> CoreResult<()> {
        let trimmed = java_path.trim();
        Self::validate_quoted_script_token(trimmed, "Java 路徑")?;
        if Self::is_java_executable_name(trimmed) {
            return Ok(());
        }
        if !Self::is_local_drive_absolute_path(trimmed) {
            return Err(CoreError::validation(format!(
                "Java 路徑必須為本機磁碟絕對路徑：{trimmed}"
            )));
        }
        let path = Path::new(trimmed);
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            return Err(CoreError::validation(format!(
                "Java 執行檔名稱無效：{trimmed}"
            )));
        };
        if !Self::is_java_executable_name(name) {
            return Err(CoreError::validation(format!(
                "不允許的 Java 執行檔名稱：{name}"
            )));
        }
        if msm_win32::fs_handle::is_reparse_point(path).unwrap_or(false) {
            return Err(CoreError::validation(format!(
                "拒絕使用符號連結或 Junction 作為 Java 路徑：{trimmed}"
            )));
        }
        Ok(())
    }

    /// 驗證啟動目標（`server.jar` 或 `@libraries/.../win_args.txt`）：
    /// 拒絕 UNC、裝置路徑、`..` 穿越，並展開驗證 `@argfile` 內的所有參數與路徑邊界。
    pub fn validate_launch_target(server_dir: &Path, launch_target: &str) -> CoreResult<()> {
        let trimmed = launch_target.trim();
        Self::validate_quoted_script_token(trimmed, "啟動目標")?;
        let rel_target = trimmed
            .strip_prefix('@')
            .map(|s| s.trim_matches('"'))
            .unwrap_or(trimmed);
        if rel_target.starts_with(r"\\") || rel_target.starts_with("//") {
            return Err(CoreError::validation(format!(
                "啟動目標禁止使用 UNC 或裝置路徑：{launch_target}"
            )));
        }
        let clean_rel = SafeFileSystem::sanitize_relative_path(rel_target, false)?;
        if trimmed.starts_with('@') {
            let rel_str = clean_rel.to_string_lossy();
            Self::validate_java_argfile(server_dir, &rel_str)?;
        }
        Ok(())
    }

    /// 展開並驗證 Java `@argfile`（明確將 `\x0B` 垂直定位字元視為空白分隔符，避免解析脫鉤）。
    pub fn validate_java_argfile(server_dir: &Path, rel_path: &str) -> CoreResult<()> {
        let stable_root = SafeFileSystem::resolve_stable_directory(server_dir, false)?;
        let resolved = SafeFileSystem::resolve_under_root(&stable_root, rel_path)?;
        if msm_win32::fs_handle::is_reparse_point(&resolved).unwrap_or(true) {
            return Err(CoreError::validation(format!(
                "拒絕讀取符號連結或無效的 argfile：{rel_path}"
            )));
        }
        let bytes = SafeFileSystem::read_bytes_bounded(&resolved, 256 * 1024)?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|e| CoreError::validation(format!("argfile 非有效 UTF-8：{e}")))?;

        let tokens = tokenize_java_argfile(text);
        let mut expect_path_value = false;
        for token in tokens {
            if expect_path_value {
                expect_path_value = false;
                validate_argfile_path_list(&stable_root, &token)?;
                continue;
            }
            if JvmOptionPolicy::is_rejected_argfile_argument(&token) {
                return Err(CoreError::validation(format!(
                    "argfile 包含不安全的 JVM 選項：{token}"
                )));
            }
            if matches!(
                token.as_str(),
                "-jar" | "-cp" | "-classpath" | "-p" | "--module-path"
            ) {
                expect_path_value = true;
            } else if let Some(val) = token
                .strip_prefix("--module-path=")
                .or_else(|| token.strip_prefix("-Djava.library.path="))
            {
                validate_argfile_path_list(&stable_root, val)?;
            }
        }
        Ok(())
    }

    /// 驗證雙引號包住的批次檔 token（禁止換行、NUL、%、"）。
    pub fn validate_quoted_script_token(token: &str, label: &str) -> CoreResult<()> {
        if token.trim().is_empty() {
            return Err(CoreError::validation(format!("{label} 不可為空")));
        }
        if token
            .chars()
            .any(|c| matches!(c, '\r' | '\n' | '\0' | '%' | '"'))
            || token.ends_with('\\')
        {
            return Err(CoreError::validation(format!(
                "{label} 包含不安全字元（含換行、%、雙引號或結尾反斜線）：{token}"
            )));
        }
        Ok(())
    }

    /// 判斷既有 `start_server.bat` 是否為本程式產生的受管格式（依固定表頭辨識）。
    pub fn is_managed_start_script(content: &str) -> bool {
        const HEADER: [&str; 3] = ["@echo off", "chcp 65001 > nul", "cd /d \"%~dp0\""];
        let mut lines = content.lines();
        HEADER
            .iter()
            .all(|expected| lines.next().is_some_and(|line| line.trim() == *expected))
    }
}

/// `start_server.bat` 產生參數。
pub struct StartScriptParams<'a> {
    pub launch_target: &'a str,
    pub memory_max_mb: u32,
    pub memory_min_mb: u32,
    pub java_path: &'a str,
    pub jvm_args: &'a [String],
    pub loader: LoaderKind,
    pub java_major: Option<u32>,
}

/// 統一規範之 start_server.bat 與 user_jvm_args.txt 寫入器。
pub struct StartScriptWriter;

impl StartScriptWriter {
    /// 產生 start_server.bat（與直接啟動共用安全檢查邏輯）。
    pub fn write_start_bat(server_dir: &Path, params: &StartScriptParams<'_>) -> CoreResult<()> {
        let StartScriptParams {
            launch_target,
            memory_max_mb,
            memory_min_mb,
            java_path,
            jvm_args,
            loader,
            java_major,
        } = *params;
        SafeScriptValidator::validate_jvm_args(jvm_args)?;
        SafeScriptValidator::validate_java_command(java_path)?;
        SafeScriptValidator::validate_launch_target(server_dir, launch_target)?;

        let mut tokens = Vec::new();
        if !JvmOptionPolicy::has_gc_option(jvm_args) {
            tokens.extend(JvmOptionPolicy::recommend_gc_args(
                memory_max_mb,
                java_major,
                loader,
                Some(jvm_args),
            ));
        }
        tokens.extend(jvm_args.iter().cloned());
        JvmOptionPolicy::add_utf8_encoding_args(&mut tokens, jvm_args);
        if memory_min_mb > 0 {
            tokens.push(format!("-Xms{memory_min_mb}M"));
        }
        if memory_max_mb > 0 {
            tokens.push(format!("-Xmx{memory_max_mb}M"));
        }

        let target_arg = if let Some(stripped) = launch_target.strip_prefix('@') {
            let clean = stripped.trim_matches('"');
            format!("@\"{clean}\"")
        } else {
            tokens.push("-jar".to_owned());
            format!("\"{launch_target}\"")
        };

        let formatted_tokens: Vec<String> =
            tokens.into_iter().map(|t| format_batch_arg(&t)).collect();
        let nogui = if loader.descriptor().uses_double_dash_nogui {
            "--nogui"
        } else {
            "nogui"
        };

        let content = format!(
            "@echo off\r\nchcp 65001 > nul\r\ncd /d \"%~dp0\"\r\n\r\n\"{java_path}\" {} {target_arg} {nogui} %*\r\n",
            formatted_tokens.join(" ")
        );
        let script_path = server_dir.join(ServerDefaults::START_SERVER_BAT_FILE);
        SafeFileSystem::write_atomic(&script_path, content.as_bytes())
    }

    /// 產生 Forge / NeoForge 使用的 user_jvm_args.txt。
    pub fn write_user_jvm_args(
        server_dir: &Path,
        memory_max_mb: u32,
        memory_min_mb: Option<u32>,
        jvm_args: &[String],
        loader: LoaderKind,
        java_major: Option<u32>,
    ) -> CoreResult<()> {
        SafeScriptValidator::validate_jvm_args(jvm_args)?;
        let mut lines = Vec::new();
        if !JvmOptionPolicy::has_gc_option(jvm_args) {
            lines.extend(JvmOptionPolicy::recommend_gc_args(
                memory_max_mb,
                java_major,
                loader,
                Some(jvm_args),
            ));
        }
        lines.extend(jvm_args.iter().map(|a| format_batch_arg(a)));
        if let Some(min_mb) = memory_min_mb
            && min_mb > 0
        {
            lines.push(format!("-Xms{min_mb}M"));
        }
        if memory_max_mb > 0 {
            lines.push(format!("-Xmx{memory_max_mb}M"));
        }
        let content = format!("{}\r\n", lines.join("\r\n"));
        let path = server_dir.join(ServerDefaults::USER_JVM_ARGS_FILE);
        SafeFileSystem::write_atomic(&path, content.as_bytes())
    }
}

fn format_batch_arg(arg: &str) -> String {
    if arg.contains([' ', '\t']) {
        format!("\"{arg}\"")
    } else {
        arg.to_owned()
    }
}

/// 依 OpenJDK `args.c` 規則拆解 `@argfile`（明確將 `\x0B` 垂直定位字元視為空白分隔符）。
fn tokenize_java_argfile(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else if c == '\\'
                && let Some(&next) = chars.peek()
            {
                let _ = chars.next();
                match next {
                    'n' => current.push('\n'),
                    'r' => current.push('\r'),
                    't' => current.push('\t'),
                    other => current.push(other),
                }
            } else {
                current.push(c);
            }
            continue;
        }
        if c == '#' && current.is_empty() {
            for comment_ch in chars.by_ref() {
                if comment_ch == '\n' {
                    break;
                }
            }
            continue;
        }
        if c == '\'' || c == '"' {
            quote = Some(c);
            continue;
        }
        if c == '\x0B' || c.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            continue;
        }
        current.push(c);
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn validate_argfile_path_list(stable_root: &Path, raw_list: &str) -> CoreResult<()> {
    for part in raw_list.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        if part.starts_with(r"\\") || part.starts_with("//") {
            return Err(CoreError::validation(format!(
                "argfile 路徑禁止指向 UNC 或裝置路徑：{part}"
            )));
        }
        let candidate = Path::new(part);
        let resolved = if candidate.is_absolute() {
            SafeFileSystem::resolve_stable_path(candidate, false)?
        } else {
            SafeFileSystem::resolve_under_root(stable_root, part)?
        };
        if !SafeFileSystem::is_same_or_descendant(&resolved, stable_root) {
            return Err(CoreError::validation(format!(
                "argfile 路徑超出伺服器目錄邊界：{part}"
            )));
        }
    }
    Ok(())
}
