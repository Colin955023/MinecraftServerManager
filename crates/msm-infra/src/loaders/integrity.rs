use std::fs;
use std::path::{Component, Path, PathBuf};

use msm_core::{CoreError, CoreResult};
use msm_domain::{LoaderKind, LoaderLayout, ServerDefaults};

use crate::fs::SafeFileSystem;
pub(crate) use crate::loaders::integrity_jar::{JarMetadata, read_jar_metadata};
use crate::loaders::integrity_jar::{
    is_safe_relative_subpath, normalize_lexical, path_starts_with_ci, read_launcher_property,
};
use crate::loaders::parsers::is_safe_version_token;

const MAX_ARGFILE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_PROPS_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerIntegrityReport {
    pub is_valid: bool,
    pub launch_target: Option<String>,
    pub missing_items: Vec<String>,
    pub warnings: Vec<String>,
}

pub struct ServerIntegrityService;

impl ServerIntegrityService {
    pub fn inspect(server_dir: &Path, loader: LoaderKind) -> ServerIntegrityReport {
        let mut missing_items = Vec::new();
        let mut warnings = Vec::new();

        if !server_dir.is_dir() {
            return ServerIntegrityReport {
                is_valid: false,
                launch_target: None,
                missing_items: vec!["Server root directory does not exist".to_owned()],
                warnings,
            };
        }

        let jar_names = list_root_jar_names(server_dir);
        let win_args_rel = if loader.descriptor().uses_win_args_library {
            find_win_args_file(server_dir, loader)
        } else {
            None
        };
        let launch_target =
            detect_launch_target_from_entries(&jar_names, loader, win_args_rel.as_deref());
        let mut uses_argfile = false;

        match loader {
            LoaderKind::Vanilla => {
                inspect_vanilla(
                    server_dir,
                    launch_target.as_deref(),
                    &mut missing_items,
                    &mut warnings,
                );
            }
            LoaderKind::Paper => {
                inspect_paper(
                    server_dir,
                    launch_target.as_deref(),
                    &mut missing_items,
                    &mut warnings,
                );
            }
            LoaderKind::Fabric => {
                inspect_fabric(
                    server_dir,
                    &jar_names,
                    launch_target.as_deref(),
                    &mut missing_items,
                    &mut warnings,
                );
            }
            LoaderKind::Quilt => {
                inspect_quilt(server_dir, &jar_names, &mut missing_items);
            }
            LoaderKind::Forge => {
                uses_argfile = inspect_forge(
                    server_dir,
                    &jar_names,
                    win_args_rel.as_deref(),
                    &mut missing_items,
                    &mut warnings,
                );
            }
            LoaderKind::NeoForge => {
                uses_argfile =
                    inspect_neoforge(server_dir, win_args_rel.as_deref(), &mut missing_items);
            }
            LoaderKind::Unknown => match launch_target.as_deref() {
                Some(target) if !target.starts_with('@') => {
                    if let Err(err) = read_jar_metadata(&server_dir.join(target)) {
                        missing_items.push(format!("{target}: {err}"));
                    }
                }
                None => {
                    missing_items.push("No valid server core JAR or argument file found".to_owned())
                }
                _ => {}
            },
        }

        if uses_argfile
            && !server_dir
                .join(ServerDefaults::USER_JVM_ARGS_FILE)
                .is_file()
        {
            warnings.push(format!("Missing {}", ServerDefaults::USER_JVM_ARGS_FILE));
        }
        if !server_dir
            .join(ServerDefaults::START_SERVER_BAT_FILE)
            .is_file()
        {
            warnings.push(format!("Missing {}", ServerDefaults::START_SERVER_BAT_FILE));
        }
        if !server_dir.join(ServerDefaults::EULA_FILE).is_file() {
            warnings.push(format!("{} not created yet", ServerDefaults::EULA_FILE));
        } else if !is_eula_accepted(server_dir) {
            warnings.push("EULA not accepted (eula.txt is not set to eula=true)".to_owned());
        }

        ServerIntegrityReport {
            is_valid: missing_items.is_empty(),
            launch_target,
            missing_items,
            warnings,
        }
    }
}

