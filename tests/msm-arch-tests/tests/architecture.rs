use std::fs;
use std::path::{Path, PathBuf};

const PROD_CRATES: &[&str] = &[
    "msm-domain",
    "msm-core",
    "msm-win32",
    "msm-infra",
    "msm-app",
];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("找不到 workspace 根目錄")
        .to_path_buf()
}

fn collect_files_by_ext(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files_by_ext(&path, ext, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some(ext) {
            out.push(path);
        }
    }
}

fn for_each_crate_src_rs(mut check: impl FnMut(&Path, &str)) {
    let root = workspace_root();
    for name in PROD_CRATES {
        let mut files = Vec::new();
        collect_files_by_ext(
            &root.join("crates").join(name).join("src"),
            "rs",
            &mut files,
        );
        for file in files {
            let content = fs::read_to_string(&file).expect("讀取 .rs 檔失敗");
            check(&file, &content);
        }
    }
}

fn relative_slash(path: &Path) -> String {
    path.strip_prefix(workspace_root())
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

#[test]
fn domain_has_no_internal_dependencies() {
    let cargo_toml = fs::read_to_string(workspace_root().join("crates/msm-domain/Cargo.toml"))
        .expect("讀取 msm-domain/Cargo.toml 失敗");
    for forbidden in ["msm-core", "msm-infra", "msm-win32", "msm-app"] {
        assert!(
            !cargo_toml.contains(forbidden),
            "msm-domain 不得依賴 {forbidden}"
        );
    }
}

#[test]
fn core_only_depends_on_domain() {
    let cargo_toml = fs::read_to_string(workspace_root().join("crates/msm-core/Cargo.toml"))
        .expect("讀取 msm-core/Cargo.toml 失敗");
    for forbidden in ["msm-infra", "msm-win32", "msm-app"] {
        assert!(
            !cargo_toml.contains(forbidden),
            "msm-core 不得依賴 {forbidden}"
        );
    }
}

#[test]
fn win32_and_infra_respect_layer_boundaries() {
    let root = workspace_root();
    let win32_toml = fs::read_to_string(root.join("crates/msm-win32/Cargo.toml"))
        .expect("讀取 msm-win32/Cargo.toml 失敗");
    for forbidden in ["msm-core", "msm-infra", "msm-app"] {
        assert!(
            !win32_toml.contains(forbidden),
            "msm-win32 不得依賴 {forbidden}"
        );
    }
    let infra_toml = fs::read_to_string(root.join("crates/msm-infra/Cargo.toml"))
        .expect("讀取 msm-infra/Cargo.toml 失敗");
    assert!(
        !infra_toml.contains("msm-app"),
        "msm-infra 不得依賴 msm-app"
    );
}

#[test]
fn crate_src_directories_do_not_embed_cfg_test() {
    for_each_crate_src_rs(|file, content| {
        assert!(
            !content.contains("#[cfg(test)]"),
            "{} 的 src/ 不得內嵌 #[cfg(test)]，請將測試放進該 crate 的 tests/",
            file.display()
        );
    });
}

#[test]
fn crate_src_directories_do_not_shell_out_via_cmd_exe() {
    for_each_crate_src_rs(|file, content| {
        let lower = content.to_ascii_lowercase();
        assert!(
            !lower.contains("cmd.exe /c") && !lower.contains("cmd /c"),
            "{} 禁止使用 cmd.exe /c 呼叫外部命令",
            file.display()
        );
    });
}

#[test]
fn crate_src_directories_avoid_redundant_cfg_windows() {
    for_each_crate_src_rs(|file, content| {
        assert!(
            !content.contains("#[cfg(windows)]") && !content.contains("#[cfg(not(windows))]"),
            "{} 不得包含冗餘的 #[cfg(windows)] 或無效的 #[cfg(not(windows))] 分支",
            file.display()
        );
    });
}

#[test]
fn reparse_point_constant_has_single_source() {
    for_each_crate_src_rs(|file, content| {
        let rel = relative_slash(file);
        if rel == "crates/msm-win32/src/fs_handle.rs" {
            return;
        }
        assert!(
            !content.contains("const FILE_ATTRIBUTE_REPARSE_POINT"),
            "{rel} 禁止重複定義 const FILE_ATTRIBUTE_REPARSE_POINT，請改用 msm_win32::FILE_ATTRIBUTE_REPARSE_POINT"
        );
    });
}

#[test]
fn crate_src_directories_do_not_call_zip_extract() {
    for_each_crate_src_rs(|file, content| {
        assert!(
            !content.contains(".extract(") && !content.contains("extract_unwrapped_root_dir("),
            "{} 禁止直接呼叫 ZipArchive::extract（請改用 SafeZipArchive）",
            file.display()
        );
    });
}

#[test]
fn app_src_does_not_duplicate_atomic_flag_guards() {
    for_each_crate_src_rs(|file, content| {
        let rel = relative_slash(file);
        if !rel.starts_with("crates/msm-app/src/") || rel == "crates/msm-app/src/ui_task.rs" {
            return;
        }
        for forbidden in [
            "struct AtomicFlagGuard",
            "struct ResetFlag",
            "struct ResetQueueFlag",
        ] {
            assert!(
                !content.contains(forbidden),
                "{rel} 禁止重複定義 {forbidden}，請統一使用 ui_task::AtomicFlagGuard"
            );
        }
    });
}

#[test]
fn powershell_scripts_use_utf8_with_bom_and_require_pwsh_7() {
    let scripts_dir = workspace_root().join("scripts");
    let mut files = Vec::new();
    collect_files_by_ext(&scripts_dir, "ps1", &mut files);
    for path in files {
        let bytes = fs::read(&path).expect("讀取 .ps1 腳本失敗");
        assert!(
            bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
            "{} 必須存成 UTF-8 with BOM",
            path.display()
        );
        let text = String::from_utf8_lossy(&bytes[3..]);
        assert!(
            text.lines()
                .next()
                .is_some_and(|line| line.trim() == "#Requires -Version 7.1"),
            "{} 第一行必須宣告 #Requires -Version 7.1",
            path.display()
        );
    }
}

fn contains_cjk_ideograph(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}'))
}

