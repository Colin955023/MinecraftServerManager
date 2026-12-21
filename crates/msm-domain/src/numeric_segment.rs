//! 純 ASCII 數字段的無溢位數值比較。

use std::cmp::Ordering;

/// 去除數字段前導零（全零視為 "0"）。
pub fn trim_leading_zeros(segment: &str) -> &str {
    let trimmed = segment.trim_start_matches('0');
    if trimmed.is_empty() { "0" } else { trimmed }
}

/// 先比長度再逐字比較（呼叫端須先去除前導零），避免轉成整數時溢位。
pub fn compare_numeric_segments(left: &str, right: &str) -> Ordering {
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}

/// 去除前導零後進行無溢位數值比較。
pub fn compare_numeric_segments_trimming_zeros(left: &str, right: &str) -> Ordering {
    compare_numeric_segments(trim_leading_zeros(left), trim_leading_zeros(right))
}
