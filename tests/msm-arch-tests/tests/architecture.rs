use std::fs;
use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("找不到 workspace 根目錄")
        .to_path_buf()
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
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
fn crate_src_directories_do_not_embed_cfg_test() {
    let root = workspace_root();
    let crates = [
        "msm-domain",
        "msm-core",
        "msm-win32",
        "msm-infra",
        "msm-app",
    ];
    for name in crates {
        let mut files = Vec::new();
        collect_rs_files(&root.join("crates").join(name).join("src"), &mut files);
        for file in files {
            let content = fs::read_to_string(&file).expect("讀取 .rs 檔失敗");
            assert!(
                !content.contains("#[cfg(test)]"),
                "{} 的 src/ 不得內嵌 #[cfg(test)]，請將測試放進該 crate 的 tests/",
                file.display()
            );
        }
    }
}

#[test]
fn crate_src_directories_do_not_shell_out_via_cmd_exe() {
    let root = workspace_root();
    let crates = [
        "msm-domain",
        "msm-core",
        "msm-win32",
        "msm-infra",
        "msm-app",
    ];
    for name in crates {
        let mut files = Vec::new();
        collect_rs_files(&root.join("crates").join(name).join("src"), &mut files);
        for file in files {
            let content = fs::read_to_string(&file).expect("讀取 .rs 檔失敗");
            let lower = content.to_ascii_lowercase();
            assert!(
                !lower.contains("cmd.exe /c") && !lower.contains("cmd /c"),
                "{} 禁止使用 cmd.exe /c 呼叫外部命令",
                file.display()
            );
        }
    }
}

fn collect_ps1_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_ps1_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("ps1") {
            out.push(path);
        }
    }
}

#[test]
fn powershell_scripts_use_utf8_with_bom_and_require_pwsh_7() {
    let scripts_dir = workspace_root().join("scripts");
    let mut files = Vec::new();
    collect_ps1_files(&scripts_dir, &mut files);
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
