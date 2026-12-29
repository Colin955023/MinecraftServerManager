use std::cmp::Ordering;

pub fn trim_leading_zeros(segment: &str) -> &str {
    let trimmed = segment.trim_start_matches('0');
    if trimmed.is_empty() { "0" } else { trimmed }
}

pub fn compare_numeric_segments(left: &str, right: &str) -> Ordering {
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}
