use std::path::Path;

use msm_core::{CoreError, CoreResult, JvmOptionPolicy};
use msm_domain::{LoaderKind, ServerDefaults};

use crate::fs::SafeFileSystem;

const VALID_JAVA_EXES: &[&str] = &["java", "java.exe", "javaw", "javaw.exe"];

pub struct SafeScriptValidator;

impl SafeScriptValidator {
    pub fn is_java_executable_name(file_name: &str) -> bool {
        VALID_JAVA_EXES
            .iter()
            .any(|name| file_name.eq_ignore_ascii_case(name))
    }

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

    pub fn validate_jvm_args(args: &[String]) -> CoreResult<()> {
        for arg in args {
            if JvmOptionPolicy::is_rejected_custom_argument(arg) {
                return Err(CoreError::validation(format!(
                    "JVM argument failed security validation: {arg}"
                )));
            }
        }
        Ok(())
    }

    pub fn validate_java_command(java_path: &str) -> CoreResult<()> {
        let trimmed = java_path.trim();
        Self::validate_quoted_script_token(trimmed, "Java path")?;
        if Self::is_java_executable_name(trimmed) {
            return Ok(());
        }
        if !Self::is_local_drive_absolute_path(trimmed) {
            return Err(CoreError::validation(format!(
                "Java path must be a local drive absolute path: {trimmed}"
            )));
        }
        let path = Path::new(trimmed);
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            return Err(CoreError::validation(format!(
                "Invalid Java executable name: {trimmed}"
            )));
        };
        if !Self::is_java_executable_name(name) {
            return Err(CoreError::validation(format!(
                "Disallowed Java executable name: {name}"
            )));
        }
        if msm_win32::fs_handle::is_reparse_point(path).unwrap_or(false) {
            return Err(CoreError::validation(format!(
                "Refusing to use symlink or junction as Java path: {trimmed}"
            )));
        }
        Ok(())
    }

    pub fn validate_launch_target(server_dir: &Path, launch_target: &str) -> CoreResult<()> {
        let trimmed = launch_target.trim();
        Self::validate_quoted_script_token(trimmed, "Launch target")?;
        let rel_target = trimmed
            .strip_prefix('@')
            .map(|s| s.trim_matches('"'))
            .unwrap_or(trimmed);
        if rel_target.starts_with(r"\\") || rel_target.starts_with("//") {
            return Err(CoreError::validation(format!(
                "Launch target cannot use UNC or device paths: {launch_target}"
            )));
        }
        let clean_rel = SafeFileSystem::sanitize_relative_path(rel_target, false)?;
        if trimmed.starts_with('@') {
            let rel_str = clean_rel.to_string_lossy();
            Self::validate_java_argfile(server_dir, &rel_str)?;
        }
        Ok(())
    }

    pub fn validate_java_argfile(server_dir: &Path, rel_path: &str) -> CoreResult<()> {
        let stable_root = SafeFileSystem::resolve_stable_directory(server_dir, false)?;
        let resolved = SafeFileSystem::resolve_under_root(&stable_root, rel_path)?;
        if msm_win32::fs_handle::is_reparse_point(&resolved).unwrap_or(true) {
            return Err(CoreError::validation(format!(
                "Refusing to read symlink or invalid argfile: {rel_path}"
            )));
        }
        let bytes = SafeFileSystem::read_bytes_bounded(&resolved, 256 * 1024)?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|e| CoreError::validation(format!("argfile is not valid UTF-8: {e}")))?;

        let tokens = tokenize_java_argfile(text);
        let mut expect_path_value = false;
        for token in tokens {
            if expect_path_value {
                expect_path_value = false;
                if token.trim().is_empty() || token.starts_with('-') {
                    return Err(CoreError::validation(format!(
                        "argfile path option cannot be followed by empty value or flag: {token}"
                    )));
                }
                validate_argfile_path_list(&stable_root, &token)?;
                continue;
            }
            if JvmOptionPolicy::is_rejected_argfile_argument(&token) {
                return Err(CoreError::validation(format!(
                    "argfile contains unsafe JVM option: {token}"
                )));
            }
            if matches!(
                token.as_str(),
                "-jar" | "-cp" | "-classpath" | "--class-path" | "-p" | "--module-path"
            ) {
                expect_path_value = true;
            } else if let Some(val) = token
                .strip_prefix("--class-path=")
                .or_else(|| token.strip_prefix("--module-path="))
                .or_else(|| token.strip_prefix("-Djava.library.path="))
            {
                validate_argfile_path_list(&stable_root, val)?;
            }
        }
        if expect_path_value {
            return Err(CoreError::validation(
                "argfile path option is missing its path value",
            ));
        }
        Ok(())
    }

    pub fn validate_quoted_script_token(token: &str, label: &str) -> CoreResult<()> {
        if token.trim().is_empty() {
            return Err(CoreError::validation(format!("{label} cannot be empty")));
        }
        if token
            .chars()
            .any(|c| matches!(c, '\r' | '\n' | '\0' | '%' | '"'))
            || token.ends_with('\\')
        {
            return Err(CoreError::validation(format!(
                "{label} contains unsafe characters (newline, %, double quote, or trailing backslash): {token}"
            )));
        }
        Ok(())
    }

    pub fn is_managed_start_script(content: &str) -> bool {
        const HEADER: [&str; 3] = ["@echo off", "chcp 65001 > nul", "cd /d \"%~dp0\""];
        let mut lines = content.lines();
        HEADER
            .iter()
            .all(|expected| lines.next().is_some_and(|line| line.trim() == *expected))
    }
}

pub struct StartScriptParams<'a> {
    pub launch_target: &'a str,
    pub memory_max_mb: u32,
    pub memory_min_mb: u32,
    pub java_path: &'a str,
    pub jvm_args: &'a [String],
    pub loader: LoaderKind,
    pub java_major: Option<u32>,
}

pub struct StartScriptWriter;

impl StartScriptWriter {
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
    if arg
        .chars()
        .any(|c| matches!(c, '\x0B' | '\x0C') || c.is_whitespace())
    {
        format!("\"{arg}\"")
    } else {
        arg.to_owned()
    }
}

fn tokenize_java_argfile(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut has_token = false;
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
        if c == '#' && !has_token {
            for comment_ch in chars.by_ref() {
                if comment_ch == '\n' {
                    break;
                }
            }
            continue;
        }
        if c == '\'' || c == '"' {
            quote = Some(c);
            has_token = true;
            continue;
        }
        if c == '\x0B' || c.is_whitespace() {
            if has_token {
                tokens.push(std::mem::take(&mut current));
                has_token = false;
            }
            continue;
        }
        has_token = true;
        current.push(c);
    }
    if has_token {
        tokens.push(current);
    }
    tokens
}

fn validate_argfile_path_list(stable_root: &Path, raw_list: &str) -> CoreResult<()> {
    for part in raw_list.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        if part.starts_with(r"\\") || part.starts_with("//") {
            return Err(CoreError::validation(format!(
                "argfile path cannot point to UNC or device paths: {part}"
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
                "argfile path escapes server directory boundary: {part}"
            )));
        }
    }
    Ok(())
}
