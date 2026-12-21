use std::fs;
use std::io::Cursor;
use std::net::IpAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use msm_core::{DownloadExpectation, HashAlgorithm};
use msm_infra::http::{
    HostCircuitBreaker, HostRateLimitPacer, HttpUrlPolicy, MAX_BACKOFF, TrustedHostPolicy,
    compute_hex_digest, copy_stream_verified, resolve_redirect_url,
};
use reqwest::header::{HeaderMap, HeaderValue};

fn make_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("msm_http_{label}_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn trusted_host_policy_enforces_https_default_port_and_allowlist() {
    let allow = ["api.modrinth.com", "cdn.modrinth.com"];
    assert!(TrustedHostPolicy::is_trusted(
        "https://api.modrinth.com/v2/search",
        &allow
    ));
    assert!(TrustedHostPolicy::is_trusted(
        "https://API.MODRINTH.COM:443/v2/search",
        &allow
    ));
    assert!(!TrustedHostPolicy::is_trusted(
        "http://api.modrinth.com/v2/search",
        &allow
    ));
    assert!(!TrustedHostPolicy::is_trusted(
        "https://api.modrinth.com:8443/v2",
        &allow
    ));
    assert!(!TrustedHostPolicy::is_trusted(
        "https://user:pass@api.modrinth.com/v2",
        &allow
    ));
    assert!(!TrustedHostPolicy::is_trusted(
        "https://evil.example/v2",
        &allow
    ));

    assert!(
        resolve_redirect_url(
            "https://api.modrinth.com/start",
            "https://cdn.modrinth.com/file.jar",
            &allow
        )
        .is_ok()
    );
    assert!(
        resolve_redirect_url(
            "https://api.modrinth.com/start",
            "https://evil.example/file.jar",
            &allow
        )
        .is_err()
    );
}

#[test]
fn public_ip_policy_blocks_private_and_reserved_ranges() {
    for blocked in [
        "127.0.0.1",
        "10.0.0.1",
        "172.16.5.4",
        "192.168.1.1",
        "169.254.10.2",
        "100.64.0.1",
        "0.0.0.0",
        "224.0.0.1",
        "::1",
        "fc00::1",
        "fe80::1",
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.5",
        "64:ff9b::192.168.1.1",
        "2001:db8::1",
    ] {
        let ip: IpAddr = blocked.parse().unwrap();
        assert!(
            !HttpUrlPolicy::is_public_ip(ip),
            "應封鎖非公開位址：{blocked}"
        );
    }

    for public in ["1.1.1.1", "8.8.8.8", "2606:4700:4700::1111"] {
        let ip: IpAddr = public.parse().unwrap();
        assert!(HttpUrlPolicy::is_public_ip(ip), "應允許公開位址：{public}");
    }
}

#[test]
fn circuit_breaker_opens_after_threshold_and_resets_on_success() {
    let breaker = HostCircuitBreaker::new(3, Duration::from_secs(30));
    let t0 = Instant::now();
    assert!(!breaker.is_open_at("api.modrinth.com", t0));
    breaker.record_failure_at("api.modrinth.com", t0);
    breaker.record_failure_at("api.modrinth.com", t0);
    assert!(!breaker.is_open_at("api.modrinth.com", t0));
    breaker.record_failure_at("api.modrinth.com", t0);
    assert!(breaker.is_open_at("api.modrinth.com", t0 + Duration::from_secs(10)));
    assert!(!breaker.is_open_at("api.modrinth.com", t0 + Duration::from_secs(31)));

    breaker.record_failure_at("api.modrinth.com", t0);
    breaker.record_success("api.modrinth.com");
    assert!(!breaker.is_open_at("api.modrinth.com", t0));
}

#[test]
fn rate_limiter_paces_when_remaining_is_low_and_caps_backoff() {
    let pacer = HostRateLimitPacer::new();
    let t0 = Instant::now();
    let mut headers = HeaderMap::new();
    headers.insert("x-ratelimit-remaining", HeaderValue::from_static("2"));
    headers.insert("x-ratelimit-reset", HeaderValue::from_static("99"));

    pacer.observe_response_at("api.modrinth.com", &headers, t0);
    let delay = pacer.remaining_delay_at("api.modrinth.com", t0).unwrap();
    assert_eq!(delay, MAX_BACKOFF);

    headers.insert("x-ratelimit-remaining", HeaderValue::from_static("50"));
    pacer.observe_response_at("api.modrinth.com", &headers, t0);
    assert!(pacer.remaining_delay_at("api.modrinth.com", t0).is_none());
}

#[test]
fn copy_stream_verified_checks_sha256_sha512_and_cleans_up_on_mismatch() {
    let root = make_temp_dir("verify");
    let data = b"minecraft-server-verified-payload";
    let sha256 = compute_hex_digest(HashAlgorithm::Sha256, data);
    let sha512 = compute_hex_digest(HashAlgorithm::Sha512, data);

    let dest256 = root.join("ok256.bin");
    copy_stream_verified(
        Cursor::new(data),
        &dest256,
        &DownloadExpectation {
            algorithm: HashAlgorithm::Sha256,
            expected_hex: sha256,
            max_bytes: 1024,
        },
    )
    .unwrap();
    assert_eq!(fs::read(&dest256).unwrap(), data);

    let dest512 = root.join("ok512.bin");
    copy_stream_verified(
        Cursor::new(data),
        &dest512,
        &DownloadExpectation {
            algorithm: HashAlgorithm::Sha512,
            expected_hex: sha512,
            max_bytes: 1024,
        },
    )
    .unwrap();
    assert_eq!(fs::read(&dest512).unwrap(), data);

    let bad = root.join("bad.bin");
    assert!(
        copy_stream_verified(
            Cursor::new(data),
            &bad,
            &DownloadExpectation {
                algorithm: HashAlgorithm::Sha256,
                expected_hex: "00".repeat(32),
                max_bytes: 1024,
            },
        )
        .is_err()
    );
    assert!(!bad.exists());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);

    let _ = fs::remove_dir_all(&root);
}