#[test]
fn r15_i18n_no_unmanaged_cjk() {
    let root = workspace_root();

    // 1. All .slint files except strings.slint must not contain unmanaged CJK characters.
    let mut slint_files = Vec::new();
    collect_files_by_ext(&root.join("crates/msm-app/ui"), "slint", &mut slint_files);
    for file in slint_files {
        let rel = relative_slash(&file);
        if rel == "crates/msm-app/ui/strings.slint" {
            continue;
        }
        let content = fs::read_to_string(&file).expect("Failed to read .slint file");
        assert!(
            !contains_cjk_ideograph(&content),
            "R15 violation: {rel} must not contain unmanaged CJK characters; move UI text to crates/msm-app/ui/strings.slint"
        );
    }

    // 2. msm-win32 and msm-domain sources must not contain unmanaged CJK characters.
    for crate_name in ["msm-win32", "msm-domain"] {
        let mut rs_files = Vec::new();
        collect_files_by_ext(
            &root.join("crates").join(crate_name).join("src"),
            "rs",
            &mut rs_files,
        );
        for file in rs_files {
            let rel = relative_slash(&file);
            let content = fs::read_to_string(&file).expect("Failed to read .rs file");
            assert!(
                !contains_cjk_ideograph(&content),
                "R15 violation: {rel} must not contain unmanaged CJK characters"
            );
        }
    }

    // 3. msm-core sources may contain CJK only in the bilingual metadata allowlist.
    const CORE_BILINGUAL_ALLOWLIST: &[&str] = &[
        "crates/msm-core/src/properties_metadata.rs",
        "crates/msm-core/src/properties_codec.rs",
        "crates/msm-core/src/jvm_policy.rs",
    ];
    let mut core_files = Vec::new();
    collect_files_by_ext(&root.join("crates/msm-core/src"), "rs", &mut core_files);
    for file in core_files {
        let rel = relative_slash(&file);
        if CORE_BILINGUAL_ALLOWLIST.contains(&rel.as_str()) {
            continue;
        }
        let content = fs::read_to_string(&file).expect("Failed to read .rs file");
        assert!(
            !contains_cjk_ideograph(&content),
            "R15 violation: {rel} must not contain unmanaged CJK characters outside the bilingual metadata allowlist"
        );
    }

    // 4. msm-infra sources must not contain unmanaged CJK characters outside the explicit bilingual allowlist.
    const INFRA_BILINGUAL_ALLOWLIST: &[&str] = &[
        "crates/msm-infra/src/network.rs",
        "crates/msm-infra/src/mods/exporter.rs",
        "crates/msm-infra/src/updater/service.rs",
        "crates/msm-infra/src/java/winget.rs",
    ];
    let mut infra_files = Vec::new();
    collect_files_by_ext(&root.join("crates/msm-infra/src"), "rs", &mut infra_files);
    for file in infra_files {
        let rel = relative_slash(&file);
        if INFRA_BILINGUAL_ALLOWLIST.contains(&rel.as_str()) {
            continue;
        }
        let content = fs::read_to_string(&file).expect("Failed to read .rs file");
        assert!(
            !contains_cjk_ideograph(&content),
            "R15 violation: {rel} must not contain unmanaged CJK characters outside the msm-infra bilingual allowlist"
        );
    }
}
