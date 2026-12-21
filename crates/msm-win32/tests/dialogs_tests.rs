use msm_win32::{WindowResizeEdge, encode_dialog_filters};

#[test]
fn dialog_filter_encoding_appends_null_terminators() {
    let encoded = encode_dialog_filters(&[("Java 執行檔", "java.exe"), ("ZIP 壓縮檔", "*.zip")]);
    assert_eq!(encoded.len(), 2);
    assert_eq!(encoded[0].0.last().copied(), Some(0));
    assert_eq!(encoded[0].1.last().copied(), Some(0));
    assert_eq!(String::from_utf16_lossy(&encoded[0].1), "java.exe\0");
    assert_eq!(String::from_utf16_lossy(&encoded[1].1), "*.zip\0");
}

#[test]
fn resize_edge_maps_expected_hit_codes() {
    assert_eq!(
        WindowResizeEdge::from_hit_code(10),
        Some(WindowResizeEdge::Left)
    );
    assert_eq!(
        WindowResizeEdge::from_hit_code(17),
        Some(WindowResizeEdge::BottomRight)
    );
    assert_eq!(WindowResizeEdge::from_hit_code(2), None);
}
