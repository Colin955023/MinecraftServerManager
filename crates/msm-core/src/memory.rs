//! 伺服器記憶體參數解析、檢查與改寫工具。

use msm_domain::ServerDefaults;

/// 記憶體設定檢查等級。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryCheckLevel {
    Ok,
    Warning,
    Error,
}

/// 記憶體設定檢查結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryCheckResult {
    pub level: MemoryCheckLevel,
    pub message: String,
    pub max_mb: u32,
    pub min_mb: Option<u32>,
}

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

/// 依系統總記憶體與比例計算建議記憶體（MB）；系統記憶體未知時回傳 None。
pub fn calculate_memory_fraction_mb(
    system_memory_mb: u64,
    numerator: u32,
    denominator: u32,
) -> Option<u32> {
    if system_memory_mb == 0 || numerator == 0 || denominator == 0 {
        return None;
    }
    let mb = (u128::from(system_memory_mb) * u128::from(numerator)) / u128::from(denominator);
    if mb <= 1 {
        return Some(1);
    }
    Some(mb.min(u128::from(u32::MAX)) as u32)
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

/// 檢查記憶體設定文字是否合法；clamp_to_system 為 true 時超出系統總量會自動調降並回傳警告。
pub fn check_server_memory(
    max_memory_text: &str,
    min_memory_text: &str,
    system_memory_mb: u64,
    clamp_to_system: bool,
) -> MemoryCheckResult {
    let Ok(max_mb) = max_memory_text.trim().parse::<u32>() else {
        return MemoryCheckResult {
            level: MemoryCheckLevel::Error,
            message: "最大記憶體必須為大於 0 的整數 (MB)".to_owned(),
            max_mb: 0,
            min_mb: None,
        };
    };
    if max_mb == 0 {
        return MemoryCheckResult {
            level: MemoryCheckLevel::Error,
            message: "最大記憶體必須為大於 0 的整數 (MB)".to_owned(),
            max_mb: 0,
            min_mb: None,
        };
    }

    let min_trimmed = min_memory_text.trim();
    let min_mb = if min_trimmed.is_empty() {
        None
    } else {
        let Ok(parsed_min) = min_trimmed.parse::<u32>() else {
            return MemoryCheckResult {
                level: MemoryCheckLevel::Error,
                message: "最小記憶體必須為大於 0 的整數 (MB)".to_owned(),
                max_mb: 0,
                min_mb: None,
            };
        };
        if parsed_min == 0 {
            return MemoryCheckResult {
                level: MemoryCheckLevel::Error,
                message: "最小記憶體必須為大於 0 的整數 (MB)".to_owned(),
                max_mb: 0,
                min_mb: None,
            };
        }
        if parsed_min > max_mb {
            return MemoryCheckResult {
                level: MemoryCheckLevel::Error,
                message: "最小記憶體不可大於最大記憶體".to_owned(),
                max_mb: 0,
                min_mb: None,
            };
        }
        Some(parsed_min)
    };

    if system_memory_mb > 0 {
        let sys_u32 = system_memory_mb.min(u64::from(u32::MAX)) as u32;
        if u64::from(max_mb) > system_memory_mb {
            if !clamp_to_system {
                return MemoryCheckResult {
                    level: MemoryCheckLevel::Error,
                    message: format!("設定記憶體超過系統總記憶體 ({system_memory_mb} MB)"),
                    max_mb,
                    min_mb,
                };
            }
            return MemoryCheckResult {
                level: MemoryCheckLevel::Warning,
                message: format!(
                    "設定記憶體超出系統總實體記憶體 ({system_memory_mb} MB)，已自動調整為上限值 {sys_u32} MB"
                ),
                max_mb: max_mb.min(sys_u32),
                min_mb: min_mb.map(|v| v.min(sys_u32)),
            };
        }

        let half = system_memory_mb / 2;
        if u64::from(max_mb) > half {
            return MemoryCheckResult {
                level: MemoryCheckLevel::Warning,
                message: format!("設定記憶體超過系統記憶體的一半 ({half} MB)"),
                max_mb,
                min_mb,
            };
        }
    }

    MemoryCheckResult {
        level: MemoryCheckLevel::Ok,
        message: String::new(),
        max_mb,
        min_mb,
    }
}

/// 改寫啟動腳本內容中的 -Xmx 與 -Xms；若缺少 -Xms 則插在第一個 -Xmx 前方。
pub fn apply_memory_flags(content: &str, min_mb: u32, max_mb: u32) -> String {
    let xmx = format!("-Xmx{max_mb}M");
    let xms = format!("-Xms{min_mb}M");
    let has_xms = contains_memory_flag(content, "xms");

    let mut out = String::with_capacity(content.len() + 32);
    let mut inserted_xms = false;
    let bytes = content.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let prev_is_boundary =
            i == 0 || matches!(bytes[i - 1], b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'');
        if prev_is_boundary && bytes[i] == b'-' {
            let rest = &content[i..];
            if let Some(len) = match_memory_flag_len(rest, "xms") {
                out.push_str(&xms);
                i += len;
                continue;
            }
            if let Some(len) = match_memory_flag_len(rest, "xmx") {
                if !has_xms && !inserted_xms {
                    out.push_str(&xms);
                    out.push(' ');
                    inserted_xms = true;
                }
                out.push_str(&xmx);
                i += len;
                continue;
            }
        }
        let ch = content[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn contains_memory_flag(content: &str, flag_lower: &str) -> bool {
    let bytes = content.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let prev_is_boundary =
            i == 0 || matches!(bytes[i - 1], b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'');
        if prev_is_boundary
            && bytes[i] == b'-'
            && match_memory_flag_len(&content[i..], flag_lower).is_some()
        {
            return true;
        }
        let ch = content[i..].chars().next().unwrap_or('\0');
        i += ch.len_utf8();
    }
    false
}

fn match_memory_flag_len(rest: &str, flag_lower: &str) -> Option<usize> {
    let without_dash = rest.strip_prefix('-')?;
    let flag_len = flag_lower.len();
    if without_dash.len() <= flag_len {
        return None;
    }
    let (prefix, tail) = without_dash.split_at(flag_len);
    if !prefix.eq_ignore_ascii_case(flag_lower) {
        return None;
    }
    let mut digits = 0usize;
    for b in tail.bytes() {
        if b.is_ascii_digit() {
            digits += 1;
        } else {
            break;
        }
    }
    if digits == 0 {
        return None;
    }
    let mut consumed = digits;
    if let Some(&u) = tail.as_bytes().get(consumed)
        && matches!(u.to_ascii_lowercase(), b'k' | b'm' | b'g' | b't')
    {
        consumed += 1;
    }
    if let Some(&next) = tail.as_bytes().get(consumed)
        && !matches!(next, b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'')
    {
        return None;
    }
    Some(1 + flag_len + consumed)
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