fn inspect_vanilla(
    server_dir: &Path,
    launch_target: Option<&str>,
    missing_items: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    let Some(jar_name) = launch_target else {
        missing_items
            .push("Vanilla core JAR not found (server.jar or minecraft_server*.jar)".to_owned());
        return;
    };
    let meta = match read_jar_metadata(&server_dir.join(jar_name)) {
        Ok(m) => m,
        Err(err) => {
            missing_items.push(format!("{jar_name}: {err}"));
            return;
        }
    };
    if meta.is_bundler() {
        verify_bundler_lists(server_dir, &meta, missing_items, warnings);
    } else if meta.main_class.is_none() {
        missing_items.push(format!(
            "{jar_name} is missing META-INF/MANIFEST.MF Main-Class"
        ));
    }
}

fn inspect_paper(
    server_dir: &Path,
    launch_target: Option<&str>,
    missing_items: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    let Some(jar_name) = launch_target else {
        missing_items.push("Paper core JAR not found (paper-*.jar or server.jar)".to_owned());
        return;
    };
    let meta = match read_jar_metadata(&server_dir.join(jar_name)) {
        Ok(m) => m,
        Err(err) => {
            missing_items.push(format!("{jar_name}: {err}"));
            return;
        }
    };
    if meta.is_bundler() {
        verify_bundler_lists(server_dir, &meta, missing_items, warnings);
    } else if meta.has_patch_properties {
        let cache_dir = server_dir.join("cache");
        if !cache_dir.is_dir() {
            warnings.push("Core files not yet extracted on first launch".to_owned());
        } else {
            let has_patched_or_mojang = fs::read_dir(&cache_dir).ok().is_some_and(|rd| {
                rd.flatten().any(|e| {
                    e.path().is_file()
                        && e.file_name().to_str().is_some_and(|n| {
                            let l = n.to_ascii_lowercase();
                            l.ends_with(".jar")
                                && (l.starts_with("patched_") || l.starts_with("mojang_"))
                        })
                })
            });
            if !has_patched_or_mojang {
                missing_items.push("cache/ is missing Paperclip patched/mojang JAR".to_owned());
            }
        }
    } else if meta.main_class.is_none() {
        missing_items.push(format!(
            "{jar_name} is missing META-INF/MANIFEST.MF Main-Class"
        ));
    }
}

fn inspect_fabric(
    server_dir: &Path,
    jar_names: &[String],
    launch_target: Option<&str>,
    missing_items: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    let exec_candidate = jar_names.iter().find(|n| {
        let lower = n.to_ascii_lowercase();
        lower == ServerDefaults::SERVER_JAR_FILE || lower.starts_with("fabric-server-mc.")
    });
    if let Some(exec_name) = exec_candidate
        && let Ok(meta) = read_jar_metadata(&server_dir.join(exec_name))
        && meta.is_fabric_executable_launcher()
    {
        let (Some(mc_ver), Some(loader_ver)) = (
            meta.fabric_game_version.as_deref(),
            meta.fabric_loader_version.as_deref(),
        ) else {
            return;
        };
        if !is_safe_version_token(mc_ver) || !is_safe_version_token(loader_ver) {
            missing_items.push(format!(
                "Invalid version string in install.properties inside {exec_name}"
            ));
            return;
        }
        let data_dir = server_dir.join(".fabric").join("server");
        if !data_dir.is_dir() {
            warnings.push("Core files not yet extracted on first launch".to_owned());
            return;
        }
        let vanilla_jar = data_dir.join(format!("{mc_ver}-server.jar"));
        let loader_jar = data_dir.join(format!(
            "fabric-loader-server-{loader_ver}-minecraft-{mc_ver}.jar"
        ));
        if !vanilla_jar.is_file() {
            missing_items.push(format!("Missing .fabric/server/{mc_ver}-server.jar"));
        }
        if !loader_jar.is_file() {
            missing_items.push(format!(
                "Missing .fabric/server/fabric-loader-server-{loader_ver}-minecraft-{mc_ver}.jar"
            ));
        } else {
            match read_jar_metadata(&loader_jar) {
                Ok(loader_meta) => {
                    let missing_cp = verify_manifest_classpath_jars(
                        server_dir,
                        &loader_jar,
                        &loader_meta.class_path,
                    );
                    push_missing_summary(
                        missing_items,
                        "Missing required Fabric libraries",
                        &missing_cp,
                    );
                }
                Err(err) => missing_items.push(format!("Corrupted Fabric launcher JAR: {err}")),
            }
        }
        return;
    }

    let launch_jar_name = LoaderKind::Fabric.layout().launcher_jar_file_name;
    let has_manual_jar = jar_names
        .iter()
        .any(|n| n.eq_ignore_ascii_case(launch_jar_name));
    if !has_manual_jar {
        if let Some(target) = launch_target {
            if let Err(err) = read_jar_metadata(&server_dir.join(target)) {
                missing_items.push(format!("{target}: {err}"));
            } else {
                missing_items.push(
                    "Missing Fabric launcher (fabric-server-launch.jar or launcher JAR with install.properties)".to_owned(),
                );
            }
        } else {
            missing_items.push("Fabric core launcher not found".to_owned());
        }
        return;
    }

    let launch_path = server_dir.join(launch_jar_name);
    match read_jar_metadata(&launch_path) {
        Ok(meta) => {
            if meta.main_class.is_none() {
                missing_items.push(format!(
                    "{launch_jar_name} is missing META-INF/MANIFEST.MF Main-Class"
                ));
            }
            let missing_cp =
                verify_manifest_classpath_jars(server_dir, &launch_path, &meta.class_path);
            push_missing_summary(
                missing_items,
                "Missing required Fabric libraries",
                &missing_cp,
            );
        }
        Err(err) => {
            missing_items.push(format!("{launch_jar_name}: {err}"));
        }
    }

    let lib_dir = join_library_segments(server_dir, LoaderKind::Fabric.layout().library_segments);
    if !lib_dir.is_dir() {
        missing_items.push(format!(
            "Missing library directory: {}",
            LoaderKind::Fabric.layout().library_relative_path()
        ));
    }

    let server_jar_rel =
        read_launcher_property(server_dir, "fabric-server-launcher.properties", "serverJar")
            .unwrap_or_else(|| ServerDefaults::SERVER_JAR_FILE.to_owned());
    verify_configured_vanilla_jar(server_dir, &server_jar_rel, "Fabric", missing_items);
}

