#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = msm_core::PropertiesDocumentCodec::parse(s);
        let _ = msm_core::parse_memory_setting(s, "memory");
    }
});
