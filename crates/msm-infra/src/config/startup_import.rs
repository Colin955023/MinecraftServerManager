use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use msm_core::{
    CONSOLE_UTF8_PROPERTY_PREFIXES as SKIP_ENCODING_PREFIXES, CoreError, CoreResult,
    JvmOptionPolicy, parse_memory_setting,
};
use msm_domain::{LoaderLayout, ServerDefaults};

use crate::config::SafeScriptValidator;
use crate::fs::SafeFileSystem;

const SCRIPT_EXTS: &[&str] = &["bat", "cmd", "ps1", "sh"];
const KNOWN_STARTUP_STEMS: &[&str] = &[
    "start",
    "run",
    "server",
    "launch",
    "startserver",
    "serverstart",
    "minecraft_server",
    "play",
];
const MAX_SCRIPT_BYTES: u64 = 256 * 1024;
const VALUE_TAKING_NON_JVM_FLAGS: &[&str] = &["-cp", "-classpath", "-p", "--module-path"];

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExtractedLaunchSettings {
    pub memory_max_mb: Option<u32>,
    pub memory_min_mb: Option<u32>,
    pub jvm_args: Vec<String>,
    pub matched_scripts: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScriptKind {
    Batch,
    PowerShell,
    Shell,
}

impl ScriptKind {
    fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "bat" | "cmd" => Some(Self::Batch),
            "ps1" => Some(Self::PowerShell),
            "sh" => Some(Self::Shell),
            _ => None,
        }
    }
}

pub fn analyze_server_startup_scripts(
    server_dir: &Path,
    launch_target: Option<&str>,
) -> ExtractedLaunchSettings {
    let mut out = ExtractedLaunchSettings::default();
    let mut seen_jvm: HashSet<String> = HashSet::new();

    let user_jvm_path = server_dir.join(ServerDefaults::USER_JVM_ARGS_FILE);
    if user_jvm_path.is_file()
        && !msm_win32::fs_handle::is_reparse_point(&user_jvm_path).unwrap_or(true)
        && let Ok(bytes) = SafeFileSystem::read_bytes_bounded(&user_jvm_path, MAX_SCRIPT_BYTES)
    {
        let text = String::from_utf8_lossy(&bytes);
        extract_from_user_jvm_args(&text, &mut out, &mut seen_jvm);
    }

    let Ok(entries) = fs::read_dir(server_dir) else {
        return out;
    };
    let mut candidates: Vec<(PathBuf, ScriptKind)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_file() {
                return None;
            }
            let kind = ScriptKind::from_path(&p)?;
            if msm_win32::fs_handle::is_reparse_point(&p).unwrap_or(true) {
                return None;
            }
            Some((p, kind))
        })
        .collect();
    candidates.sort_unstable_by(|(pa, _), (pb, _)| {
        script_priority(pa)
            .cmp(&script_priority(pb))
            .then_with(|| pa.file_name().cmp(&pb.file_name()))
    });

    let target_needle = launch_target.map(|t| {
        t.trim()
            .trim_start_matches('@')
            .trim_matches('"')
            .replace('\\', "/")
            .to_ascii_lowercase()
    });
    let target_file_name = target_needle
        .as_deref()
        .and_then(|s| s.rsplit('/').next())
        .map(str::to_owned);

    let mut extracted_max: Option<u32> = None;
    let mut extracted_min: Option<u32> = None;
    let mut script_jvm_args: Vec<String> = Vec::new();
    let mut script_jvm_seen: HashSet<String> = HashSet::new();
    let mut parsed_files: Vec<(PathBuf, String, Vec<String>, bool, bool)> = Vec::new();
    let mut matched_names: HashSet<String> = HashSet::new();

    for (path, kind) in candidates {
        let Ok(bytes) = SafeFileSystem::read_bytes_bounded(&path, MAX_SCRIPT_BYTES) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if file_name
            == format!(
                "{}.bak",
                ServerDefaults::START_SERVER_BAT_FILE.to_ascii_lowercase()
            )
        {
            continue;
        }
        let is_managed_start = file_name
            == ServerDefaults::START_SERVER_BAT_FILE.to_ascii_lowercase()
            && SafeScriptValidator::is_managed_start_script(&text);

        let logical_lines = preprocess_script(&text, kind);
        let mut matched_this_file = false;
        for line in &logical_lines {
            let line_for_tokens = line
                .trim_start()
                .strip_prefix("exec ")
                .unwrap_or(line.trim_start());
            let tokens = split_command_tokens(line_for_tokens);
            let Some(java_idx) = tokens.iter().position(|t| is_java_command_token(t)) else {
                continue;
            };
            let after_java = &tokens[java_idx + 1..];
            if !is_server_startup_invocation(
                after_java,
                target_needle.as_deref(),
                target_file_name.as_deref(),
            ) {
                continue;
            }
            matched_this_file = true;
            if is_managed_start {
                continue;
            }
            let mut line_min = None;
            let mut line_max = None;
            extract_from_java_tokens(
                after_java,
                &mut line_min,
                &mut line_max,
                &mut script_jvm_args,
                &mut script_jvm_seen,
            );
            if extracted_min.is_none() {
                extracted_min = line_min;
            }
            if extracted_max.is_none() {
                extracted_max = line_max;
            }
        }

        if matched_this_file && !is_managed_start {
            matched_names.insert(file_name.clone());
            out.matched_scripts.push(path.clone());
        }
        parsed_files.push((
            path,
            file_name,
            logical_lines,
            is_managed_start,
            matched_this_file,
        ));
    }

    if !matched_names.is_empty() {
        for (path, file_name, logical_lines, is_managed_start, matched_already) in parsed_files {
            if is_managed_start || matched_already {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !KNOWN_STARTUP_STEMS.contains(&stem.as_str()) {
                continue;
            }
            if is_wrapper_calling_any(&logical_lines, &matched_names, &file_name) {
                matched_names.insert(file_name);
                out.matched_scripts.push(path);
            }
        }
    }

    if extracted_max.is_some() {
        out.memory_max_mb = extracted_max;
    }
    if extracted_min.is_some() {
        out.memory_min_mb = extracted_min;
    }
    for arg in script_jvm_args {
        if seen_jvm.insert(arg.to_ascii_lowercase()) {
            out.jvm_args.push(arg);
        }
    }
    out
}

