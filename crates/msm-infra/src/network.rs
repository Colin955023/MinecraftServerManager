use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

use msm_win32::{NetworkAdapterCandidate, NetworkInterfaceKind, enumerate_ipv4_adapters};
use reqwest::Client;

use crate::logging::AppLogger;

const PUBLIC_IP_ENDPOINTS: &[&str] = &[
    "https://api.ipify.org",
    "https://ipv4.icanhazip.com",
    "https://checkip.amazonaws.com",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NetworkFilterMode {
    #[default]
    Auto,
    VpnOnly,
    PublicOnly,
    LanOnly,
}

impl NetworkFilterMode {
    #[must_use]
    pub const fn from_index(index: i32) -> Self {
        match index {
            1 => Self::VpnOnly,
            2 => Self::PublicOnly,
            3 => Self::LanOnly,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkCandidateInfo {
    pub id: String,
    pub label: String,
    pub adapter_detail: String,
    pub network_name: String,
    pub ip_address: String,
    pub masked_ip: String,
    pub is_vpn: bool,
    pub is_public: bool,
    pub port_open: bool,
    pub port_status_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerNetworkStatus {
    pub source_label: String,
    pub adapter_detail: String,
    pub network_name: String,
    pub ip_address: String,
    pub masked_ip: String,
    pub port: u16,
    pub is_vpn: bool,
    pub local_port_open: bool,
    pub external_port_open: bool,
    pub port_status_label: String,
    pub is_bound_ip: bool,
    pub candidates: Vec<NetworkCandidateInfo>,
    pub selected_candidate_id: String,
}

#[derive(Debug, Clone)]
struct CandidateEndpoint {
    id: String,
    label: String,
    adapter_detail: String,
    network_name: String,
    ip: Ipv4Addr,
    is_vpn: bool,
    is_public: bool,
    priority: u8,
}

fn localized_medium_label(adapter: &NetworkAdapterCandidate, is_english: bool) -> &'static str {
    if is_english {
        adapter.medium.as_english_label()
    } else {
        match adapter.medium {
            msm_win32::AdapterMedium::Vpn => "VPN",
            msm_win32::AdapterMedium::Virtual => "虛擬介面",
            msm_win32::AdapterMedium::Wifi => "Wi-Fi",
            msm_win32::AdapterMedium::Ethernet => "有線網路",
            msm_win32::AdapterMedium::Ppp => "PPP",
            msm_win32::AdapterMedium::Other => "網路介面",
        }
    }
}

fn localized_adapter_label(adapter: &NetworkAdapterCandidate, is_english: bool) -> String {
    if adapter.kind == NetworkInterfaceKind::Vpn {
        return adapter.adapter_name.clone();
    }
    let friendly = adapter.friendly_name.trim();
    if is_english {
        if friendly.is_empty() {
            "LAN IP".to_owned()
        } else {
            format!("LAN ({friendly})")
        }
    } else if friendly.is_empty() {
        "區網 IP".to_owned()
    } else {
        format!("區網 ({friendly})")
    }
}

fn format_adapter_detail(adapter: &NetworkAdapterCandidate, is_english: bool) -> String {
    let medium = localized_medium_label(adapter, is_english);
    let label = localized_adapter_label(adapter, is_english);
    let mut parts: Vec<&str> = Vec::with_capacity(3);
    parts.push(medium);
    let friendly = adapter.friendly_name.trim();
    if !friendly.is_empty() && friendly != label && friendly != medium {
        parts.push(friendly);
    }
    let desc = adapter.description.trim();
    if !desc.is_empty() && desc != friendly && desc != label {
        parts.push(desc);
    }
    parts.join(" · ")
}

pub struct NetworkProbeService;

impl NetworkProbeService {
    #[must_use]
    pub fn probe_with_options_blocking(
        configured_server_ip: Option<&str>,
        port: u16,
        filter: NetworkFilterMode,
    ) -> ServerNetworkStatus {
        Self::probe_with_options_blocking_for_language(configured_server_ip, port, filter, false)
    }

    #[must_use]
    pub fn probe_with_options_blocking_for_language(
        configured_server_ip: Option<&str>,
        port: u16,
        filter: NetworkFilterMode,
        is_english: bool,
    ) -> ServerNetworkStatus {
        let configured = configured_server_ip
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        if let Ok(rt) = crate::http::client::shared_runtime() {
            return rt.block_on(Self::probe_with_options_for_language(
                configured.as_deref(),
                port,
                filter,
                is_english,
            ));
        }
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return ServerNetworkStatus {
                source_label: if is_english {
                    "Network Probe"
                } else {
                    "網路探測"
                }
                .to_owned(),
                adapter_detail: String::new(),
                network_name: String::new(),
                ip_address: configured.clone().unwrap_or_default(),
                masked_ip: configured.as_deref().map(mask_address).unwrap_or_else(|| {
                    if is_english {
                        "Unavailable"
                    } else {
                        "無法取得"
                    }
                    .to_owned()
                }),
                port,
                is_vpn: false,
                local_port_open: false,
                external_port_open: false,
                port_status_label: if is_english {
                    "Probe initialization failed"
                } else {
                    "探測初始化失敗"
                }
                .to_owned(),
                is_bound_ip: configured.is_some(),
                candidates: Vec::new(),
                selected_candidate_id: String::new(),
            };
        };
        rt.block_on(Self::probe_with_options_for_language(
            configured.as_deref(),
            port,
            filter,
            is_english,
        ))
    }

    pub async fn probe_with_options(
        configured_server_ip: Option<&str>,
        port: u16,
        filter: NetworkFilterMode,
    ) -> ServerNetworkStatus {
        Self::probe_with_options_for_language(configured_server_ip, port, filter, false).await
    }

    pub async fn probe_with_options_for_language(
        configured_server_ip: Option<&str>,
        port: u16,
        filter: NetworkFilterMode,
        is_english: bool,
    ) -> ServerNetworkStatus {
        if let Some(bound_raw) = configured_server_ip
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Self::probe_bound_server_ip(bound_raw, port, is_english).await;
        }

        let local_port_open = tokio::task::spawn_blocking(move || {
            is_tcp_port_reachable(
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                port,
                Duration::from_millis(450),
            )
        })
        .await
        .unwrap_or(false);

        let candidates = Self::collect_candidate_endpoints(filter, is_english).await;
        if candidates.is_empty() {
            let empty_label = if is_english {
                match filter {
                    NetworkFilterMode::VpnOnly => "No VPN Detected",
                    NetworkFilterMode::PublicOnly => "Public IP",
                    NetworkFilterMode::LanOnly => "LAN IP",
                    NetworkFilterMode::Auto => "Network Address",
                }
            } else {
                match filter {
                    NetworkFilterMode::VpnOnly => "未偵測到 VPN",
                    NetworkFilterMode::PublicOnly => "公網 IP",
                    NetworkFilterMode::LanOnly => "區網 IP",
                    NetworkFilterMode::Auto => "網路位址",
                }
            };
            let port_status_label = if local_port_open {
                if is_english {
                    format!("Local port {port} listening (no address matches filter)")
                } else {
                    format!("本機 {port} 已監聽（目前篩選無可用位址）")
                }
            } else if is_english {
                format!("Port {port} closed")
            } else {
                format!("通訊埠 {port} 未開啟")
            };
            return ServerNetworkStatus {
                source_label: empty_label.to_owned(),
                adapter_detail: String::new(),
                network_name: String::new(),
                ip_address: String::new(),
                masked_ip: if is_english {
                    "Unavailable"
                } else {
                    "無法取得"
                }
                .to_owned(),
                port,
                is_vpn: false,
                local_port_open,
                external_port_open: false,
                port_status_label,
                is_bound_ip: false,
                candidates: Vec::new(),
                selected_candidate_id: String::new(),
            };
        }

        let probed = Self::probe_candidates_parallel(candidates, port, local_port_open).await;
        let Some((selected, selected_open)) = probed
            .iter()
            .find(|(_, open)| *open)
            .cloned()
            .or_else(|| probed.first().cloned())
        else {
            return ServerNetworkStatus {
                source_label: if is_english {
                    "Unavailable"
                } else {
                    "無法取得"
                }
                .to_owned(),
                adapter_detail: String::new(),
                network_name: String::new(),
                ip_address: String::new(),
                masked_ip: "•••.•••.•••.•••".to_owned(),
                port,
                is_vpn: false,
                local_port_open,
                external_port_open: false,
                port_status_label: if is_english {
                    format!("Port {port} probe failed")
                } else {
                    format!("通訊埠 {port} 無法探測")
                },
                is_bound_ip: false,
                candidates: Vec::new(),
                selected_candidate_id: String::new(),
            };
        };

        let candidate_infos: Vec<NetworkCandidateInfo> = probed
            .iter()
            .map(|(cand, open)| {
                let ip_s = cand.ip.to_string();
                NetworkCandidateInfo {
                    id: cand.id.clone(),
                    label: cand.label.clone(),
                    adapter_detail: cand.adapter_detail.clone(),
                    network_name: cand.network_name.clone(),
                    masked_ip: mask_ipv4(&ip_s),
                    ip_address: ip_s,
                    is_vpn: cand.is_vpn,
                    is_public: cand.is_public,
                    port_open: *open,
                    port_status_label: Self::format_port_status_label(
                        cand,
                        port,
                        *open,
                        local_port_open,
                        is_english,
                    ),
                }
            })
            .collect();

        let ip_str = selected.ip.to_string();
        let port_status_label = Self::format_port_status_label(
            &selected,
            port,
            selected_open,
            local_port_open,
            is_english,
        );

        AppLogger::info(
            "network",
            format!(
                "Network probe finished: filter={filter:?}, selected={} ({}:{port}), open={selected_open}, candidates={}",
                selected.label,
                mask_ipv4(&ip_str),
                probed.len()
            ),
        );

        ServerNetworkStatus {
            source_label: selected.label,
            adapter_detail: selected.adapter_detail,
            network_name: selected.network_name,
            masked_ip: mask_ipv4(&ip_str),
            ip_address: ip_str,
            port,
            is_vpn: selected.is_vpn,
            local_port_open,
            external_port_open: selected_open,
            port_status_label,
            is_bound_ip: false,
            candidates: candidate_infos,
            selected_candidate_id: selected.id,
        }
    }

    async fn probe_bound_server_ip(
        bound_raw: &str,
        port: u16,
        is_english: bool,
    ) -> ServerNetworkStatus {
        let trimmed = bound_raw.trim();
        let matched_adapter = trimmed
            .parse::<Ipv4Addr>()
            .ok()
            .and_then(|ip| enumerate_ipv4_adapters().into_iter().find(|a| a.ip == ip));
        let is_loopback = trimmed.eq_ignore_ascii_case("localhost")
            || trimmed.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
        let allow_auto_probe = is_loopback || matched_adapter.is_some();

        let port_open = if allow_auto_probe {
            let target_host = trimmed.to_owned();
            tokio::task::spawn_blocking(move || {
                is_host_port_reachable(&target_host, port, Duration::from_millis(800))
            })
            .await
            .unwrap_or(false)
        } else {
            false
        };

        let (adapter_detail, network_name, is_vpn) = match &matched_adapter {
            Some(a) => (
                if is_english {
                    format!(
                        "Adapter: {} · {}",
                        localized_adapter_label(a, true),
                        format_adapter_detail(a, true)
                    )
                } else {
                    format!(
                        "對應介面：{} · {}",
                        localized_adapter_label(a, false),
                        format_adapter_detail(a, false)
                    )
                },
                a.network_name.clone().unwrap_or_default(),
                a.kind == NetworkInterfaceKind::Vpn,
            ),
            None => (
                if is_english {
                    "Manually bound address (no local adapter match)"
                } else {
                    "手動指定連線位址（未比對到本機介面卡）"
                }
                .to_owned(),
                String::new(),
                true,
            ),
        };

        let port_status_label = if !allow_auto_probe {
            if is_english {
                format!("Skipped auto-probe for non-local address (port {port})")
            } else {
                format!("已略過非本機位址自動探測（通訊埠 {port}）")
            }
        } else if port_open {
            if is_english {
                format!("Port {port} open (bound address reachable)")
            } else {
                format!("通訊埠 {port} 已開啟（指定位址可連線）")
            }
        } else if is_english {
            format!("Port {port} closed on bound address")
        } else {
            format!("指定位址通訊埠 {port} 未開啟")
        };

        AppLogger::info(
            "network",
            format!(
                "Probed bound server-ip={}:{port} (open={port_open}) without scanning other interfaces",
                mask_address(bound_raw)
            ),
        );

        ServerNetworkStatus {
            source_label: if is_english {
                "Bound server-ip"
            } else {
                "指定 server-ip"
            }
            .to_owned(),
            adapter_detail,
            network_name,
            masked_ip: mask_address(bound_raw),
            ip_address: bound_raw.to_owned(),
            port,
            is_vpn,
            local_port_open: port_open,
            external_port_open: port_open,
            port_status_label,
            is_bound_ip: true,
            candidates: Vec::new(),
            selected_candidate_id: String::new(),
        }
    }

    async fn collect_candidate_endpoints(
        filter: NetworkFilterMode,
        is_english: bool,
    ) -> Vec<CandidateEndpoint> {
        let adapters = enumerate_ipv4_adapters();
        let mut candidates: Vec<CandidateEndpoint> = Vec::new();
        let push_vpn = |out: &mut Vec<CandidateEndpoint>| {
            for a in &adapters {
                if a.kind == NetworkInterfaceKind::Vpn {
                    out.push(CandidateEndpoint {
                        id: format!("ip:{}", a.ip),
                        label: localized_adapter_label(a, is_english),
                        adapter_detail: format_adapter_detail(a, is_english),
                        network_name: a.network_name.clone().unwrap_or_default(),
                        ip: a.ip,
                        is_vpn: true,
                        is_public: false,
                        priority: a.priority,
                    });
                }
            }
        };
        let push_lan = |out: &mut Vec<CandidateEndpoint>, priority_offset: u8| {
            for a in &adapters {
                if a.kind == NetworkInterfaceKind::Lan {
                    out.push(CandidateEndpoint {
                        id: format!("ip:{}", a.ip),
                        label: localized_adapter_label(a, is_english),
                        adapter_detail: format_adapter_detail(a, is_english),
                        network_name: a.network_name.clone().unwrap_or_default(),
                        ip: a.ip,
                        is_vpn: false,
                        is_public: false,
                        priority: a.priority.saturating_add(priority_offset),
                    });
                }
            }
        };
        let public_label = if is_english { "Public IP" } else { "公網 IP" };
        let public_detail = if is_english {
            "External public address (HTTPS probe)"
        } else {
            "外部公網位址（HTTPS 探測）"
        };

        match filter {
            NetworkFilterMode::Auto => {
                push_vpn(&mut candidates);
                if let Some(pub_ip) = fetch_public_ipv4().await {
                    candidates.push(CandidateEndpoint {
                        id: "public".to_owned(),
                        label: public_label.to_owned(),
                        adapter_detail: public_detail.to_owned(),
                        network_name: String::new(),
                        ip: pub_ip,
                        is_vpn: false,
                        is_public: true,
                        priority: 8,
                    });
                }
                push_lan(&mut candidates, 10);
            }
            NetworkFilterMode::VpnOnly => push_vpn(&mut candidates),
            NetworkFilterMode::PublicOnly => {
                if let Some(pub_ip) = fetch_public_ipv4().await {
                    candidates.push(CandidateEndpoint {
                        id: "public".to_owned(),
                        label: public_label.to_owned(),
                        adapter_detail: public_detail.to_owned(),
                        network_name: String::new(),
                        ip: pub_ip,
                        is_vpn: false,
                        is_public: true,
                        priority: 1,
                    });
                }
            }
            NetworkFilterMode::LanOnly => push_lan(&mut candidates, 0),
        }
        candidates
    }

    async fn probe_candidates_parallel(
        mut candidates: Vec<CandidateEndpoint>,
        port: u16,
        local_port_open: bool,
    ) -> Vec<(CandidateEndpoint, bool)> {
        candidates.sort_unstable_by_key(|c| c.priority);
        let mut join_set = tokio::task::JoinSet::new();
        for (idx, cand) in candidates.into_iter().enumerate() {
            let ip = cand.ip;
            let timeout = if cand.is_public {
                Duration::from_millis(900)
            } else {
                Duration::from_millis(500)
            };
            let skip_probe = cand.is_public && !local_port_open;
            join_set.spawn(async move {
                let open = if skip_probe {
                    false
                } else {
                    tokio::task::spawn_blocking(move || {
                        is_tcp_port_reachable(IpAddr::V4(ip), port, timeout)
                    })
                    .await
                    .unwrap_or(false)
                };
                (idx, cand, open)
            });
        }
        let mut indexed: Vec<(usize, CandidateEndpoint, bool)> = Vec::new();
        while let Some(res) = join_set.join_next().await {
            if let Ok(item) = res {
                indexed.push(item);
            }
        }
        indexed.sort_unstable_by_key(|(idx, _, _)| *idx);
        indexed
            .into_iter()
            .map(|(_, cand, open)| (cand, open))
            .collect()
    }

    fn format_port_status_label(
        selected: &CandidateEndpoint,
        port: u16,
        selected_open: bool,
        local_port_open: bool,
        is_english: bool,
    ) -> String {
        if selected_open {
            if selected.is_public {
                if is_english {
                    format!("Port {port} open (publicly reachable)")
                } else {
                    format!("通訊埠 {port} 已開啟（公網可連線）")
                }
            } else if is_english {
                format!("Port {port} open ({} reachable)", selected.label)
            } else {
                format!("通訊埠 {port} 已開啟（{} 可連線）", selected.label)
            }
        } else if local_port_open {
            if selected.is_public {
                if is_english {
                    format!("Local port {port} listening (public port closed or no NAT loopback)")
                } else {
                    format!("本機 {port} 已監聽（公網通訊埠未開放或路由器無回環）")
                }
            } else if is_english {
                format!(
                    "Local port {port} listening ({} unreachable; check firewall)",
                    selected.label
                )
            } else {
                format!(
                    "本機 {port} 已監聽（{} 介面未通，請檢查防火牆）",
                    selected.label
                )
            }
        } else if is_english {
            format!("Port {port} closed")
        } else {
            format!("通訊埠 {port} 未開啟")
        }
    }
}

static PUBLIC_IP_CLIENT: std::sync::LazyLock<Option<Client>> = std::sync::LazyLock::new(|| {
    Client::builder()
        .https_only(true)
        .min_tls_version(reqwest::tls::Version::TLS_1_2)
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(std::sync::Arc::new(crate::http::PublicIpDnsResolver))
        .timeout(Duration::from_secs(4))
        .user_agent("MinecraftServerManager/3.0")
        .build()
        .ok()
});

async fn fetch_public_ipv4() -> Option<Ipv4Addr> {
    let client = PUBLIC_IP_CLIENT.as_ref()?.clone();
    let mut join_set = tokio::task::JoinSet::new();
    for &url in PUBLIC_IP_ENDPOINTS {
        let cli = client.clone();
        join_set.spawn(async move {
            let mut resp = cli.get(url).send().await.ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let mut buf = Vec::with_capacity(64);
            while let Ok(Some(chunk)) = resp.chunk().await {
                if buf.len().saturating_add(chunk.len()) > 128 {
                    return None;
                }
                buf.extend_from_slice(&chunk);
            }
            let text = std::str::from_utf8(&buf).ok()?;
            text.trim().parse::<Ipv4Addr>().ok()
        });
    }
    while let Some(res) = join_set.join_next().await {
        if let Ok(Some(ip)) = res {
            join_set.abort_all();
            return Some(ip);
        }
    }
    None
}

fn is_tcp_port_reachable(ip: IpAddr, port: u16, timeout: Duration) -> bool {
    if port == 0 {
        return false;
    }
    TcpStream::connect_timeout(&SocketAddr::new(ip, port), timeout).is_ok()
}

fn is_host_port_reachable(host: &str, port: u16, timeout: Duration) -> bool {
    use std::net::ToSocketAddrs;
    if port == 0 || host.trim().is_empty() {
        return false;
    }
    if let Ok(ip) = host.trim().parse::<IpAddr>() {
        return is_tcp_port_reachable(ip, port, timeout);
    }
    let Ok(addrs) = (host.trim(), port).to_socket_addrs() else {
        return false;
    };
    for addr in addrs.take(4) {
        if TcpStream::connect_timeout(&addr, timeout).is_ok() {
            return true;
        }
    }
    false
}

#[must_use]
pub fn mask_ipv4(ip: &str) -> String {
    let mut parts = ip.split('.');
    match (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) {
        (Some(_), Some(_), Some(_), Some(last), None) => format!("•••.•••.•••.{last}"),
        _ => "•••.•••.•••.•••".to_owned(),
    }
}

#[must_use]
pub fn mask_address(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.parse::<Ipv4Addr>().is_ok() {
        return mask_ipv4(trimmed);
    }
    let char_count = trimmed.chars().count();
    if char_count <= 4 {
        "••••".to_owned()
    } else {
        let tail_start = trimmed
            .char_indices()
            .nth(char_count - 4)
            .map_or(0, |(idx, _)| idx);
        format!("••••{}", &trimmed[tail_start..])
    }
}
