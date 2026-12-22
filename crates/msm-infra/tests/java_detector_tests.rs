use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use msm_core::{JavaDetectorPort, JavaInstallerPort};
use msm_infra::java::{
    IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_I386, JAVA_CACHE_FILE_NAME, JavaCacheEntry,
    JavaCachePayload, system_time_to_dotnet_ticks,
};
use msm_infra::{
    JavaRuntimeDetector, JavaVersionParser, JavaWingetInstaller, JavaWingetPackageCatalog,
    PortableExecutableInspector,
};

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("msm_java_{label}_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn synthetic_pe(machine: u16) -> Vec<u8> {
    let mut bytes = vec![0u8; 0x90];
    bytes[0] = b'M';
    bytes[1] = b'Z';
    bytes[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    bytes[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
    bytes
}

#[test]
fn pe_inspector_distinguishes_64_bit_32_bit_and_invalid_files() {
    let pe64 = synthetic_pe(IMAGE_FILE_MACHINE_AMD64);
    assert_eq!(
        PortableExecutableInspector::read_machine_from_bytes(&pe64),
        Some(IMAGE_FILE_MACHINE_AMD64)
    );
    assert!(PortableExecutableInspector::is_64_bit(
        IMAGE_FILE_MACHINE_AMD64
    ));

    let pe32 = synthetic_pe(IMAGE_FILE_MACHINE_I386);
    assert_eq!(
        PortableExecutableInspector::read_machine_from_bytes(&pe32),
        Some(IMAGE_FILE_MACHINE_I386)
    );
    assert!(!PortableExecutableInspector::is_64_bit(
        IMAGE_FILE_MACHINE_I386
    ));

    assert_eq!(
        PortableExecutableInspector::read_machine_from_bytes(b"not-pe"),
        None
    );
}

#[test]
fn version_parser_handles_java8_modern_and_vendors() {
    let j8 = JavaVersionParser::parse_details(
        "java version \"1.8.0_421\"\nJava(TM) SE Runtime Environment (build 1.8.0_421-b09)\nJava HotSpot(TM) 64-Bit Server VM",
    )
    .unwrap();
    assert_eq!(j8.major_version, 8);
    assert_eq!(j8.detailed_version, "1.8.0_421");
    assert!(j8.is_64_bit);
    assert_eq!(j8.vendor.as_deref(), Some("Oracle"));

    let j21 = JavaVersionParser::parse_details(
        "openjdk version \"21.0.5\" 2024-10-15 LTS\nOpenJDK Runtime Environment Microsoft-10376486 (build 21.0.5+11-LTS)\nOpenJDK 64-Bit Server VM",
    )
    .unwrap();
    assert_eq!(j21.major_version, 21);
    assert_eq!(j21.vendor.as_deref(), Some("Microsoft"));
}

#[test]
fn detector_filters_shims_and_loads_compatible_cache() {
    assert!(JavaRuntimeDetector::is_ignored_or_shim_path(
        "C:\\Program Files (x86)\\Common Files\\Oracle\\Java\\javapath\\java.exe"
    ));
    assert!(!JavaRuntimeDetector::is_ignored_or_shim_path(
        "C:\\Program Files\\Microsoft\\jdk-21\\bin\\java.exe"
    ));

    let root = make_temp_dir("cache");
    let fake_java = root.join("java.exe");
    fs::write(&fake_java, b"fake").unwrap();
    let meta = fs::metadata(&fake_java).unwrap();
    let ticks = system_time_to_dotnet_ticks(meta.modified().unwrap());

    let detector = JavaRuntimeDetector::new(root.clone(), vec![root.clone()]);
    let fp = detector.compute_fingerprint();
    let payload = JavaCachePayload {
        candidates: vec![JavaCacheEntry {
            path: fake_java.to_string_lossy().into_owned(),
            major: 21,
            is_64_bit: true,
            javaw_path: None,
            vendor: Some("Microsoft".to_owned()),
            last_write_ticks: ticks,
            file_size: meta.len(),
            detailed_version: Some("21.0.5".to_owned()),
        }],
        source_fingerprint: Some(fp.clone()),
    };
    let json = serde_json::to_vec_pretty(&payload).unwrap();
    fs::write(root.join(JAVA_CACHE_FILE_NAME), json).unwrap();

    let hit = detector
        .load_cache(&fp)
        .expect("快取指紋與檔案資訊相符時應命中");
    assert_eq!(hit.len(), 1);
    assert_eq!(hit[0].major_version, 21);
    assert!(detector.load_cache("wrong-fingerprint").is_none());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn detect_all_fresh_bypasses_stale_cache_and_rewrites_file() {
    let root = make_temp_dir("fresh");
    let fake_java = root.join("java.exe");
    fs::write(&fake_java, b"fake").unwrap();
    let meta = fs::metadata(&fake_java).unwrap();
    let ticks = system_time_to_dotnet_ticks(meta.modified().unwrap());

    let detector = JavaRuntimeDetector::new(root.clone(), vec![root.clone()]);
    let fp = detector.compute_fingerprint();
    let payload = JavaCachePayload {
        candidates: vec![JavaCacheEntry {
            path: fake_java.to_string_lossy().into_owned(),
            major: 17,
            is_64_bit: true,
            javaw_path: None,
            vendor: Some("Microsoft".to_owned()),
            last_write_ticks: ticks,
            file_size: meta.len(),
            detailed_version: Some("17.0.10".to_owned()),
        }],
        source_fingerprint: Some(fp.clone()),
    };
    let json = serde_json::to_vec_pretty(&payload).unwrap();
    fs::write(root.join(JAVA_CACHE_FILE_NAME), json).unwrap();

    // 一般 detect_all 命中既有磁碟快取
    assert_eq!(detector.detect_all().unwrap().len(), 1);
    // detect_all_fresh 必須略過舊快取並重新探測／覆寫（假 java 無法執行，會更新為空清單）
    let fresh = detector.detect_all_fresh().unwrap();
    assert!(fresh.is_empty());
    let updated_raw = fs::read_to_string(root.join(JAVA_CACHE_FILE_NAME)).unwrap();
    let updated: JavaCachePayload = serde_json::from_str(&updated_raw).unwrap();
    assert!(updated.candidates.is_empty());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn winget_catalog_resolves_ids_and_blocks_unsafe_input() {
    assert_eq!(
        JavaWingetPackageCatalog::resolve_install_package_id(8).unwrap(),
        "Oracle.JavaRuntimeEnvironment"
    );
    assert_eq!(
        JavaWingetPackageCatalog::resolve_install_package_id(21).unwrap(),
        "Microsoft.OpenJDK.21"
    );
    assert!(
        JavaWingetPackageCatalog::candidate_package_ids("Eclipse Adoptium", 17)
            .contains(&"EclipseAdoptium.Temurin.17.JDK".to_owned())
    );
    assert!(JavaWingetPackageCatalog::is_valid_package_id(
        "Microsoft.OpenJDK.21"
    ));
    assert!(!JavaWingetPackageCatalog::is_valid_package_id("-bad"));
    assert!(!JavaWingetPackageCatalog::is_valid_package_id("a..b"));
    assert!(!JavaWingetPackageCatalog::is_valid_package_id("id & calc"));

    let installer = JavaWingetInstaller::new();
    assert!(installer.upgrade_package("--source evil").is_err());

    assert!(msm_infra::java::winget::is_no_applicable_upgrade_result(
        "upgrade",
        -1_978_335_189,
        ""
    ));
    assert!(msm_infra::java::winget::is_no_applicable_upgrade_result(
        "upgrade",
        1,
        "找不到可用的升級。"
    ));
    assert!(!msm_infra::java::winget::is_no_applicable_upgrade_result(
        "install",
        -1_978_335_189,
        ""
    ));
}
