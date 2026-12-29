#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = msm_infra::loaders::parse_paper_versions(s);
        let _ = msm_infra::loaders::parse_fabric_game_versions(s);
        let _ = msm_infra::loaders::parse_forge_mc_versions(s);
        let _ = msm_infra::loaders::parse_neoforge_versions(s);
        let _ = msm_infra::loaders::parse_maven_metadata_release(s);
    }
});
