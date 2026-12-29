#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = msm_infra::java::parse_winget_list_has_update(s, "Microsoft.OpenJDK.21");
        let _ = msm_infra::updater::AppUpdateService::parse_sha256_text(s);
        let _ = msm_infra::http::TrustedHostPolicy::parse_external_https(s);
    }
});