pub fn verify_and_cleanup_startup_scripts(
    server_dir: &Path,
    matched_scripts: &[PathBuf],
    expected_target: &str,
    expected_min_mb: u32,
    expected_max_mb: u32,
    expected_jvm_args: &[String],
    log_tag: &str,
) -> CoreResult<usize> {
    let stable_root = SafeFileSystem::resolve_stable_directory(server_dir, false)?;
    let start_bat = stable_root.join(ServerDefaults::START_SERVER_BAT_FILE);
    let bytes = SafeFileSystem::read_bytes_bounded(&start_bat, MAX_SCRIPT_BYTES)
        .map_err(|e| CoreError::io(format!("Failed to verify new start_server.bat: {e}")))?;
    let content = std::str::from_utf8(&bytes).map_err(|e| {
        CoreError::validation(format!("New start_server.bat is not valid UTF-8: {e}"))
    })?;

    if content.trim().is_empty() || !SafeScriptValidator::is_managed_start_script(content) {
        return Err(CoreError::validation(
            "New start_server.bat failed managed header verification; original startup scripts were preserved",
        ));
    }

    let expected_target_token = if let Some(stripped) = expected_target.strip_prefix('@') {
        format!("@\"{}\"", stripped.trim_matches('"'))
    } else {
        format!("\"{expected_target}\"")
    };
    if !content.contains(&expected_target_token) {
        return Err(CoreError::validation(format!(
            "New start_server.bat is missing expected launch target {expected_target_token}; original startup scripts were preserved"
        )));
    }
    let mut script_tokens: HashSet<String> = HashSet::new();
    for line in preprocess_script(content, ScriptKind::Batch) {
        for tok in split_command_tokens(&line) {
            script_tokens.insert(tok);
        }
    }
    if expected_min_mb > 0 && !script_tokens.contains(&format!("-Xms{expected_min_mb}M")) {
        return Err(CoreError::validation(format!(
            "New start_server.bat is missing expected minimum memory -Xms{expected_min_mb}M; original startup scripts were preserved"
        )));
    }
    if expected_max_mb > 0 && !script_tokens.contains(&format!("-Xmx{expected_max_mb}M")) {
        return Err(CoreError::validation(format!(
            "New start_server.bat is missing expected maximum memory -Xmx{expected_max_mb}M; original startup scripts were preserved"
        )));
    }
    for arg in expected_jvm_args {
        if !script_tokens.contains(arg) {
            return Err(CoreError::validation(format!(
                "New start_server.bat is missing expected JVM argument {arg}; original startup scripts were preserved"
            )));
        }
    }

    let mut removed = 0usize;
    let managed_lower = ServerDefaults::START_SERVER_BAT_FILE.to_ascii_lowercase();
    let managed_bak_lower = format!("{managed_lower}.bak");
    for path in matched_scripts {
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.eq_ignore_ascii_case(&managed_lower)
            || name.eq_ignore_ascii_case(&managed_bak_lower)
        {
            continue;
        }
        let ext_ok = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| SCRIPT_EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)));
        if !ext_ok || !path.is_file() {
            continue;
        }
        if msm_win32::fs_handle::is_reparse_point(path).unwrap_or(true) {
            continue;
        }
        let Ok(resolved) = SafeFileSystem::resolve_stable_path(path, false) else {
            continue;
        };
        if !SafeFileSystem::is_strict_descendant(&resolved, &stable_root) {
            continue;
        }
        match fs::remove_file(&resolved) {
            Ok(()) => {
                removed += 1;
                crate::AppLogger::info(
                    log_tag,
                    format!(
                        "Verified unified start_server.bat and removed legacy startup script: {name}"
                    ),
                );
            }
            Err(err) => {
                crate::AppLogger::warn_with_detail(
                    log_tag,
                    format!("Failed to remove legacy startup script: {name}"),
                    &err,
                );
            }
        }
    }
    Ok(removed)
}

