use std::collections::BTreeMap;

use msm_core::{INJECTED_JAVA_OPTION_VARIABLES, JvmOptionPolicy};
use msm_domain::LoaderKind;

#[test]
fn blocks_command_execution_and_agent_options() {
    let blocked = [
        "-XX:OnError=cmd.exe /c whoami",
        "-XX:OnOutOfMemoryError=calc",
        "-javaagent:evil.jar",
        "-agentpath:evil.dll",
        "-agentlib:jdwp",
        "-XX:Flags=extra.txt",
        "@argfile.txt",
        "-Xlog:gc:file=dump.log",
        "-Xlog:gc:C:\\temp\\a.log",
        "-XX:HeapDumpPath=C:\\dump.hprof",
        "-Djava.system.class.loader=Evil",
        "--patch-module java.base=evil",
        "\"-java\"agent:evil.jar",
        "-Xmx2G \"unclosed",
        "-cp evil.jar",
        "-classpath evil.jar",
        "--class-path=evil.jar",
        "-jar evil.jar",
        "-p mods",
        "--module-path=mods",
        "-XX:SharedClassListFile=C:\\evil.lst",
    ];
    for arg in blocked {
        assert!(
            JvmOptionPolicy::is_command_execution_option(arg),
            "預期應封鎖危險選項：{arg}"
        );
        assert!(JvmOptionPolicy::is_rejected_custom_argument(arg));
    }
}

#[test]
fn allows_safe_jvm_and_stdout_xlog_options() {
    let allowed = [
        "-XX:+UseG1GC",
        "-XX:+UseZGC",
        "-XX:MaxGCPauseMillis=200",
        "-Xlog:gc",
        "-Xlog:gc:stdout",
        "-Xlog:gc*:stderr:time",
        "-Dusing.aikars.flags=https://mcflags.emc.gs",
    ];
    for arg in allowed {
        assert!(
            !JvmOptionPolicy::is_rejected_custom_argument(arg),
            "不應誤封鎖安全選項：{arg}"
        );
    }
}

#[test]
fn rejects_script_unsafe_chars_and_trailing_backslash_with_space() {
    assert!(JvmOptionPolicy::contains_script_unsafe_chars("a&b"));
    assert!(JvmOptionPolicy::contains_script_unsafe_chars("a|b"));
    assert!(JvmOptionPolicy::contains_script_unsafe_chars("a%VAR%"));
    assert!(JvmOptionPolicy::contains_script_unsafe_chars("a\nb"));
    assert!(JvmOptionPolicy::contains_script_unsafe_chars("a\0b"));
    assert!(JvmOptionPolicy::contains_script_unsafe_chars(
        "C:\\my dir\\"
    ));
    assert!(!JvmOptionPolicy::contains_script_unsafe_chars(
        "C:\\plain\\"
    ));
}

#[test]
fn normalizes_quoted_args_and_preserves_unclosed_tail() {
    let parsed = JvmOptionPolicy::normalize_jvm_args("-XX:+UseG1GC -Dname=\"my server\" -Xmx4G");
    assert_eq!(parsed, vec!["-XX:+UseG1GC", "-Dname=my server", "-Xmx4G"]);

    let unclosed = JvmOptionPolicy::normalize_jvm_args("-Xmx4G \"bad");
    assert_eq!(unclosed, vec!["-Xmx4G", "\"bad"]);
    assert!(JvmOptionPolicy::is_command_execution_option(&unclosed[1]));
}

#[test]
fn recommends_gc_args_by_java_version_and_loader() {
    let j21 = JvmOptionPolicy::recommend_gc_args(4096, Some(21), LoaderKind::Paper, None);
    assert!(j21.iter().any(|s| s == "-XX:+UseZGC"));
    assert!(j21.iter().any(|s| s == "-XX:+ZGenerational"));

    let j23 = JvmOptionPolicy::recommend_gc_args(4096, Some(23), LoaderKind::Forge, None);
    assert!(j23.iter().any(|s| s == "-XX:+UseZGC"));
    assert!(!j23.iter().any(|s| s == "-XX:+ZGenerational"));
    assert!(
        j23.iter()
            .any(|s| s == "--enable-native-access=ALL-UNNAMED")
    );
    assert!(j23.iter().any(|s| s == "-Dfml.readTimeout=120"));

    let existing = vec!["-XX:+UseShenandoahGC".to_owned()];
    assert!(
        JvmOptionPolicy::recommend_gc_args(4096, Some(21), LoaderKind::Paper, Some(&existing))
            .is_empty()
    );

    let g1_large = JvmOptionPolicy::recommend_gc_args(16_384, Some(17), LoaderKind::Fabric, None);
    assert!(g1_large.iter().any(|s| s == "-XX:G1HeapRegionSize=16M"));
}