fn inspect_quilt(server_dir: &Path, jar_names: &[String], missing_items: &mut Vec<String>) {
    let launch_jar_name = LoaderKind::Quilt.layout().launcher_jar_file_name;
    if !jar_names
        .iter()
        .any(|n| n.eq_ignore_ascii_case(launch_jar_name))
    {
        missing_items.push(format!("Quilt launcher not found: {launch_jar_name}"));
        return;
    }

    let launch_path = server_dir.join(launch_jar_name);
    match read_jar_metadata(&launch_path) {
        Ok(meta) => {
            if meta.main_class.is_none() {
                missing_items.push(format!(
                    "{launch_jar_name} is missing META-INF/MANIFEST.MF Main-Class"
                ));
            }
            let missing_cp =
                verify_manifest_classpath_jars(server_dir, &launch_path, &meta.class_path);
            push_missing_summary(
                missing_items,
                "Missing required Quilt libraries",
                &missing_cp,
            );
        }
        Err(err) => {
            missing_items.push(format!("{launch_jar_name}: {err}"));
        }
    }

    let lib_dir = join_library_segments(server_dir, LoaderKind::Quilt.layout().library_segments);
    if !lib_dir.is_dir() {
        missing_items.push(format!(
            "Missing library directory: {}",
            LoaderKind::Quilt.layout().library_relative_path()
        ));
    }

    let server_jar_rel =
        read_launcher_property(server_dir, "quilt-server-launcher.properties", "serverJar")
            .unwrap_or_else(|| ServerDefaults::SERVER_JAR_FILE.to_owned());
    verify_configured_vanilla_jar(server_dir, &server_jar_rel, "Quilt", missing_items);
}

