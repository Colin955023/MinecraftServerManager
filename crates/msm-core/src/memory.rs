//! 伺服器記憶體參數解析、檢查與改寫工具。

use msm_domain::ServerDefaults;

/// 將選填最小記憶體夾限為有效值（大於 0 且不超過最大記憶體，否則回傳 None）。
pub const fn normalize_optional_min_memory_mb(
    configured_min_mb: Option<u32>,
    memory_max_mb: u32,
) -> Option<u32> {
    match configured_min_mb {
        Some(min) if min > 0 && min <= memory_max_mb => Some(min),
        _ => None,
    }
}

/// 取得實際生效的最小記憶體（MB）；未指定時取預設值與最大記憶體之較小者。
pub fn resolve_effective_min_memory_mb(memory_min_mb: Option<u32>, memory_max_mb: u32) -> u32 {
    if let Some(min) = memory_min_mb
        && min > 0
    {
        return min.min(memory_max_mb.max(1));
    }
    ServerDefaults::DEFAULT_MEMORY_MIN_MB.min(memory_max_mb.max(1))
}

/// 解析 -Xmx 或 -Xms（無單位視為位元組）；出現多次時以最後一個有效值為準。
pub fn parse_memory_setting(text: &str, setting_type: &str) -> Option<u32> {
    let mut parsed = None;
    let target_lower = setting_type.to_ascii_lowercase();

    for token in split_flag_tokens(text) {
        let Some(rest) = token.strip_prefix('-') else {
            continue;
        };
        if rest.len() <= target_lower.len() {
            continue;
        }
        let (prefix, tail) = rest.split_at(target_lower.len());
        if !prefix.eq_ignore_ascii_case(&target_lower) {
            continue;
        }
        if let Some(mb) = parse_size_to_mb(tail) {
            parsed = Some(mb);
        }
    }

    parsed
}

fn split_flag_tokens(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || c == '"' || c == '\'')
        .filter(|s| !s.is_empty())
}

fn parse_size_to_mb(raw: &str) -> Option<u32> {
    if raw.is_empty() {
        return None;
    }
    let last = raw.as_bytes()[raw.len() - 1];
    let (digits, unit) = if last.is_ascii_alphabetic() {
        (&raw[..raw.len() - 1], Some(last.to_ascii_lowercase()))
    } else {
        (raw, None)
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value = digits.parse::<u64>().ok()?;
    let mb = match unit {
        None => value / (1024 * 1024),
        Some(b'k') => value / 1024,
        Some(b'm') => value,
        Some(b'g') => value.checked_mul(1024)?,
        Some(b't') => value.checked_mul(1024 * 1024)?,
        _ => return None,
    };
    if mb == 0 || mb > i32::MAX as u64 {
        return None;
    }
    Some(mb as u32)
}
