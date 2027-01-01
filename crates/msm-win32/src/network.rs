use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkInterfaceKind {
    Vpn,
    Lan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterMedium {
    Vpn,
    Virtual,
    Wifi,
    Ethernet,
    Ppp,
    Other,
}

impl AdapterMedium {
    pub const fn as_english_label(self) -> &'static str {
        match self {
            Self::Vpn => "VPN",
            Self::Virtual => "Virtual",
            Self::Wifi => "Wi-Fi",
            Self::Ethernet => "Ethernet",
            Self::Ppp => "PPP",
            Self::Other => "Network",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkAdapterCandidate {
    pub adapter_name: String,
    pub friendly_name: String,
    pub description: String,
    pub medium: AdapterMedium,
    pub medium_label: &'static str,
    pub network_name: Option<String>,
    pub ip: Ipv4Addr,
    pub kind: NetworkInterfaceKind,
    pub priority: u8,
    pub is_radmin: bool,
}

#[must_use]
pub fn enumerate_ipv4_adapters() -> Vec<NetworkAdapterCandidate> {
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        GetAdaptersAddresses, IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    const IF_OPER_STATUS_UP: i32 = 1;
    const IF_TYPE_PPP: u32 = 23;
    const IF_TYPE_PROP_VIRTUAL: u32 = 53;
    const IF_TYPE_TUNNEL: u32 = 131;

    let wifi_ssids = query_connected_wifi_ssids();
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut buf_len: u32 = 16 * 1024;
    let mut buffer: Vec<u64> = vec![0u64; (buf_len as usize).div_ceil(std::mem::size_of::<u64>())];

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
            buffer.resize(
                (buf_len as usize).div_ceil(std::mem::size_of::<u64>()),
                0u64,
            );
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
                let adapter_guid = ansi_ptr_to_string(adapter.AdapterName).to_ascii_lowercase();
                let friendly = wide_ptr_to_string(adapter.FriendlyName).trim().to_owned();
                let desc = wide_ptr_to_string(adapter.Description).trim().to_owned();
                let combined_lower = format!("{friendly} {desc}").to_ascii_lowercase();
                let if_type = adapter.IfType;
                let network_name = if if_type == IF_TYPE_IEEE80211 {
                    wifi_ssids.get(&adapter_guid).cloned()
                } else {
                    None
                };

                let mut ua = adapter.FirstUnicastAddress;
                while !ua.is_null() {
                    let unicast = unsafe { &*ua };
                    if !unicast.Address.lpSockaddr.is_null()
                        && (unicast.Address.iSockaddrLength as usize)
                            >= std::mem::size_of::<SOCKADDR_IN>()
                    {
                        let sa = unsafe {
                            std::ptr::read_unaligned(
                                unicast.Address.lpSockaddr.cast::<SOCKADDR_IN>(),
                            )
                        };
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
                                        friendly_name: friendly.clone(),
                                        description: desc.clone(),
                                        medium: AdapterMedium::Vpn,
                                        medium_label: AdapterMedium::Vpn.as_english_label(),
                                        network_name: None,
                                        ip,
                                        kind: NetworkInterfaceKind::Vpn,
                                        priority: prio,
                                        is_radmin,
                                    });
                                } else {
                                    let is_virtual = is_virtual_host_adapter(&combined_lower)
                                        || if_type == IF_TYPE_PROP_VIRTUAL
                                        || if_type == IF_TYPE_TUNNEL;
                                    let medium = if is_virtual {
                                        AdapterMedium::Virtual
                                    } else if if_type == IF_TYPE_IEEE80211 {
                                        AdapterMedium::Wifi
                                    } else if if_type == IF_TYPE_ETHERNET_CSMACD {
                                        AdapterMedium::Ethernet
                                    } else if if_type == IF_TYPE_PPP {
                                        AdapterMedium::Ppp
                                    } else {
                                        AdapterMedium::Other
                                    };
                                    let label = if friendly.is_empty() {
                                        "LAN IP".to_owned()
                                    } else {
                                        format!("LAN ({friendly})")
                                    };
                                    results.push(NetworkAdapterCandidate {
                                        adapter_name: label,
                                        friendly_name: friendly.clone(),
                                        description: desc.clone(),
                                        medium,
                                        medium_label: medium.as_english_label(),
                                        network_name: network_name.clone(),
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

        results.sort_unstable_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then_with(|| a.adapter_name.cmp(&b.adapter_name))
        });
        return results;
    }
    Vec::new()
}

fn ansi_ptr_to_string(ptr: *const u8) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while len < 256 && ptr.add(len).read() != 0 {
            len += 1;
        }
        String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned()
    }
}