fn inspect_forge(
    server_dir: &Path,
    jar_names: &[String],
    win_args_rel: Option<&str>,
    missing_items: &mut Vec<String>,
    warnings: &mut Vec<String>,
) -> bool {
    let forge_lib_dir =
        join_library_segments(server_dir, LoaderKind::Forge.layout().library_segments);

    if let Some(argfile_rel) = win_args_rel {
        if !forge_lib_dir.is_dir() {
            missing_items.push(format!(
                "Missing library directory: {}",
                LoaderKind::Forge.layout().library_relative_path()
            ));
        }
        inspect_argfile_server(server_dir, argfile_rel, missing_items, true);
        return true;
    }

    if let Some(shim_jar) = jar_names
        .iter()
        .find(|n| LoaderKind::Forge.layout().is_shim_jar_name(n))
    {
        if let Err(err) = read_jar_metadata(&server_dir.join(shim_jar)) {
            missing_items.push(format!("{shim_jar}: {err}"));
        }
        if !forge_lib_dir.is_dir() {
            missing_items.push(format!(
                "Missing library directory: {}",
                LoaderKind::Forge.layout().library_relative_path()
            ));
        }
        return false;
    }

    if let Some(legacy_jar) = jar_names
        .iter()
        .find(|n| LoaderKind::Forge.layout().is_launch_jar_name(n))
    {
        if let Err(err) = read_jar_metadata(&server_dir.join(legacy_jar)) {
            missing_items.push(format!("{legacy_jar}: {err}"));
        }
        if !server_dir.join(ServerDefaults::LIBRARIES_DIR).is_dir() {
            missing_items.push("Missing library directory: libraries/".to_owned());
        }
        let has_vanilla = jar_names
            .iter()
            .any(|n| LoaderLayout::is_vanilla_server_jar_name(n));
        if !has_vanilla {
            warnings.push(
                "Companion Vanilla server JAR not detected (minecraft_server*.jar or server.jar)"
                    .to_owned(),
            );
        }
        return false;
    }

    missing_items.push(
        "Forge core launch file not found (win_args.txt, shim.jar, or legacy forge-*.jar)"
            .to_owned(),
    );
    false
}

fn inspect_neoforge(
    server_dir: &Path,
    win_args_rel: Option<&str>,
    missing_items: &mut Vec<String>,
) -> bool {
    let Some(argfile_rel) = win_args_rel else {
        missing_items.push(
            "NeoForge win_args.txt not found (supports net/neoforged/neoforge and 1.20.1 net/neoforged/forge)".to_owned(),
        );
        return false;
    };
    let primary_lib =
        join_library_segments(server_dir, LoaderKind::NeoForge.layout().library_segments);
    let alt_lib = join_library_segments(
        server_dir,
        LoaderKind::NeoForge.layout().library_alt_segments,
    );
    if !primary_lib.is_dir() && !alt_lib.is_dir() {
        missing_items
            .push("Missing library directory: libraries/net/neoforged/neoforge".to_owned());
    }
    inspect_argfile_server(server_dir, argfile_rel, missing_items, false);
    true
}

