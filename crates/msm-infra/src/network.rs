//! 伺服器網路連線位址與通訊埠狀態探測服務。
//!
//! 安全與選擇原則：
//! 1. 若 server.properties 的 server-ip 已明確指定非空位址，則**僅顯示該指定 IP**，
//!    不額外探測其他 VPN／公網介面，只針對該指定 IP 檢查伺服器設定的 server-port 是否開啟。
//! 2. 若 server-ip 為空，依使用者篩選模式（自動／僅 VPN／僅公網 IP／僅區網）收集候選 IP，
//!    並針對伺服器設定的 server-port 逐一檢查；若有多個候選 IP，優先選取通訊埠確實已開通者。
//! 3. 查詢公網 IP 時僅透過強制 HTTPS + 嚴格 IPv4 解析，不傳送任何主機識別資訊。

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

use msm_win32::{NetworkInterfaceKind, enumerate_ipv4_adapters};
use reqwest::Client;

use crate::logging::AppLogger;

/// 僅允許純文字回傳 IPv4 的 HTTPS 端點清單。
const PUBLIC_IP_ENDPOINTS: &[&str] = &[
    "https://api.ipify.org",
    "https://ipv4.icanhazip.com",
    "https://checkip.amazonaws.com",
];

/// 監控頁 IP 顯示來源篩選模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NetworkFilterMode {
    /// 自動：優先選取指定通訊埠已開啟的候選 IP（順序：VPN → 公網 IP → 區網 IP）。
    #[default]
    Auto,
    /// 僅顯示 VPN 介面（如 Radmin VPN / Tailscale / ZeroTier）。
    VpnOnly,
    /// 僅顯示公網 IP。
    PublicOnly,
    /// 僅顯示本機區網 IP。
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

    #[must_use]
    pub const fn to_index(self) -> i32 {
        match self {
            Self::Auto => 0,
            Self::VpnOnly => 1,
            Self::PublicOnly => 2,
            Self::LanOnly => 3,
        }
    }
}

/// 監控頁網路位址與通訊埠探測結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerNetworkStatus {
    /// 顯示用來源標籤（例如 指定 server-ip、Radmin VPN、公網 IP、區網）。
    pub source_label: String,
    /// 實際偵測到的 IPv4／位址字串（未取得時為空字串）。
    pub ip_address: String,
    /// 遮罩後的位址字串（預設保護實況／截圖隱私）。
    pub masked_ip: String,
    /// 目標通訊埠。
    pub port: u16,
    /// 是否透過 VPN 介面（或伺服器指定 IP）。
    pub is_vpn: bool,
    /// 本機是否已開啟並監聽該通訊埠。
    pub local_port_open: bool,
    /// 透過選定 IP 是否可直接連通該通訊埠。
    pub external_port_open: bool,
    /// 簡短中文通訊埠狀態摘要。
    pub port_status_label: String,
    /// 是否由 server.properties 的 server-ip 強制鎖定。
    pub is_bound_ip: bool,
}

#[derive(Debug, Clone)]
struct CandidateEndpoint {
    label: String,
    ip: Ipv4Addr,
    is_vpn: bool,
    is_public: bool,
    priority: u8,
}

/// 網路探測服務。
pub struct NetworkProbeService;

impl NetworkProbeService {
    /// 以同步阻塞方式執行網路與通訊埠探測（相容舊呼叫端，預設無指定 server-ip 且為自動模式）。
    #[must_use]
    pub fn probe_blocking(port: u16) -> ServerNetworkStatus {
        Self::probe_with_options_blocking(None, port, NetworkFilterMode::Auto)
    }