fn query_connected_wifi_ssids() -> HashMap<String, String> {
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HANDLE};
    use windows_sys::Win32::NetworkManagement::WiFi::{
        WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST, WlanCloseHandle, WlanEnumInterfaces,
        WlanFreeMemory, WlanOpenHandle, WlanQueryInterface, wlan_intf_opcode_current_connection,
    };

    const WLAN_INTERFACE_STATE_CONNECTED: i32 = 1;

    struct WlanHandleGuard(HANDLE);
    impl Drop for WlanHandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WlanCloseHandle(self.0, std::ptr::null());
                }
            }
        }
    }

    struct WlanMemGuard(*const core::ffi::c_void);
    impl Drop for WlanMemGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WlanFreeMemory(self.0);
                }
            }
        }
    }

    let mut map = HashMap::new();
    let mut negotiated_version: u32 = 0;
    let mut client_handle: HANDLE = std::ptr::null_mut();
    let open_rc = unsafe {
        WlanOpenHandle(
            2,
            std::ptr::null(),
            &mut negotiated_version,
            &mut client_handle,
        )
    };
    if open_rc != ERROR_SUCCESS || client_handle.is_null() {
        return map;
    }
    let handle_guard = WlanHandleGuard(client_handle);

    let mut list_ptr: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
    let enum_rc = unsafe { WlanEnumInterfaces(handle_guard.0, std::ptr::null(), &mut list_ptr) };
    if enum_rc != ERROR_SUCCESS {
        return map;
    }
    if list_ptr.is_null() {
        return map;
    }
    let _list_guard = WlanMemGuard(list_ptr.cast());
    if !list_ptr.is_aligned() {
        return map;
    }

    let count = unsafe {
        std::ptr::read_unaligned(
            list_ptr
                .cast::<u8>()
                .add(std::mem::offset_of!(
                    WLAN_INTERFACE_INFO_LIST,
                    dwNumberOfItems
                ))
                .cast::<u32>(),
        )
    } as usize;
    let items_ptr = unsafe {
        list_ptr
            .cast::<u8>()
            .add(std::mem::offset_of!(
                WLAN_INTERFACE_INFO_LIST,
                InterfaceInfo
            ))
            .cast::<windows_sys::Win32::NetworkManagement::WiFi::WLAN_INTERFACE_INFO>()
    };
    for i in 0..count {
        let info = unsafe { std::ptr::read_unaligned(items_ptr.add(i)) };
        if info.isState != WLAN_INTERFACE_STATE_CONNECTED {
            continue;
        }
        let mut data_size: u32 = 0;
        let mut data_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let query_rc = unsafe {
            WlanQueryInterface(
                handle_guard.0,
                &info.InterfaceGuid,
                wlan_intf_opcode_current_connection,
                std::ptr::null(),
                &mut data_size,
                &mut data_ptr,
                std::ptr::null_mut(),
            )
        };
        if query_rc != ERROR_SUCCESS || data_ptr.is_null() {
            continue;
        }
        let _data_guard = WlanMemGuard(data_ptr.cast_const());
        let attrs_ptr = data_ptr.cast::<WLAN_CONNECTION_ATTRIBUTES>();
        if (data_size as usize) < std::mem::size_of::<WLAN_CONNECTION_ATTRIBUTES>()
            || attrs_ptr.is_null()
        {
            continue;
        }
        let attrs = unsafe { std::ptr::read_unaligned(attrs_ptr) };
        let ssid_raw = &attrs.wlanAssociationAttributes.dot11Ssid;
        let ssid_len = (ssid_raw.uSSIDLength as usize).min(ssid_raw.ucSSID.len());
        if ssid_len == 0 {
            continue;
        }
        let ssid = String::from_utf8_lossy(&ssid_raw.ucSSID[..ssid_len])
            .trim()
            .to_owned();
        if !ssid.is_empty() {
            map.insert(format_guid_lower(&info.InterfaceGuid), ssid);
        }
    }
    map
}

fn format_guid_lower(g: &windows_sys::core::GUID) -> String {
    format!(
        "{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}}}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7],
    )
}

fn wide_ptr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while len < 512 && std::ptr::read_unaligned(ptr.add(len)) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

fn is_virtual_host_adapter(combined_lower: &str) -> bool {
    combined_lower.contains("hyper-v")
        || combined_lower.contains("vethernet")
        || combined_lower.contains("wsl")
        || combined_lower.contains("docker")
        || combined_lower.contains("vmware")
        || combined_lower.contains("virtualbox")
        || combined_lower.contains("loopback")
}

fn classify_vpn(combined_lower: &str, friendly: &str, ip: Ipv4Addr) -> Option<(u8, String, bool)> {
    let octets = ip.octets();
    if combined_lower.contains("radmin") || (octets[0] == 26 && combined_lower.contains("vpn")) {
        return Some((1, "Radmin VPN".to_owned(), true));
    }
    if combined_lower.contains("tailscale")
        || (octets[0] == 100
            && (64..=127).contains(&octets[1])
            && (combined_lower.contains("wintun") || combined_lower.contains("wireguard")))
    {
        return Some((2, "Tailscale".to_owned(), false));
    }
    if combined_lower.contains("zerotier") {
        return Some((2, "ZeroTier".to_owned(), false));
    }
    if combined_lower.contains("hamachi")
        || (octets[0] == 25
            && (combined_lower.contains("logmein") || combined_lower.contains("vpn")))
    {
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