fn script_priority(path: &Path) -> u8 {
    let lower = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if lower == ServerDefaults::START_SERVER_BAT_FILE.to_ascii_lowercase() {
        0
    } else if lower == ServerDefaults::RUN_BAT_FILE.to_ascii_lowercase() {
        1
    } else if lower.starts_with("start") || lower.starts_with("launch") || lower.starts_with("run")
    {
        2
    } else {
        3
    }
}

fn extract_from_user_jvm_args(
    text: &str,
    out: &mut ExtractedLaunchSettings,
    seen_jvm: &mut HashSet<String>,
) {
    let mut cleaned_lines = Vec::new();
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        cleaned_lines.push(trimmed);
    }
    let joined = cleaned_lines.join(" ");
    let tokens = split_command_tokens(&joined);
    extract_from_java_tokens(
        &tokens,
        &mut out.memory_min_mb,
        &mut out.memory_max_mb,
        &mut out.jvm_args,
        seen_jvm,
    );
}

fn extract_from_java_tokens(
    tokens: &[String],
    min_mb: &mut Option<u32>,
    max_mb: &mut Option<u32>,
    jvm_args: &mut Vec<String>,
    seen_jvm: &mut HashSet<String>,
) {
    let mut skip_next = false;
    for tok in tokens {
        if skip_next {
            skip_next = false;
            continue;
        }
        let trimmed = tok.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower == "-jar" {
            break;
        }
        if let Some(argfile) = trimmed.strip_prefix('@') {
            let argfile_lower = argfile.to_ascii_lowercase();
            if argfile_lower.contains("win_args.txt") || argfile_lower.contains("unix_args.txt") {
                break;
            }
            continue;
        }
        if VALUE_TAKING_NON_JVM_FLAGS.iter().any(|f| lower == *f) {
            skip_next = true;
            continue;
        }
        if let Some(mb) = parse_memory_setting(trimmed, "Xmx") {
            *max_mb = Some(mb);
            continue;
        }
        if let Some(mb) = parse_memory_setting(trimmed, "Xms") {
            *min_mb = Some(mb);
            continue;
        }
        if matches!(
            lower.as_str(),
            "nogui" | "--nogui" | "%*" | "$@" | "${@}" | "$args" | "pause"
        ) {
            continue;
        }
        if !trimmed.starts_with('-') {
            break;
        }
        if !is_extractable_jvm_flag(trimmed) {
            continue;
        }
        if SKIP_ENCODING_PREFIXES
            .iter()
            .any(|p| lower.starts_with(&p.to_ascii_lowercase()))
        {
            continue;
        }
        if JvmOptionPolicy::is_rejected_custom_argument(trimmed) {
            crate::AppLogger::warn(
                "import",
                format!(
                    "Skipped unsafe or unsupported JVM argument while importing startup script: {trimmed}"
                ),
            );
            continue;
        }
        if seen_jvm.insert(lower) {
            jvm_args.push(trimmed.to_owned());
        }
    }
}