#[test]
fn sanitizes_java_and_sensitive_env_vars() {
    let keys = vec![
        "PATH".to_owned(),
        "MSM_USER_DATA_DIR".to_owned(),
        "AWS_SECRET_ACCESS_KEY".to_owned(),
    ];
    let mut custom = BTreeMap::new();
    custom.insert("LANG".to_owned(), Some("en_US.UTF-8".to_owned()));

    let env = JvmOptionPolicy::create_server_process_env_overrides(keys, Some(&custom));
    for var in INJECTED_JAVA_OPTION_VARIABLES {
        assert_eq!(env.get(*var), Some(&None));
    }
    assert_eq!(env.get("GITHUB_TOKEN"), Some(&None));
    assert_eq!(env.get("MSM_USER_DATA_DIR"), Some(&None));
    assert_eq!(env.get("AWS_SECRET_ACCESS_KEY"), Some(&None));
    assert_eq!(env.get("PATH"), None);
    assert_eq!(env.get("LANG"), Some(&Some("en_US.UTF-8".to_owned())));
}

#[test]
fn argfile_policy_allows_classpath_flags_but_blocks_execution_options() {
    assert!(!JvmOptionPolicy::is_rejected_argfile_argument("-jar"));
    assert!(!JvmOptionPolicy::is_rejected_argfile_argument("-cp"));
    assert!(!JvmOptionPolicy::is_rejected_argfile_argument("-classpath"));
    assert!(!JvmOptionPolicy::is_rejected_argfile_argument("-p"));
    assert!(!JvmOptionPolicy::is_rejected_argfile_argument(
        "--module-path"
    ));
    assert!(!JvmOptionPolicy::is_rejected_argfile_argument(
        "-Djava.net.preferIPv6Addresses=system"
    ));
    assert!(!JvmOptionPolicy::is_rejected_argfile_argument("'-jar'"));
    assert!(JvmOptionPolicy::is_rejected_argfile_argument("\"-jar\""));
    assert!(JvmOptionPolicy::is_rejected_argfile_argument("@nested.txt"));
    assert!(JvmOptionPolicy::is_rejected_argfile_argument(
        "-javaagent:evil.jar"
    ));
    assert!(JvmOptionPolicy::is_rejected_argfile_argument(
        "'-javaagent:evil.jar'"
    ));
    assert!(JvmOptionPolicy::is_rejected_argfile_argument("'-unclosed"));
    assert!(JvmOptionPolicy::is_rejected_argfile_argument("a&b"));
    assert!(JvmOptionPolicy::is_rejected_argfile_argument(
        "-Xlog:gc:file=x.log"
    ));
    assert!(!JvmOptionPolicy::is_command_execution_option("-pipe"));
}

#[test]
fn recommended_jvm_args_details_for_language_returns_localized_descriptions() {
    let zh = JvmOptionPolicy::recommended_jvm_args_details_for_language(
        Some(21),
        4096,
        LoaderKind::Paper,
        false,
    );
    let en = JvmOptionPolicy::recommended_jvm_args_details_for_language(
        Some(21),
        4096,
        LoaderKind::Paper,
        true,
    );
    assert!(!zh.is_empty());
    assert_eq!(zh.len(), en.len());
    for ((zh_flag, _), (en_flag, en_desc)) in zh.iter().zip(en.iter()) {
        assert_eq!(zh_flag, en_flag);
        assert!(
            !en_desc.trim().is_empty(),
            "English description should not be empty for {en_flag}"
        );
        assert!(
            !en_desc
                .chars()
                .any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)),
            "English JVM description should not contain CJK: {en_desc}"
        );
    }
}
