use std::collections::BTreeMap;
use std::net::{Ipv4Addr, Ipv6Addr};

pub struct PropertiesDocumentCodec;

impl PropertiesDocumentCodec {
    pub fn parse(content: &str) -> BTreeMap<String, String> {
        let mut result = BTreeMap::new();
        let mut logical_line = String::new();
        let mut is_continuation = false;

        for raw_line in content.split('\n') {
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            let segment = trim_leading_props_whitespace(line);

            if !is_continuation && (segment.is_empty() || segment.starts_with(['#', '!'])) {
                continue;
            }

            if has_odd_trailing_backslashes(segment) {
                logical_line.push_str(&segment[..segment.len() - 1]);
                is_continuation = true;
                continue;
            }

            is_continuation = false;
            if logical_line.is_empty() {
                add_entry(segment, &mut result);
            } else {
                logical_line.push_str(segment);
                add_entry(&logical_line, &mut result);
                logical_line.clear();
            }
        }

        if !logical_line.is_empty() {
            add_entry(&logical_line, &mut result);
        }

        result
    }

    pub fn serialize(
        properties: &BTreeMap<String, String>,
        header_comment: Option<&str>,
    ) -> String {
        let mut out = String::new();
        if let Some(header) = header_comment
            && !header.trim().is_empty()
        {
            for line in header.split('\n') {
                let clean = line.strip_suffix('\r').unwrap_or(line);
                out.push_str("# ");
                out.push_str(clean);
                out.push('\n');
            }
        }
        for (key, value) in properties {
            append_escaped_key(&mut out, key);
            out.push('=');
            append_escaped_value(&mut out, value);
            out.push('\n');
        }
        out
    }

    pub fn format_entry(key: &str, value: &str) -> String {
        let mut out = String::with_capacity(key.len() + value.len() + 4);
        append_escaped_key(&mut out, key);
        out.push('=');
        append_escaped_value(&mut out, value);
        out
    }
}

fn trim_leading_props_whitespace(s: &str) -> &str {
    s.trim_start_matches([' ', '\t', '\x0c'])
}

fn has_odd_trailing_backslashes(s: &str) -> bool {
    let count = s.bytes().rev().take_while(|&b| b == b'\\').count();
    count % 2 != 0
}

fn add_entry(line: &str, result: &mut BTreeMap<String, String>) {
    if line.is_empty() {
        return;
    }
    let (key, value) = parse_key_value(line);
    if !key.is_empty() {
        result.insert(key, value);
    }
}

fn parse_key_value(line: &str) -> (String, String) {
    let mut key = String::new();
    let mut value = String::new();

    let mut idx = read_escaped(line, 0, &mut key, true);
    let bytes = line.as_bytes();
    while idx < bytes.len() && matches!(bytes[idx], b' ' | b'\t' | b'\x0c') {
        idx += 1;
    }
    if idx < bytes.len() && matches!(bytes[idx], b'=' | b':') {
        idx += 1;
        while idx < bytes.len() && matches!(bytes[idx], b' ' | b'\t' | b'\x0c') {
            idx += 1;
        }
    }
    read_escaped(line, idx, &mut value, false);
    (key, value)
}

fn read_escaped(line: &str, start: usize, target: &mut String, stop_at_key_term: bool) -> usize {
    let mut i = start;
    while i < line.len() {
        let ch = line[i..].chars().next().unwrap_or('\0');
        let ch_len = ch.len_utf8();
        if ch != '\\' {
            if stop_at_key_term && matches!(ch, '=' | ':' | ' ' | '\t' | '\x0c') {
                return i;
            }
            target.push(ch);
            i += ch_len;
            continue;
        }
        let next_start = i + 1;
        if next_start >= line.len() {
            return line.len();
        }
        let next = line[next_start..].chars().next().unwrap_or('\0');
        if next == 'u' {
            if let Some(hex) = line.get(next_start + 1..next_start + 5)
                && hex.bytes().all(|b| b.is_ascii_hexdigit())
                && let Ok(code) = u32::from_str_radix(hex, 16)
                && let Some(decoded) = char::from_u32(code)
            {
                target.push(decoded);
                i = next_start + 5;
                continue;
            }
            target.push('\\');
            target.push('u');
            i = next_start + 1;
            continue;
        }
        match next {
            't' => target.push('\t'),
            'r' => target.push('\r'),
            'n' => target.push('\n'),
            'f' => target.push('\x0c'),
            other => target.push(other),
        }
        i = next_start + next.len_utf8();
    }
    i
}

