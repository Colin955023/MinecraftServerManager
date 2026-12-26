use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;

use msm_infra::{SafeZipArchive, ZipLimits};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

mod common;

fn make_temp_dir(label: &str) -> PathBuf {
    common::make_temp_dir("msm_safe_zip", label)
}

#[test]
fn round_trip_uses_stored_for_precompressed_and_skips_lock_files() {
    let root = make_temp_dir("roundtrip");
    let src = root.join("src");
    fs::create_dir_all(src.join("mods")).unwrap();
    fs::write(src.join("mods/example.jar"), b"fake-jar-bytes").unwrap();
    fs::write(
        src.join("server.properties"),
        b"motd=hello world\n".repeat(100),
    )
    .unwrap();
    fs::write(src.join("session.lock"), b"locked").unwrap();

    let zip_path = root.join("backup.zip");
    let summary = SafeZipArchive::create_directory_archive(&src, &zip_path, true).unwrap();
    assert_eq!(summary.entry_count, 2);

    let reader = File::open(&zip_path).unwrap();
    let mut archive = ZipArchive::new(reader).unwrap();
    let jar_entry = archive.by_name("mods/example.jar").unwrap();
    assert_eq!(jar_entry.compression(), CompressionMethod::Stored);
    drop(jar_entry);
    let props_entry = archive.by_name("server.properties").unwrap();
    assert_eq!(props_entry.compression(), CompressionMethod::Deflated);
    drop(props_entry);
    assert!(archive.by_name("session.lock").is_err());

    let extract_dir = root.join("out");
    SafeZipArchive::extract_to_directory(&zip_path, &extract_dir).unwrap();
    assert_eq!(
        fs::read(extract_dir.join("mods/example.jar")).unwrap(),
        b"fake-jar-bytes"
    );
    assert!(!extract_dir.join("session.lock").exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejects_zip_slip_and_case_collisions() {
    let root = make_temp_dir("slip");
    let slip_zip = root.join("slip.zip");
    {
        let mut w = ZipWriter::new(File::create(&slip_zip).unwrap());
        w.start_file("../evil.txt", SimpleFileOptions::default())
            .unwrap();
        w.write_all(b"pwn").unwrap();
        w.finish().unwrap();
    }
    assert!(SafeZipArchive::extract_to_directory(&slip_zip, &root.join("out1")).is_err());

    let dup_zip = root.join("dup.zip");
    {
        let mut w = ZipWriter::new(File::create(&dup_zip).unwrap());
        w.start_file("mods/Test.jar", SimpleFileOptions::default())
            .unwrap();
        w.write_all(b"1").unwrap();
        w.start_file("mods/test.jar", SimpleFileOptions::default())
            .unwrap();
        w.write_all(b"2").unwrap();
        w.finish().unwrap();
    }
    assert!(SafeZipArchive::extract_to_directory(&dup_zip, &root.join("out2")).is_err());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejects_zip_bomb_exceeding_member_total_or_ratio_limits() {
    let root = make_temp_dir("bomb");
    let bomb_zip = root.join("bomb.zip");
    {
        let mut w = ZipWriter::new(File::create(&bomb_zip).unwrap());
        w.start_file("zeros.bin", SimpleFileOptions::default())
            .unwrap();
        w.write_all(&vec![0u8; 256 * 1024]).unwrap();
        w.finish().unwrap();
    }

    let tight_member = ZipLimits {
        max_member_bytes: 64 * 1024,
        ..ZipLimits::default()
    };
    assert!(
        SafeZipArchive::extract_to_directory_with_limits(
            &bomb_zip,
            &root.join("out_member"),
            tight_member
        )
        .is_err()
    );

    let tight_ratio = ZipLimits {
        max_compression_ratio: 10.0,
        ratio_check_min_member_bytes: 16 * 1024,
        ..ZipLimits::default()
    };
    assert!(
        SafeZipArchive::extract_to_directory_with_limits(
            &bomb_zip,
            &root.join("out_ratio"),
            tight_ratio
        )
        .is_err()
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejects_multi_member_archive_exceeding_whole_archive_ratio_limit() {
    let root = make_temp_dir("whole_bomb");
    let zip_path = root.join("split_bomb.zip");
    {
        let mut w = ZipWriter::new(File::create(&zip_path).unwrap());
        let payload = vec![0u8; 32 * 1024];
        for i in 0..8 {
            w.start_file(format!("part_{i}.bin"), SimpleFileOptions::default())
                .unwrap();
            w.write_all(&payload).unwrap();
        }
        w.finish().unwrap();
    }
    let limits = ZipLimits {
        max_member_bytes: 1024 * 1024,
        max_total_bytes: 10 * 1024 * 1024,
        max_compression_ratio: 10.0,
        ratio_check_min_member_bytes: 100 * 1024,
        ..ZipLimits::default()
    };
    assert!(
        SafeZipArchive::extract_to_directory_with_limits(
            &zip_path,
            &root.join("out_split"),
            limits
        )
        .is_err()
    );
    let _ = fs::remove_dir_all(&root);
}