fn inspect_argfile_server(
    server_dir: &Path,
    argfile_rel: &str,
    missing_items: &mut Vec<String>,
    check_shim_ref: bool,
) {
    let mc_server_lib = server_dir
        .join(ServerDefaults::LIBRARIES_DIR)
        .join("net")
        .join("minecraft")
        .join("server");
    if !mc_server_lib.is_dir() {
        missing_items.push("Missing libraries/net/minecraft/server".to_owned());
    }

    let argfile_path = server_dir.join(argfile_rel);
    match SafeFileSystem::read_bytes_bounded(&argfile_path, MAX_ARGFILE_BYTES)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
    {
        Ok(content) if !content.trim().is_empty() => {
            let missing_jars = verify_win_args_classpath_jars(server_dir, &content);
            push_missing_summary(
                missing_items,
                "Missing required library JARs",
                &missing_jars,
            );
            if check_shim_ref {
                for tok in split_argfile_tokens(&content) {
                    let trimmed = tok.trim_matches(['"', '\'']);
                    if trimmed.is_empty() || trimmed.starts_with('-') {
                        continue;
                    }
                    for part in trimmed.split(';') {
                        let cleaned = part.trim().trim_matches(['"', '\'']);
                        if cleaned.to_ascii_lowercase().ends_with("-shim.jar")
                            && !missing_jars.iter().any(|m| m == cleaned)
                        {
                            let p = Path::new(cleaned);
                            let raw_path = if p.is_absolute() {
                                p.to_path_buf()
                            } else {
                                server_dir.join(cleaned)
                            };
                            let safe_resolved = normalize_lexical(&raw_path)
                                .filter(|cand| path_starts_with_ci(cand, server_dir));
                            match safe_resolved {
                                Some(resolved) if resolved.is_file() => {}
                                _ => {
                                    missing_items.push(format!(
                                        "Missing shim JAR referenced by argfile: {cleaned}"
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
        _ => {
            missing_items.push(format!(
                "Argument file is empty or unreadable: {argfile_rel}"
            ));
        }
    }
}

fn verify_bundler_lists(
    server_dir: &Path,
    meta: &JarMetadata,
    missing_items: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    let versions_dir = server_dir.join("versions");
    let libraries_dir = server_dir.join(ServerDefaults::LIBRARIES_DIR);
    let cache_dir = server_dir.join("cache");
    let any_extracted = versions_dir.is_dir()
        || libraries_dir.is_dir()
        || (meta.download_context_file.is_some() && cache_dir.is_dir());

    if !any_extracted {
        warnings.push("Core files not yet extracted on first launch".to_owned());
        return;
    }

    let mut missing = Vec::new();
    for rel in &meta.versions_list {
        if !is_safe_relative_subpath(rel) {
            missing.push(format!("versions/{rel} (invalid path)"));
        } else if !versions_dir.join(rel).is_file() {
            missing.push(format!("versions/{rel}"));
        }
    }
    for rel in &meta.libraries_list {
        if !is_safe_relative_subpath(rel) {
            missing.push(format!("libraries/{rel} (invalid path)"));
        } else if !libraries_dir.join(rel).is_file() {
            missing.push(format!("libraries/{rel}"));
        }
    }
    if let Some(ctx_file) = meta.download_context_file.as_deref() {
        if !is_safe_relative_subpath(ctx_file) {
            missing.push(format!("cache/{ctx_file} (invalid path)"));
        } else if !cache_dir.join(ctx_file).is_file() {
            missing.push(format!("cache/{ctx_file}"));
        }
    }
    push_missing_summary(missing_items, "Missing bundler extracted files", &missing);
}

fn verify_configured_vanilla_jar(
    server_dir: &Path,
    rel_path: &str,
    loader_label: &str,
    missing_items: &mut Vec<String>,
) {
    if !is_safe_relative_subpath(rel_path) {
        missing_items.push(format!(
            "Invalid Vanilla JAR path configured for {loader_label}: {rel_path}"
        ));
    } else if !server_dir.join(rel_path).is_file() {
        missing_items.push(format!(
            "Missing companion Vanilla core for {loader_label}: {rel_path}"
        ));
    }
}

fn verify_manifest_classpath_jars(
    server_dir: &Path,
    jar_path: &Path,
    entries: &[String],
) -> Vec<String> {
    let Some(jar_parent) = jar_path.parent() else {
        return Vec::new();
    };
    let Some(norm_root) = normalize_lexical(server_dir) else {
        return Vec::new();
    };
    let mut missing = Vec::new();
    for raw in entries {
        let decoded = raw.replace("%20", " ");
        let trimmed = decoded.trim();
        if trimmed.is_empty() || !trimmed.to_ascii_lowercase().ends_with(".jar") {
            continue;
        }
        let candidate_rel = Path::new(trimmed);
        if candidate_rel.is_absolute()
            || candidate_rel
                .components()
                .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
        {
            missing.push(format!("{trimmed} (disallowed absolute path)"));
            continue;
        }
        let joined = jar_parent.join(candidate_rel);
        let Some(norm_target) = normalize_lexical(&joined) else {
            missing.push(format!("{trimmed} (invalid path)"));
            continue;
        };
        if !path_starts_with_ci(&norm_target, &norm_root) || norm_target == norm_root {
            missing.push(format!("{trimmed} (escapes server directory)"));
            continue;
        }
        if !norm_target.is_file() {
            missing.push(trimmed.to_owned());
        }
    }
    missing
}

fn push_missing_summary(missing_items: &mut Vec<String>, label: &str, entries: &[String]) {
    if entries.is_empty() {
        return;
    }
    let sample = entries
        .iter()
        .take(3)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    missing_items.push(format!("{label} ({}): {sample}", entries.len()));
}

fn join_library_segments(server_dir: &Path, segments: &[&str]) -> PathBuf {
    segments.iter().fold(
        server_dir.join(ServerDefaults::LIBRARIES_DIR),
        |acc, seg| acc.join(seg),
    )
}

fn list_root_jar_names(server_dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(server_dir) else {
        return Vec::new();
    };
    let mut jar_names = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.to_ascii_lowercase().ends_with(".jar") {
            jar_names.push(name.to_owned());
        }
    }
    jar_names.sort_unstable();
    jar_names
}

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
                let raw_path = if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    server_dir.join(cleaned)
                };
                let Some(resolved) = normalize_lexical(&raw_path)
                    .filter(|cand| path_starts_with_ci(cand, server_dir))
                else {
                    missing.push(format!("{cleaned} (path escapes server directory)"));
                    continue;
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

pub fn is_eula_accepted(server_dir: &Path) -> bool {
    let eula_path = server_dir.join(ServerDefaults::EULA_FILE);
    let Ok(bytes) = SafeFileSystem::read_bytes_bounded(&eula_path, MAX_PROPS_BYTES) else {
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

pub fn set_eula_accepted(server_dir: &Path, accepted: bool) -> CoreResult<()> {
    if !server_dir.is_dir() {
        return Err(CoreError::validation(
            "Server root directory does not exist",
        ));
    }
    let eula_path = server_dir.join(ServerDefaults::EULA_FILE);
    let next_line = if accepted { "eula=true" } else { "eula=false" };
    let content = match SafeFileSystem::read_bytes_bounded(&eula_path, MAX_PROPS_BYTES) {
        Ok(bytes) => {
            let existing = String::from_utf8_lossy(SafeFileSystem::strip_utf8_bom(&bytes));
            let mut replaced = false;
            let mut lines: Vec<String> = existing
                .lines()
                .map(|raw| {
                    let trimmed = raw.trim();
                    if !trimmed.is_empty()
                        && !trimmed.starts_with('#')
                        && let Some((k, _)) = trimmed.split_once('=')
                        && k.trim().eq_ignore_ascii_case("eula")
                    {
                        replaced = true;
                        next_line.to_owned()
                    } else {
                        raw.strip_suffix('\r').unwrap_or(raw).to_owned()
                    }
                })
                .collect();
            if !replaced {
                lines.push(next_line.to_owned());
            }
            format!("{}\r\n", lines.join("\r\n"))
        }
        Err(_) => format!("{next_line}\r\n"),
    };
    SafeFileSystem::write_atomic(&eula_path, content.as_bytes())
}

pub fn detect_launch_target(server_dir: &Path, loader: LoaderKind) -> Option<String> {
    let win_args_rel = if loader.descriptor().uses_win_args_library {
        find_win_args_file(server_dir, loader)
    } else {
        None
    };
    let jar_names = list_root_jar_names(server_dir);
    detect_launch_target_from_entries(&jar_names, loader, win_args_rel.as_deref())
}

fn detect_launch_target_from_entries(
    jar_names: &[String],
    loader: LoaderKind,
    win_args_rel: Option<&str>,
) -> Option<String> {
    if loader.descriptor().uses_win_args_library
        && let Some(argfile) = win_args_rel
    {
        return Some(format!("@{argfile}"));
    }

    let layout = loader.layout();
    if loader == LoaderKind::Forge
        && let Some(shim) = jar_names.iter().find(|n| layout.is_shim_jar_name(n))
    {
        return Some(shim.clone());
    }
    if !layout.launcher_jar_file_name.is_empty()
        && let Some(exact) = jar_names
            .iter()
            .find(|n| n.eq_ignore_ascii_case(layout.launcher_jar_file_name))
    {
        return Some(exact.clone());
    }
    if loader == LoaderKind::Fabric
        && let Some(exec) = jar_names
            .iter()
            .find(|n| n.to_ascii_lowercase().starts_with("fabric-server-mc."))
    {
        return Some(exec.clone());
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
    let layout = loader.layout();
    let mut candidates = vec![layout.library_segments];
    if !layout.library_alt_segments.is_empty() {
        candidates.push(layout.library_alt_segments);
    }
    for segments in candidates {
        let base = join_library_segments(server_dir, segments);
        if let Some(found) = scan_win_args_under(server_dir, &base) {
            return Some(found);
        }
    }
    None
}

fn scan_win_args_under(server_dir: &Path, base: &Path) -> Option<String> {
    use msm_win32::FILE_ATTRIBUTE_REPARSE_POINT;
    use std::os::windows::fs::MetadataExt;
    const MAX_DEPTH: usize = 16;

    if !base.is_dir() || msm_win32::is_reparse_point(base).unwrap_or(true) {
        return None;
    }
    let mut stack = vec![(base.to_path_buf(), 0usize)];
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