fn is_extractable_jvm_flag(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    if lower.starts_with("-xmx") || lower.starts_with("-xms") {
        return false;
    }
    lower.starts_with("-xx:")
        || lower.starts_with("-d")
        || lower.starts_with("-x")
        || lower.starts_with("--add-")
        || lower.starts_with("--enable-")
        || lower.starts_with("--illegal-access=")
        || lower.starts_with("--sun-")
        || lower.starts_with("--show-")
        || lower == "-server"
}

fn is_java_command_token(token: &str) -> bool {
    let cleaned = token
        .trim()
        .trim_start_matches('&')
        .trim()
        .trim_matches(['"', '\'']);
    let base = cleaned.rsplit(['\\', '/']).next().unwrap_or(cleaned);
    SafeScriptValidator::is_java_executable_name(base)
}

fn is_server_startup_invocation(
    after_java: &[String],
    target_needle: Option<&str>,
    target_file_name: Option<&str>,
) -> bool {
    if after_java.is_empty() {
        return false;
    }
    let lowered: Vec<String> = after_java
        .iter()
        .map(|s| s.replace('\\', "/").to_ascii_lowercase())
        .collect();
    if lowered.iter().any(|t| {
        matches!(
            t.as_str(),
            "-version" | "--version" | "-help" | "--help" | "-showversion" | "--installserver"
        )
    }) {
        return false;
    }
    for tok in &lowered {
        let stripped = tok.trim_start_matches('@').trim_matches('"');
        if stripped.ends_with("win_args.txt")
            || stripped.ends_with("unix_args.txt")
            || stripped.ends_with("user_jvm_args.txt")
        {
            return true;
        }
        if let Some(needle) = target_needle
            && !needle.is_empty()
            && stripped.contains(needle)
        {
            return true;
        }
        if let Some(fname) = target_file_name
            && !fname.is_empty()
            && stripped.ends_with(fname)
        {
            return true;
        }
    }
    if let Some(jar_idx) = lowered.iter().position(|t| t == "-jar")
        && let Some(jar_tok) = lowered.get(jar_idx + 1)
    {
        let base = jar_tok.rsplit('/').next().unwrap_or(jar_tok);
        if base.ends_with(".jar")
            && (LoaderLayout::is_paper_jar_name(base)
                || LoaderLayout::is_vanilla_server_jar_name(base)
                || base.contains("fabric")
                || base.contains("quilt")
                || base.contains("forge")
                || base.contains("neoforge")
                || base.contains("purpur")
                || base.contains("spigot")
                || base.contains("minecraft_server")
                || base.contains("server"))
        {
            return true;
        }
    }
    false
}

