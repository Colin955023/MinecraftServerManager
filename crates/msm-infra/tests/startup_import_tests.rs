use std::fs;
use std::path::PathBuf;

use msm_domain::{LoaderKind, ServerDefaults, ServerName};
use msm_infra::config::{
    StartScriptParams, StartScriptWriter, analyze_server_startup_scripts,
    verify_and_cleanup_startup_scripts,
};
use msm_infra::servers::ServerImportWorkflow;

mod common;

fn make_temp_dir(label: &str) -> PathBuf {
    common::make_temp_dir("msm_startup_import", label)
}

#[test]
fn analyzes_scripts_skips_comments_converts_units_and_keeps_helper_scripts() {
    let dir = make_temp_dir("analyze");
    fs::write(dir.join("server.jar"), b"fake").expect("write server.jar");

    // 註解行含 # -Xmx4G 不應被當成實際設定
    fs::write(
        dir.join(ServerDefaults::USER_JVM_ARGS_FILE),
        "# -Xmx4G\r\n# Example comment\r\n-XX:+ParallelRefProcEnabled\r\n",
    )
    .expect("write user_jvm_args");

    // 非啟動輔助腳本（含檔名以 start 開頭但並非啟動伺服器）
    fs::write(
        dir.join("backup.bat"),
        "@echo off\r\necho backing up world\r\n",
    )
    .expect("write backup.bat");
    fs::write(
        dir.join("start_backup.cmd"),
        "@echo off\r\njava -version\r\n",
    )
    .expect("write start_backup.cmd");
    fs::write(
        dir.join("update.ps1"),
        "# update helper\nWrite-Host 'checking'\n",
    )
    .expect("write update.ps1");

    // 真正的啟動腳本（含註解、簡單變數、續行、G/M 單位與危險參數）
    fs::write(
        dir.join("launch_my_pack.bat"),
        concat!(
            "@echo off\r\n",
            "REM -Xmx16G\r\n",
            ":: -Xms8G\r\n",
            "set \"MAX_RAM=6G\"\r\n",
            "java -Xms2048m -Xmx%MAX_RAM% ^\r\n",
            "  -XX:+UseG1GC -Dfml.readTimeout=120 -javaagent:evil.jar ^\r\n",
            "  -jar server.jar nogui\r\n",
        ),
    )
    .expect("write launch_my_pack.bat");

    let extracted = analyze_server_startup_scripts(&dir, Some("server.jar"));
    assert_eq!(extracted.memory_max_mb, Some(6144));
    assert_eq!(extracted.memory_min_mb, Some(2048));
    assert!(extracted.jvm_args.contains(&"-XX:+UseG1GC".to_owned()));
    assert!(
        extracted
            .jvm_args
            .contains(&"-Dfml.readTimeout=120".to_owned())
    );
    assert!(
        extracted
            .jvm_args
            .contains(&"-XX:+ParallelRefProcEnabled".to_owned())
    );
    assert!(
        !extracted
            .jvm_args
            .iter()
            .any(|a| a.to_ascii_lowercase().contains("javaagent"))
    );
    assert_eq!(extracted.matched_scripts.len(), 1);
    assert_eq!(
        extracted.matched_scripts[0]
            .file_name()
            .and_then(|s| s.to_str()),
        Some("launch_my_pack.bat")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parses_k_unit_in_shell_and_ps1_continuations() {
    let dir = make_temp_dir("sh_ps1");
    fs::write(dir.join("paper-1.21.4.jar"), b"fake").expect("write paper jar");
    fs::write(
        dir.join("custom_run.sh"),
        "#!/bin/sh\n# -Xmx99G\nMEM=\"4194304K\"\njava -Xmx${MEM} \\\n  -XX:+UseZGC -jar paper-1.21.4.jar --nogui\n",
    )
    .expect("write custom_run.sh");

    let extracted = analyze_server_startup_scripts(&dir, Some("paper-1.21.4.jar"));
    assert_eq!(extracted.memory_max_mb, Some(4096));
    assert!(extracted.jvm_args.contains(&"-XX:+UseZGC".to_owned()));
    assert_eq!(extracted.matched_scripts.len(), 1);

    // 驗證失敗時不可刪除原始啟動腳本
    StartScriptWriter::write_start_bat(
        &dir,
        &StartScriptParams {
            launch_target: "paper-1.21.4.jar",
            memory_max_mb: 4096,
            memory_min_mb: 1024,
            java_path: "java.exe",
            jvm_args: &extracted.jvm_args,
            loader: LoaderKind::Paper,
            java_major: Some(21),
        },
    )
    .expect("write managed bat");

    let bad_verify = verify_and_cleanup_startup_scripts(
        &dir,
        &extracted.matched_scripts,
        "paper-1.21.4.jar",
        1024,
        4096,
        &["-DMissingFlag=true".to_owned()],
        "import",
    );
    assert!(bad_verify.is_err());
    assert!(dir.join("custom_run.sh").is_file());

    // 驗證成功後才會移除原始啟動腳本
    let removed = verify_and_cleanup_startup_scripts(
        &dir,
        &extracted.matched_scripts,
        "paper-1.21.4.jar",
        1024,
        4096,
        &extracted.jvm_args,
        "create",
    )
    .expect("verify and cleanup");
    assert_eq!(removed, 1);
    assert!(!dir.join("custom_run.sh").exists());
    assert!(dir.join("start_server.bat").is_file());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parses_ps1_startup_script_with_block_comments_backtick_continuation_and_var() {
    let dir = make_temp_dir("ps1_startup");
    fs::write(dir.join("paper-1.21.4.jar"), b"fake").expect("write paper jar");
    fs::write(
        dir.join("launch.ps1"),
        concat!(
            "<#\n",
            "java -Xmx99G -jar fake.jar\n",
            "#>\n",
            "# -Xms32G\n",
            "$ram = \"6G\"\n",
            "& \"java.exe\" -Xms2048M -Xmx$ram `\n",
            "  -XX:+UseG1GC `\n",
            "  -jar paper-1.21.4.jar nogui\n",
        ),
    )
    .expect("write launch.ps1");

    let extracted = analyze_server_startup_scripts(&dir, Some("paper-1.21.4.jar"));
    assert_eq!(extracted.memory_max_mb, Some(6144));
    assert_eq!(extracted.memory_min_mb, Some(2048));
    assert!(extracted.jvm_args.contains(&"-XX:+UseG1GC".to_owned()));
    assert_eq!(extracted.matched_scripts.len(), 1);
    assert_eq!(
        extracted.matched_scripts[0]
            .file_name()
            .and_then(|s| s.to_str()),
        Some("launch.ps1")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn import_consolidates_startup_script_without_bak_and_keeps_unrelated_scripts() {
    let base = make_temp_dir("import_e2e");
    let src = base.join("src_srv");
    let root = base.join("servers");
    fs::create_dir_all(&src).expect("create src");
    fs::write(src.join("server.jar"), b"fake").expect("write server.jar");
    fs::write(src.join("backup.bat"), "@echo off\r\necho keep me\r\n").expect("write backup.bat");
    fs::write(
        src.join("start_pack.bat"),
        "@echo off\r\njava -Xms1G -Xmx4G -XX:+UseG1GC -Dfml.readTimeout=90 -jar server.jar nogui\r\n",
    )
    .expect("write start_pack.bat");

    let res = ServerImportWorkflow::import_from_directory_with_progress(
        &root,
        &src,
        ServerName::parse("ImportedPack").expect("valid name"),
        None,
        None,
        msm_infra::servers::ImportTransferMode::Copy,
        |_, _| {},
    )
    .expect("import server");

    assert_eq!(res.config.memory_max_mb(), 4096);
    assert_eq!(res.config.memory_min_mb(), Some(1024));
    assert!(
        res.config
            .jvm_args()
            .contains(&"-Dfml.readTimeout=90".to_owned())
    );
    assert!(res.server_dir.join("start_server.bat").is_file());
    assert!(!res.server_dir.join("start_server.bat.bak").exists());
    assert!(!res.server_dir.join("start_pack.bat").exists());
    assert!(res.server_dir.join("backup.bat").is_file());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn detects_shell_exec_dynamic_java_and_wrapper_scripts_and_backs_up_existing_bat() {
    let base = make_temp_dir("round8_scripts");
    let src = base.join("src_srv");
    let root = base.join("servers");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("server.jar"), b"fake").unwrap();
    fs::write(
        src.join("start_server.bat"),
        "@echo off\r\necho old custom\r\n",
    )
    .unwrap();
    fs::write(
        src.join("run.sh"),
        "#!/bin/sh\nJAVA=${JAVA:-java}\nexec \"$JAVA\" -Xmx4G @libraries/net/minecraftforge/forge/1.20.1/unix_args.txt \"$@\"\n",
    )
    .unwrap();
    fs::write(src.join("start.bat"), "@echo off\r\ncall run.sh\r\n").unwrap();
    fs::write(src.join("backup_world.bat"), "@echo off\r\necho backup\r\n").unwrap();

    let extracted = analyze_server_startup_scripts(&src, Some("server.jar"));
    let names: Vec<_> = extracted
        .matched_scripts
        .iter()
        .filter_map(|p| p.file_name().and_then(|s| s.to_str()))
        .collect();
    assert!(names.contains(&"run.sh"));
    assert!(names.contains(&"start.bat"));
    assert!(!names.contains(&"backup_world.bat"));

    let res = ServerImportWorkflow::import_from_directory_with_progress(
        &root,
        &src,
        ServerName::parse("WrappedSrv").unwrap(),
        None,
        None,
        msm_infra::servers::ImportTransferMode::Copy,
        |_, _| {},
    )
    .unwrap();
    assert!(res.server_dir.join("start_server.bat").is_file());
    assert!(res.server_dir.join("start_server.bat.bak").is_file());
    assert!(!res.server_dir.join("run.sh").exists());
    assert!(!res.server_dir.join("start.bat").exists());
    assert!(res.server_dir.join("backup_world.bat").is_file());
    let _ = fs::remove_dir_all(&base);
}
