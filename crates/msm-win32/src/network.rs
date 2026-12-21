//! Windows 原生網路介面偵測（支援列舉 VPN 與區網 IPv4 介面，並優先辨識 Radmin VPN）。

use std::collections::HashSet;
use std::net::Ipv4Addr;

/// 網路介面分類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkInterfaceKind {
    Vpn,
    Lan,
}

/// 偵測到的本機 IPv4 介面候選資訊。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkAdapterCandidate {
    /// 介面顯示名稱（例如 Radmin VPN、Tailscale、Ethernet）。
    pub adapter_name: String,
    /// 指派給該介面的 IPv4 位址。
    pub ip: Ipv4Addr,
    /// 介面分類（VPN 或區網）。
    pub kind: NetworkInterfaceKind,
    /// 優先順序（數值越小越優先）。
    pub priority: u8,
    /// 是否為 Radmin VPN。
    pub is_radmin: bool,
}

/// 偵測到的 VPN 介面 IPv4 資訊（相容既有介面）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VpnAdapterInfo {
    /// VPN 介面友善名稱（例如 Radmin VPN）。
    pub adapter_name: String,
    /// 指派給該介面的 IPv4 位址。
    pub ip: Ipv4Addr,
    /// 是否為 Radmin VPN。
    pub is_radmin: bool,
}

/// 列舉本機所有已連線的 IPv4 網路介面（含 VPN 與區網，依優先順序排序並去除重複 IP）。
#[cfg(windows)]
#[must_use]
pub fn enumerate_ipv4_adapters() -> Vec<NetworkAdapterCandidate> {
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    const IF_OPER_STATUS_UP: i32 = 1;

    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut buf_len: u32 = 16 * 1024;
    let mut buffer = vec![0u8; buf_len as usize];

    for _ in 0..3 {
        let rc = unsafe {
            GetAdaptersAddresses(
                AF_INET as u32,
                flags,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>(),
                &mut buf_len,
            )
        };
        if rc == ERROR_BUFFER_OVERFLOW {
            buffer.resize(buf_len as usize, 0);
            continue;
        }
        if rc != NO_ERROR {
            return Vec::new();
        }

        let mut results: Vec<NetworkAdapterCandidate> = Vec::new();
        let mut seen_ips: HashSet<Ipv4Addr> = HashSet::new();
        let mut cur = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();

        while !cur.is_null() {
            let adapter = unsafe { &*cur };
            if adapter.OperStatus == IF_OPER_STATUS_UP {
                let friendly = wide_ptr_to_string(adapter.FriendlyName);
                let desc = wide_ptr_to_string(adapter.Description);
                let combined_lower = format!("{friendly} {desc}").to_ascii_lowercase();

                let mut ua = adapter.FirstUnicastAddress;
                while !ua.is_null() {
                    let unicast = unsafe { &*ua };
                    if !unicast.Address.lpSockaddr.is_null() {
                        let sa = unsafe { &*(unicast.Address.lpSockaddr.cast::<SOCKADDR_IN>()) };
                        if sa.sin_family == AF_INET {
                            let octets = unsafe { sa.sin_addr.S_un.S_un_b };
                            let ip =
                                Ipv4Addr::new(octets.s_b1, octets.s_b2, octets.s_b3, octets.s_b4);
                            if !ip.is_loopback()
                                && !ip.is_link_local()
                                && !ip.is_unspecified()
                                && seen_ips.insert(ip)
                            {
                                if let Some((prio, label, is_radmin)) =
                                    classify_vpn(&combined_lower, &friendly, ip)
                                {
                                    results.push(NetworkAdapterCandidate {
                                        adapter_name: label,
                                        ip,
                                        kind: NetworkInterfaceKind::Vpn,
                                        priority: prio,
                                        is_radmin,
                                    });
                                } else {
                                    let is_virtual = is_virtual_host_adapter(&combined_lower);
                                    let label = if friendly.trim().is_empty() {
                                        "區網 IP".to_owned()
                                    } else {
                                        format!("區網 ({})", friendly.trim())
                                    };
                                    results.push(NetworkAdapterCandidate {
                                        adapter_name: label,
                                        ip,
                                        kind: NetworkInterfaceKind::Lan,
                                        priority: if is_virtual { 20 } else { 10 },
                                        is_radmin: false,
                                    });
                                }
                            }
                        }
                    }
                    ua = unicast.Next;
                }
            }
            cur = adapter.Next;
        }

        results.sort_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then_with(|| a.adapter_name.cmp(&b.adapter_name))
        });
        return results;
    }
    Vec::new()
}

/// 掃描本機已連線的 Windows 網路介面，優先回傳 Radmin VPN 或常見虛擬區網 VPN 的 IPv4 位址。
#[must_use]
pub fn detect_vpn_ipv4() -> Option<VpnAdapterInfo> {
    enumerate_ipv4_adapters()
        .into_iter()
        .find(|c| c.kind == NetworkInterfaceKind::Vpn)
        .map(|c| VpnAdapterInfo {
            adapter_name: c.adapter_name,
            ip: c.ip,
            is_radmin: c.is_radmin,
        })
}

#[cfg(windows)]
fn wide_ptr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 && len < 512 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

/// 判斷是否為僅供虛擬機／容器內部通訊的虛擬網卡（降低優先順序）。
fn is_virtual_host_adapter(combined_lower: &str) -> bool {
    combined_lower.contains("hyper-v")
        || combined_lower.contains("vethernet")
        || combined_lower.contains("wsl")
        || combined_lower.contains("docker")
        || combined_lower.contains("vmware")
        || combined_lower.contains("virtualbox")
        || combined_lower.contains("loopback")
}

/// 優先級越低越優先：1 = Radmin VPN，2 = Tailscale / ZeroTier / Hamachi，3 = WireGuard / OpenVPN。
fn classify_vpn(combined_lower: &str, friendly: &str, ip: Ipv4Addr) -> Option<(u8, String, bool)> {
    let octets = ip.octets();
    if combined_lower.contains("radmin") || (octets[0] == 26 && combined_lower.contains("vpn")) {
        return Some((1, "Radmin VPN".to_owned(), true));
    }
    if combined_lower.contains("tailscale") || (octets[0] == 100 && (64..=127).contains(&octets[1]))
    {
        return Some((2, "Tailscale".to_owned(), false));
    }
    if combined_lower.contains("zerotier") {
        return Some((2, "ZeroTier".to_owned(), false));
    }
    if combined_lower.contains("hamachi") || octets[0] == 25 {
        return Some((2, "Hamachi".to_owned(), false));
    }
    if combined_lower.contains("wireguard")
        || combined_lower.contains("openvpn")
        || combined_lower.contains("tap-windows")
        || combined_lower.contains("wintun")
    {
        let label = if friendly.trim().is_empty() {
            "VPN".to_owned()
        } else {
            friendly.trim().to_owned()
        };
        return Some((3, label, false));
    }
    None
}

/// 非 Windows 編譯環境的相容實作（僅供跨平台檢查與測試）。
#[cfg(not(windows))]
#[must_use]
pub fn enumerate_ipv4_adapters() -> Vec<NetworkAdapterCandidate> {
    let _ = (
        classify_vpn("", "", Ipv4Addr::UNSPECIFIED),
        is_virtual_host_adapter(""),
        HashSet::<Ipv4Addr>::new(),
    );
    Vec::new()
}
