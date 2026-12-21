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

    /// 驗證雙引號包住的批次檔 token（禁止換行、NUL、%、"）。
    pub fn validate_quoted_script_token(token: &str, label: &str) -> CoreResult<()> {
        if token.trim().is_empty() {
            return Err(CoreError::validation(format!("{label} 不可為空")));
        }
        if token
            .chars()
            .any(|c| matches!(c, '\r' | '\n' | '\0' | '%' | '"'))
        {
            return Err(CoreError::validation(format!(
                "{label} 包含不安全字元：{token}"
            )));
        }
        Ok(())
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
        SafeScriptValidator::validate_quoted_script_token(java_path, "Java 路徑")?;
        SafeScriptValidator::validate_quoted_script_token(launch_target, "啟動目標")?;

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
