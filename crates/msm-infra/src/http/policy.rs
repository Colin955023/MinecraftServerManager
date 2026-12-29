//! HTTPS 白名單與公開 IP 檢查策略。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use msm_core::{CoreError, CoreResult};
use url::Url;

/// 官方來源網址檢查：僅允許 HTTPS、預設埠 443、無使用者資訊且主機在白名單內。
pub struct TrustedHostPolicy;

impl TrustedHostPolicy {
    /// 驗證網址是否符合受信任來源條件，成功時回傳解析後之 Url。
    pub fn validate_https_url(raw_url: &str, allowed_hosts: &[&str]) -> CoreResult<Url> {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            return Err(CoreError::http("網址不可為空"));
        }
        let parsed =
            Url::parse(trimmed).map_err(|e| CoreError::http(format!("網址格式無效：{e}")))?;
        if parsed.scheme() != "https" {
            return Err(CoreError::http(format!("拒絕非 HTTPS 連線：{trimmed}")));
        }
        if parsed.port().is_some_and(|p| p != 443) {
            return Err(CoreError::http(format!(
                "拒絕非預設 HTTPS 通訊埠：{trimmed}"
            )));
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(CoreError::http("拒絕包含使用者資訊的網址"));
        }
        let Some(host) = parsed.host_str() else {
            return Err(CoreError::http("網址缺少主機名稱"));
        };
        let host_trimmed = host.trim_end_matches('.');
        if HttpUrlPolicy::is_localhost_name(host_trimmed) {
            return Err(CoreError::http("拒絕連線至本機主機名稱"));
        }
        if !allowed_hosts.iter().any(|allowed| {
            allowed
                .trim_end_matches('.')
                .eq_ignore_ascii_case(host_trimmed)
        }) {
            return Err(CoreError::http(format!(
                "主機 {host_trimmed} 不在允許的白名單內"
            )));
        }
        if let Ok(ip) = host_trimmed.parse::<IpAddr>()
            && !HttpUrlPolicy::is_public_ip(ip)
        {
            return Err(CoreError::http(format!("拒絕連線至非公開位址：{ip}")));
        }
        Ok(parsed)
    }

    /// 判斷網址是否受信任。
    pub fn is_trusted(raw_url: &str, allowed_hosts: &[&str]) -> bool {
        Self::validate_https_url(raw_url, allowed_hosts).is_ok()
    }

    /// 驗證供系統瀏覽器開啟的外部 HTTPS 網址（不含使用者資訊與控制字元）。
    pub fn parse_external_https(raw_url: &str) -> CoreResult<Url> {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            return Err(CoreError::http("網址不可為空"));
        }
        if trimmed.chars().any(char::is_control) {
            return Err(CoreError::http("網址不可包含控制字元"));
        }
        let parsed =
            Url::parse(trimmed).map_err(|e| CoreError::http(format!("網址格式無效：{e}")))?;
        if parsed.scheme() != "https" {
            return Err(CoreError::http("僅允許開啟 HTTPS 連結"));
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(CoreError::http("拒絕包含使用者資訊的網址"));
        }
        if parsed.host_str().is_none() {
            return Err(CoreError::http("網址缺少主機名稱"));
        }
        Ok(parsed)
    }
}

/// 公開網路位址檢查（防 SSRF 存取本機、私網與保留網段）。
pub struct HttpUrlPolicy;

impl HttpUrlPolicy {
    /// 判斷主機名稱是否為本機保留名稱。
    pub fn is_localhost_name(host: &str) -> bool {
        let lower = host.trim_end_matches('.').to_ascii_lowercase();
        lower == "localhost" || lower.ends_with(".localhost")
    }

    /// 判斷 IP 是否為公開可路由單播位址。
    pub fn is_public_ip(ip: IpAddr) -> bool {
        match ip {
            IpAddr::V4(v4) => is_public_ipv4(v4),
            IpAddr::V6(v6) => is_public_ipv6(v6),
        }
    }
}

fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    let a = octets[0];
    let b = octets[1];
    let c = octets[2];

    // 0.0.0.0/8, 10.0.0.0/8, 100.64.0.0/10 (CGNAT), 127.0.0.0/8
    if a == 0 || a == 10 || a == 127 || (a == 100 && (64..=127).contains(&b)) {
        return false;
    }
    // 169.254.0.0/16 (Link-local), 172.16.0.0/12
    if (a == 169 && b == 254) || (a == 172 && (16..=31).contains(&b)) {
        return false;
    }
    // 192.0.0.0/24, 192.0.2.0/24, 192.88.99.0/24, 192.168.0.0/16
    if a == 192 && ((b == 0 && (c == 0 || c == 2)) || (b == 88 && c == 99) || b == 168) {
        return false;
    }
    // 198.18.0.0/15, 198.51.100.0/24, 203.0.113.0/24
    if (a == 198 && ((18..=19).contains(&b) || (b == 51 && c == 100)))
        || (a == 203 && b == 0 && c == 113)
    {
        return false;
    }
    // 224.0.0.0/4 (Multicast), 240.0.0.0/4 (Reserved & Broadcast)
    a < 224
}

fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(mapped_v4) = ip.to_ipv4_mapped() {
        return is_public_ipv4(mapped_v4);
    }

    let segments = ip.segments();
    // NAT64 64:ff9b::/96：檢查內嵌 IPv4
    if segments[0] == 0x0064
        && segments[1] == 0xff9b
        && segments[2] == 0
        && segments[3] == 0
        && segments[4] == 0
        && segments[5] == 0
    {
        let octets = ip.octets();
        let embedded = Ipv4Addr::new(octets[12], octets[13], octets[14], octets[15]);
        return is_public_ipv4(embedded);
    }
    // 6to4 2002::/16：檢查內嵌 IPv4
    if segments[0] == 0x2002 {
        let octets = ip.octets();
        let embedded = Ipv4Addr::new(octets[2], octets[3], octets[4], octets[5]);
        return is_public_ipv4(embedded);
    }

    // 僅允許全球單播 2000::/3（自動排除 ::, ::1, fc00::/7 ULA, fe80::/10, ff00::/8）
    if (segments[0] & 0xe000) != 0x2000 {
        return false;
    }
    // 排除 2001::/23（IETF 協定指派含 Teredo、基準測試）
    if segments[0] == 0x2001 && (segments[1] & 0xfe00) == 0 {
        return false;
    }
    // 排除 2001:db8::/32（文件範例）
    if segments[0] == 0x2001 && segments[1] == 0x0db8 {
        return false;
    }
    // 排除 3fff::/20（文件範例）
    if segments[0] == 0x3fff && (segments[1] & 0xf000) == 0 {
        return false;
    }
    true
}