fn preprocess_script(text: &str, kind: ScriptKind) -> Vec<String> {
    let text = if kind == ScriptKind::PowerShell {
        strip_ps_block_comments(text)
    } else {
        text.to_owned()
    };

    let cont_char = match kind {
        ScriptKind::Batch => '^',
        ScriptKind::PowerShell => '`',
        ScriptKind::Shell => '\\',
    };

    const MAX_EXPANDED_BYTES: usize = 64 * 1024;
    const MAX_TOTAL_VAR_BYTES: usize = 256 * 1024;

    let mut vars: HashMap<String, String> = HashMap::new();
    let mut total_var_bytes: usize = 0;
    let mut result = Vec::new();
    let mut pending = String::new();

    for raw_line in text.lines() {
        let trimmed_end = raw_line.trim_end_matches('\r');
        let trimmed = trimmed_end.trim();
        if pending.is_empty() {
            if trimmed.is_empty() || is_comment_line(trimmed, kind) {
                continue;
            }
        } else if is_comment_line(trimmed, kind) {
            continue;
        }

        let piece = trimmed.strip_suffix(cont_char);
        if let Some(without_cont) = piece {
            let segment = without_cont.trim_end();
            if pending
                .len()
                .saturating_add(segment.len())
                .saturating_add(1)
                <= MAX_EXPANDED_BYTES
            {
                pending.push_str(segment);
                pending.push(' ');
            }
            continue;
        }
        let logical = if pending.is_empty() {
            trimmed.to_owned()
        } else {
            if pending.len().saturating_add(trimmed.len()) <= MAX_EXPANDED_BYTES {
                pending.push_str(trimmed);
            }
            std::mem::take(&mut pending)
        };

        if let Some((k, v)) = parse_simple_var_assignment(&logical, kind) {
            let key = k.to_ascii_lowercase();
            let expanded = expand_vars(&v, &vars, kind, MAX_EXPANDED_BYTES);
            let old_len = vars.get(&key).map_or(0, String::len);
            let next_total = total_var_bytes
                .saturating_sub(old_len)
                .saturating_add(expanded.len());
            if next_total <= MAX_TOTAL_VAR_BYTES {
                total_var_bytes = next_total;
                vars.insert(key, expanded);
            }
            continue;
        }
        result.push(expand_vars(&logical, &vars, kind, MAX_EXPANDED_BYTES));
    }
    if !pending.trim().is_empty() {
        result.push(expand_vars(pending.trim(), &vars, kind, MAX_EXPANDED_BYTES));
    }
    result
}

fn strip_ps_block_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<#") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("#>") {
            rest = &after[end + 2..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn is_comment_line(trimmed: &str, kind: ScriptKind) -> bool {
    match kind {
        ScriptKind::Batch => {
            let t = trimmed.strip_prefix('@').unwrap_or(trimmed).trim_start();
            t.starts_with("::")
                || t.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("rem"))
                    && t.as_bytes().get(3).is_none_or(|b| b.is_ascii_whitespace())
        }
        ScriptKind::PowerShell | ScriptKind::Shell => trimmed.starts_with('#'),
    }
}

fn parse_simple_var_assignment(line: &str, kind: ScriptKind) -> Option<(String, String)> {
    match kind {
        ScriptKind::Batch => {
            let mut stripped = line.strip_prefix('@').unwrap_or(line).trim_start();
            if stripped
                .get(..3)
                .is_some_and(|p| p.eq_ignore_ascii_case("if "))
                && let Some(idx) = stripped.to_ascii_lowercase().find(" set ")
            {
                stripped = stripped[idx + 1..].trim_start();
            }
            let rest = stripped
                .get(..4)
                .filter(|p| p.eq_ignore_ascii_case("set "))
                .map(|_| stripped[4..].trim())?;
            if rest.starts_with("/p ") || rest.starts_with("/P ") {
                return None;
            }
            let inner = rest
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(rest);
            let (name, val) = inner.split_once('=')?;
            let name = name.trim();
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                return None;
            }
            Some((name.to_owned(), val.trim().trim_matches('"').to_owned()))
        }
        ScriptKind::PowerShell => {
            let rest = line.strip_prefix('$')?;
            let (name, val) = rest.split_once('=')?;
            let name = name.trim();
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                return None;
            }
            Some((
                name.to_owned(),
                val.trim().trim_matches(['"', '\'']).to_owned(),
            ))
        }
        ScriptKind::Shell => {
            let stripped = line.strip_prefix("export ").unwrap_or(line).trim_start();
            let (name, raw_val) = stripped.split_once('=')?;
            let name = name.trim();
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                return None;
            }
            let val = raw_val.trim().trim_matches(['"', '\'']);
            let normalized = if let Some(inner) = val
                .strip_prefix("${")
                .and_then(|s| s.strip_suffix('}'))
                .and_then(|s| s.split_once(":-").map(|(_, d)| d))
            {
                inner.trim().trim_matches(['"', '\'']).to_owned()
            } else if val.contains("command -v java") || val.contains("which java") {
                "java".to_owned()
            } else {
                val.to_owned()
            };
            Some((name.to_owned(), normalized))
        }
    }
}