fn append_escaped_key(out: &mut String, key: &str) {
    if key.starts_with(['#', '!']) {
        out.push('\\');
    }
    for ch in key.chars() {
        append_escaped_char(out, ch, true);
    }
}

fn append_escaped_value(out: &mut String, value: &str) {
    let mut leading_spaces = 0usize;
    for b in value.bytes() {
        if b == b' ' {
            out.push_str("\\ ");
            leading_spaces += 1;
        } else {
            break;
        }
    }
    for ch in value[leading_spaces..].chars() {
        append_escaped_char(out, ch, false);
    }
}

fn append_escaped_char(out: &mut String, ch: char, escape_separators: bool) {
    match ch {
        '\\' => out.push_str("\\\\"),
        '\t' => out.push_str("\\t"),
        '\r' => out.push_str("\\r"),
        '\n' => out.push_str("\\n"),
        '\x0c' => out.push_str("\\f"),
        '=' | ':' | ' ' if escape_separators => {
            out.push('\\');
            out.push(ch);
        }
        other => out.push(other),
    }
}

pub struct ServerPropertiesValidator;

impl ServerPropertiesValidator {
    pub fn validate_property(
        key: &str,
        value: &str,
        default_value: Option<&str>,
    ) -> Result<(), String> {
        Self::validate_property_for_language(key, value, default_value, false)
    }

    pub fn validate_property_for_language(
        key: &str,
        value: &str,
        default_value: Option<&str>,
        is_english: bool,
    ) -> Result<(), String> {
        let pick = |zh: &'static str, en: &'static str| if is_english { en } else { zh };
        let val = value.trim();
        let lower_key = key.to_ascii_lowercase();

        match lower_key.as_str() {
            "server-ip" => {
                if val.is_empty() || is_valid_host_or_ip(val) {
                    Ok(())
                } else {
                    Err(pick(
                        "請填入有效的 IP 位址（如 127.0.0.1）或留空以繫結所有網路介面",
                        "Enter a valid IP address (e.g. 127.0.0.1) or leave empty to bind all interfaces",
                    )
                    .to_owned())
                }
            }
            "management-server-host" => {
                if val.is_empty() || is_valid_host_or_ip(val) {
                    Ok(())
                } else {
                    Err(pick(
                        "請填入有效的主機名稱或 IP 位址",
                        "Enter a valid hostname or IP address",
                    )
                    .to_owned())
                }
            }
            "server-port" | "query.port" | "rcon.port" => {
                let msg = if is_english {
                    format!("Port {key} must be between 1 and 65534")
                } else {
                    format!("通訊埠 {key} 必須在 1 到 65534 之間")
                };
                in_range(val, 1, 65_534, &msg)
            }
            "management-server-port" => in_range(
                val,
                0,
                65_535,
                pick(
                    "管理端通訊埠必須介於 0 到 65535 之間（0 為隨機指派）",
                    "Management port must be between 0 and 65535 (0 for random)",
                ),
            ),
            "max-players" => in_range(
                val,
                0,
                i64::from(i32::MAX),
                pick(
                    "最大玩家數量必須為大於或等於 0 的整數",
                    "Max players must be an integer greater than or equal to 0",
                ),
            ),
            "view-distance" | "simulation-distance" => in_range(
                val,
                2,
                32,
                pick(
                    "距離必須介於 2 到 32 之間",
                    "Distance must be between 2 and 32",
                ),
            ),
            "entity-broadcast-range-percentage" => in_range(
                val,
                10,
                1000,
                pick(
                    "實體廣播百分比必須介於 10 到 1000 之間",
                    "Entity broadcast range percentage must be between 10 and 1000",
                ),
            ),
            "function-permission-level" | "op-permission-level" => in_range(
                val,
                0,
                4,
                pick(
                    "權限等級必須介於 0 到 4 之間",
                    "Permission level must be between 0 and 4",
                ),
            ),
            "max-world-size" => in_range(
                val,
                1,
                29_999_984,
                pick(
                    "世界最大半徑必須介於 1 到 29999984 之間",
                    "Max world size must be between 1 and 29999984",
                ),
            ),
            "spawn-protection"
            | "player-idle-timeout"
            | "rate-limit"
            | "chat-spam-threshold-seconds"
            | "command-spam-threshold-seconds"
            | "status-heartbeat-interval" => in_range(
                val,
                0,
                i64::from(i32::MAX),
                pick(
                    "此設定必須為大於或等於 0 的整數",
                    "This setting must be an integer greater than or equal to 0",
                ),
            ),
            "max-tick-time" => in_range(
                val,
                -1,
                i64::MAX,
                pick(
                    "每 tick 最大毫秒數必須為 -1（停用）或大於等於 0 的整數",
                    "Max tick time must be -1 (disabled) or an integer >= 0",
                ),
            ),
            "network-compression-threshold" => in_range(
                val,
                -1,
                i64::from(i32::MAX),
                pick(
                    "網路壓縮門檻值必須為 -1（停用）或大於等於 0 的整數",
                    "Network compression threshold must be -1 (disabled) or an integer >= 0",
                ),
            ),
            "text-filtering-version" => in_range(
                val,
                0,
                1,
                pick(
                    "文字過濾版本必須為 0 或 1",
                    "Text filtering version must be 0 or 1",
                ),
            ),
            "gamemode" => check_options(
                key,
                val,
                &["survival", "creative", "adventure", "spectator"],
                is_english,
            ),
            "difficulty" => check_options(
                key,
                val,
                &["peaceful", "easy", "normal", "hard"],
                is_english,
            ),
            "online-mode"
            | "white-list"
            | "pvp"
            | "allow-flight"
            | "allow-nether"
            | "enable-command-block"
            | "enable-query"
            | "enable-rcon"
            | "hardcore"
            | "enforce-whitelist"
            | "enforce-secure-profile"
            | "spawn-monsters"
            | "spawn-animals"
            | "spawn-npcs" => check_bool(val, is_english),
            _ => {
                if let Some(meta) =
                    crate::properties_metadata::ServerPropertiesMetadata::find(&lower_key)
                {
                    if meta.is_boolean {
                        check_bool(val, is_english)
                    } else if !meta.options.is_empty() {
                        check_options(key, val, meta.options, is_english)
                    } else {
                        validate_by_default_type(
                            val,
                            default_value.unwrap_or(meta.default_value),
                            is_english,
                        )
                    }
                } else {
                    validate_by_default_type(val, default_value.unwrap_or(""), is_english)
                }
            }
        }
    }
}