    /// 依伺服器指定的 server-ip、目標 server-port 與篩選模式同步阻塞執行探測。
    #[must_use]
    pub fn probe_with_options_blocking(
        configured_server_ip: Option<&str>,
        port: u16,
        filter: NetworkFilterMode,
    ) -> ServerNetworkStatus {
        let configured = configured_server_ip
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        if let Ok(rt) = crate::http::client::shared_runtime() {
            return rt.block_on(Self::probe_with_options(
                configured.as_deref(),
                port,
                filter,
            ));
        }
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return ServerNetworkStatus {
                source_label: "網路探測".to_owned(),
                ip_address: configured.clone().unwrap_or_default(),
                masked_ip: configured
                    .as_deref()
                    .map(mask_address)
                    .unwrap_or_else(|| "無法取得".to_owned()),
                port,
                is_vpn: false,
                local_port_open: false,
                external_port_open: false,
                port_status_label: "探測初始化失敗".to_owned(),
                is_bound_ip: configured.is_some(),
            };
        };
        rt.block_on(Self::probe_with_options(
            configured.as_deref(),
            port,
            filter,
        ))
    }

    /// 探測目標伺服器可連線位址與指定通訊埠是否開通。
    pub async fn probe_with_options(
        configured_server_ip: Option<&str>,
        port: u16,
        filter: NetworkFilterMode,
    ) -> ServerNetworkStatus {
        // 1. 若 server.properties 已明確指定 server-ip，嚴格只顯示該 IP 且不額外探測其他 IP
        if let Some(bound_raw) = configured_server_ip
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let target_host = bound_raw.to_owned();
            let port_open = tokio::task::spawn_blocking(move || {
                is_host_port_reachable(&target_host, port, Duration::from_millis(800))
            })
            .await
            .unwrap_or(false);

            let port_status_label = if port_open {
                format!("通訊埠 {port} 已開啟（指定位址可連線）")
            } else {
                format!("指定位址通訊埠 {port} 未開啟")
            };

            AppLogger::info(
                "network",
                format!(
                    "已依 server-ip={}:{port} 單獨探測通訊埠（open={port_open}），未額外偵測其他 IP",
                    mask_address(bound_raw)
                ),
            );

            return ServerNetworkStatus {
                source_label: "指定 server-ip".to_owned(),
                masked_ip: mask_address(bound_raw),
                ip_address: bound_raw.to_owned(),
                port,
                is_vpn: true,
                local_port_open: port_open,
                external_port_open: port_open,
                port_status_label,
                is_bound_ip: true,
            };
        }

        // 2. 未指定 server-ip：先檢查本機 127.0.0.1:port 是否正在監聽
        let local_port_open = tokio::task::spawn_blocking(move || {
            is_tcp_port_reachable(
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                port,
                Duration::from_millis(450),
            )
        })
        .await
        .unwrap_or(false);

        let adapters = enumerate_ipv4_adapters();
        let mut candidates: Vec<CandidateEndpoint> = Vec::new();

        match filter {
            NetworkFilterMode::Auto => {
                for a in &adapters {
                    if a.kind == NetworkInterfaceKind::Vpn {
                        candidates.push(CandidateEndpoint {
                            label: a.adapter_name.clone(),
                            ip: a.ip,
                            is_vpn: true,
                            is_public: false,
                            priority: a.priority,
                        });
                    }
                }
                // 若無任何 VPN 介面或需要比對開啟通訊埠，補充公網 IP 與區網 IP 候選
                if let Some(pub_ip) = fetch_public_ipv4().await {
                    candidates.push(CandidateEndpoint {
                        label: "公網 IP".to_owned(),
                        ip: pub_ip,
                        is_vpn: false,
                        is_public: true,
                        priority: 8,
                    });
                }
                for a in &adapters {
                    if a.kind == NetworkInterfaceKind::Lan {
                        candidates.push(CandidateEndpoint {
                            label: a.adapter_name.clone(),
                            ip: a.ip,
                            is_vpn: false,
                            is_public: false,
                            priority: a.priority.saturating_add(10),
                        });
                    }
                }
            }
            NetworkFilterMode::VpnOnly => {
                for a in &adapters {
                    if a.kind == NetworkInterfaceKind::Vpn {
                        candidates.push(CandidateEndpoint {
                            label: a.adapter_name.clone(),
                            ip: a.ip,
                            is_vpn: true,
                            is_public: false,
                            priority: a.priority,
                        });
                    }
                }
            }
            NetworkFilterMode::PublicOnly => {
                if let Some(pub_ip) = fetch_public_ipv4().await {
                    candidates.push(CandidateEndpoint {
                        label: "公網 IP".to_owned(),
                        ip: pub_ip,
                        is_vpn: false,
                        is_public: true,
                        priority: 1,
                    });
                }
            }
            NetworkFilterMode::LanOnly => {
                for a in &adapters {
                    if a.kind == NetworkInterfaceKind::Lan {
                        candidates.push(CandidateEndpoint {
                            label: a.adapter_name.clone(),
                            ip: a.ip,
                            is_vpn: false,
                            is_public: false,
                            priority: a.priority,
                        });
                    }
                }
            }
        }

        if candidates.is_empty() {
            let empty_label = match filter {
                NetworkFilterMode::VpnOnly => "未偵測到 VPN",
                NetworkFilterMode::PublicOnly => "公網 IP",
                NetworkFilterMode::LanOnly => "區網 IP",
                NetworkFilterMode::Auto => "網路位址",
            };
            let port_status_label = if local_port_open {
                format!("本機 {port} 已監聽（目前篩選無可用位址）")
            } else {
                format!("通訊埠 {port} 未開啟")
            };
            return ServerNetworkStatus {
                source_label: empty_label.to_owned(),
                ip_address: String::new(),
                masked_ip: "無法取得".to_owned(),
                port,
                is_vpn: false,
                local_port_open,
                external_port_open: false,
                port_status_label,
                is_bound_ip: false,
            };
        }

        // 3. 並行檢查所有候選 IP 的目標通訊埠開通狀態；再依優先權選取通訊埠已開啟之最高優先候選
        candidates.sort_by_key(|c| c.priority);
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
        indexed.sort_by_key(|(idx, _, _)| *idx);
        let probed: Vec<(CandidateEndpoint, bool)> = indexed
            .into_iter()
            .map(|(_, cand, open)| (cand, open))
            .collect();

        let Some((selected, selected_open)) = probed
            .iter()
            .find(|(_, open)| *open)
            .cloned()
            .or_else(|| probed.first().cloned())
        else {
            return ServerNetworkStatus {
                source_label: "無法取得".to_owned(),
                ip_address: String::new(),
                masked_ip: "•••.•••.•••.•••".to_owned(),
                port,
                is_vpn: false,
                local_port_open,
                external_port_open: false,
                port_status_label: format!("通訊埠 {port} 無法探測"),
                is_bound_ip: false,
            };
        };

        let ip_str = selected.ip.to_string();
        let port_status_label = if selected_open {
            if selected.is_public {
                format!("通訊埠 {port} 已開啟（公網可連線）")
            } else {
                format!("通訊埠 {port} 已開啟（{} 可連線）", selected.label)
            }
        } else if local_port_open {
            if selected.is_public {
                format!("本機 {port} 已監聽（公網通訊埠未開放或路由器無回環）")
            } else {
                format!(
                    "本機 {port} 已監聽（{} 介面未通，請檢查防火牆）",
                    selected.label
                )
            }
        } else {
            format!("通訊埠 {port} 未開啟")
        };

        AppLogger::info(
            "network",
            format!(
                "網路探測完成：filter={filter:?}, selected={} ({}:{port}), open={selected_open}, candidates={}",
                selected.label,
                mask_ipv4(&ip_str),
                probed.len()
            ),
        );

        ServerNetworkStatus {
            source_label: selected.label,
            masked_ip: mask_ipv4(&ip_str),
            ip_address: ip_str,
            port,
            is_vpn: selected.is_vpn,
            local_port_open,
            external_port_open: selected_open,
            port_status_label,
            is_bound_ip: false,
        }
    }
}

static PUBLIC_IP_CLIENT: std::sync::LazyLock<Option<Client>> = std::sync::LazyLock::new(|| {
    Client::builder()
        .https_only(true)
        .min_tls_version(reqwest::tls::Version::TLS_1_2)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(4))
        .user_agent("MinecraftServerManager/3.0")
        .build()
        .ok()
});

/// 以純 HTTPS 並行競速查詢公網 IPv4（複用 TLS 連線池，限制回應 128 位元組），首個有效 IPv4 即立即返回。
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

/// 嘗試於短逾時內建立 TCP 連線以確認通訊埠是否開啟。
fn is_tcp_port_reachable(ip: IpAddr, port: u16, timeout: Duration) -> bool {
    if port == 0 {
        return false;
    }
    TcpStream::connect_timeout(&SocketAddr::new(ip, port), timeout).is_ok()
}

/// 支援 IPv4 / IPv6 / 主機名稱的短逾時 TCP 連線探測。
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

/// 將 IPv4 遮罩為 •••.•••.•••.123 以保護實況與截圖隱私。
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

/// 遮罩任意位址（IPv4 保留末段，其他主機名稱或 IPv6 保留最後 4 字元）。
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