fn is_wrapper_calling_any(
    logical_lines: &[String],
    matched_names: &HashSet<String>,
    self_name: &str,
) -> bool {
    for line in logical_lines {
        let lower = line.replace('\\', "/").to_ascii_lowercase();
        let mut tokens = lower.split_whitespace();
        let first_tok = tokens.next().unwrap_or("");
        let second_tok = tokens.next().unwrap_or("");
        let invokes_cmd_subcommand = matches!(first_tok, "cmd" | "cmd.exe") && second_tok == "/c";
        let invokes_script = lower.starts_with("call ")
            || lower.contains(" call ")
            || lower.contains("powershell")
            || lower.contains("pwsh")
            || lower.starts_with("bash ")
            || lower.starts_with("sh ")
            || lower.starts_with("./")
            || invokes_cmd_subcommand
            || lower.starts_with("start ");
        if !invokes_script {
            continue;
        }
        for target in matched_names {
            if target != self_name && lower.contains(target.as_str()) {
                return true;
            }
        }
    }
    false
}

fn expand_vars(
    line: &str,
    vars: &HashMap<String, String>,
    kind: ScriptKind,
    max_bytes: usize,
) -> String {
    if vars.is_empty() {
        return if line.len() <= max_bytes {
            line.to_owned()
        } else {
            let mut end = max_bytes;
            while end > 0 && !line.is_char_boundary(end) {
                end -= 1;
            }
            line[..end].to_owned()
        };
    }
    let mut out = String::with_capacity(line.len().min(max_bytes));
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && out.len() < max_bytes {
        match kind {
            ScriptKind::Batch => {
                let delim = bytes[i];
                if (delim == b'%' || delim == b'!')
                    && let Some(end_rel) = bytes[i + 1..].iter().position(|&b| b == delim)
                {
                    let name = &line[i + 1..i + 1 + end_rel];
                    if let Some(val) = vars.get(&name.to_ascii_lowercase()) {
                        if out.len().saturating_add(val.len()) > max_bytes {
                            break;
                        }
                        out.push_str(val);
                        i += end_rel + 2;
                        continue;
                    }
                }
            }
            ScriptKind::PowerShell | ScriptKind::Shell => {
                if bytes[i] == b'$' {
                    if bytes.get(i + 1) == Some(&b'{')
                        && let Some(end_rel) = bytes[i + 2..].iter().position(|&b| b == b'}')
                    {
                        let name = &line[i + 2..i + 2 + end_rel];
                        if let Some(val) = vars.get(&name.to_ascii_lowercase()) {
                            if out.len().saturating_add(val.len()) > max_bytes {
                                break;
                            }
                            out.push_str(val);
                            i += end_rel + 3;
                            continue;
                        }
                    } else {
                        let mut end = i + 1;
                        while end < bytes.len()
                            && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
                        {
                            end += 1;
                        }
                        if end > i + 1 {
                            let name = &line[i + 1..end];
                            if let Some(val) = vars.get(&name.to_ascii_lowercase()) {
                                if out.len().saturating_add(val.len()) > max_bytes {
                                    break;
                                }
                                out.push_str(val);
                                i = end;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        let ch = line[i..].chars().next().unwrap_or('\0');
        if out.len().saturating_add(ch.len_utf8()) > max_bytes {
            break;
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn split_command_tokens(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for c in line.chars() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else {
                current.push(c);
            }
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
            continue;
        }
        if c.is_whitespace() {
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