fn check_options(key: &str, val: &str, options: &[&str], is_english: bool) -> Result<(), String> {
    if options.iter().any(|opt| val.eq_ignore_ascii_case(opt)) {
        Ok(())
    } else if is_english {
        Err(format!("{key} must be one of: {}", options.join(", ")))
    } else {
        Err(format!("{key} 必須為 {} 中的一項", options.join("、")))
    }
}

fn check_bool(val: &str, is_english: bool) -> Result<(), String> {
    if val.eq_ignore_ascii_case("true") || val.eq_ignore_ascii_case("false") {
        Ok(())
    } else if is_english {
        Err("This setting only accepts true or false".to_owned())
    } else {
        Err("此設定僅允許填入 true 或 false".to_owned())
    }
}

fn in_range(val: &str, min: i64, max: i64, error: &str) -> Result<(), String> {
    match val.parse::<i64>() {
        Ok(num) if (min..=max).contains(&num) => Ok(()),
        _ => Err(error.to_owned()),
    }
}

fn validate_by_default_type(
    val: &str,
    default_value: &str,
    is_english: bool,
) -> Result<(), String> {
    if default_value.eq_ignore_ascii_case("true") || default_value.eq_ignore_ascii_case("false") {
        return check_bool(val, is_english);
    }
    if default_value.parse::<i64>().is_ok() {
        return val.parse::<i64>().map(|_| ()).map_err(|_| {
            if is_english {
                "This setting must be an integer value".to_owned()
            } else {
                "此設定必須填入整數數值".to_owned()
            }
        });
    }
    Ok(())
}

fn is_valid_host_or_ip(val: &str) -> bool {
    if val.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if val.contains(':') {
        return val.parse::<Ipv6Addr>().is_ok();
    }
    if val.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return is_strict_ipv4(val);
    }
    !val.is_empty()
        && val.len() <= 253
        && val.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn is_strict_ipv4(val: &str) -> bool {
    let parts: Vec<&str> = val.split('.').collect();
    if parts.len() != 4 {
        return false;
    }
    for part in &parts {
        if part.is_empty() || (part.len() > 1 && part.starts_with('0')) {
            return false;
        }
    }
    val.parse::<Ipv4Addr>().is_ok()
}
