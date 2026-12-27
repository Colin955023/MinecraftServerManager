//! 安全 HTTPS 下載用戶端（強制 TLS 1.2+、手動白名單重導向、熔斷限流與串流雜湊驗證）。

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use msm_core::{CoreError, CoreResult, DownloadExpectation, HashAlgorithm, HttpPort};
use msm_win32::fs_handle::replace_file_atomic;
use reqwest::{
    Client, Response, StatusCode,
    dns::{Addrs, Name, Resolve, Resolving},
    header::{LOCATION, USER_AGENT},
    redirect::Policy,
    tls::Version,
};
use sha2::{Digest, Sha256, Sha512};
use url::Url;

use crate::fs::SafeFileSystem;
use crate::http::circuit_breaker::HostCircuitBreaker;
use crate::http::policy::{HttpUrlPolicy, TrustedHostPolicy};
use crate::http::rate_limiter::HostRateLimitPacer;

/// 最大手動重導向跳數。
pub const MAX_REDIRECT_HOPS: usize = 5;

static SHARED_HTTP_RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
static SHARED_HTTP_CLIENT: OnceLock<Client> = OnceLock::new();
static SHARED_CIRCUIT_BREAKER: OnceLock<HostCircuitBreaker> = OnceLock::new();
static SHARED_RATE_PACER: OnceLock<HostRateLimitPacer> = OnceLock::new();

pub(crate) fn shared_runtime() -> CoreResult<&'static tokio::runtime::Runtime> {
    if let Some(rt) = SHARED_HTTP_RUNTIME.get() {
        return Ok(rt);
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("msm-http")
        .enable_all()
        .build()
        .map_err(|e| CoreError::http(format!("建立非同步執行環境失敗：{e}")))?;
    Ok(SHARED_HTTP_RUNTIME.get_or_init(|| rt))
}

fn shared_breaker() -> &'static HostCircuitBreaker {
    SHARED_CIRCUIT_BREAKER.get_or_init(HostCircuitBreaker::default)
}

fn shared_pacer() -> &'static HostRateLimitPacer {
    SHARED_RATE_PACER.get_or_init(HostRateLimitPacer::default)
}

struct PublicIpDnsResolver;

impl Resolve for PublicIpDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { Box::new(e) })?
                .collect();
            if addrs.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!("主機 {host} 未解析到任何位址"),
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }
            for addr in &addrs {
                if !HttpUrlPolicy::is_public_ip(addr.ip()) {
                    return Err(Box::new(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        format!("主機 {host} 解析到非公開位址：{}", addr.ip()),
                    ))
                        as Box<dyn std::error::Error + Send + Sync>);
                }
            }
            let iter: Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

fn shared_http_client() -> CoreResult<&'static Client> {
    if let Some(c) = SHARED_HTTP_CLIENT.get() {
        return Ok(c);
    }
    let client = Client::builder()
        .min_tls_version(Version::TLS_1_2)
        .redirect(Policy::none())
        .dns_resolver(Arc::new(PublicIpDnsResolver))
        .connect_timeout(Duration::from_secs(10))
        .pool_idle_timeout(Duration::from_secs(90))
        .pool_max_idle_per_host(6)
        .build()
        .map_err(|e| CoreError::http(format!("建立共用 HTTP 用戶端失敗：{e}")))?;
    Ok(SHARED_HTTP_CLIENT.get_or_init(|| client))
}

/// 支援熔斷、限流與雜湊串流驗證的安全 HTTP 用戶端（共用全域 Tokio 執行期、熔斷器與限流器）。
pub struct HttpDownloadClient {
    client: &'static Client,
    user_agent: String,
    timeout: Duration,
    runtime: &'static tokio::runtime::Runtime,
    breaker: &'static HostCircuitBreaker,
    pacer: &'static HostRateLimitPacer,
}

impl HttpDownloadClient {
    /// 建立預設用戶端（強制 TLS 1.2+、停用自動重導向、共用全域連線池／Tokio 執行期與熔斷／限流狀態）。
    pub fn new(user_agent: &str, timeout: Duration) -> CoreResult<Self> {
        let client = shared_http_client()?;
        let runtime = shared_runtime()?;

        Ok(Self {
            client,
            user_agent: user_agent.to_owned(),
            timeout,
            runtime,
            breaker: shared_breaker(),
            pacer: shared_pacer(),
        })
    }

    /// 執行安全 GET 並驗證每跳重導向主機與公開 IP。
    pub async fn send_get_with_redirects(
        &self,
        initial_url: &str,
        allowed_hosts: &[&str],
    ) -> CoreResult<Response> {
        let mut current = TrustedHostPolicy::parse_trusted(initial_url, allowed_hosts)?;

        for hop in 0..=MAX_REDIRECT_HOPS {
            let host = current
                .host_str()
                .ok_or_else(|| CoreError::http("網址缺少主機名稱"))?
                .to_owned();

            if self.breaker.is_open(&host) {
                return Err(CoreError::http(format!("主機 {host} 暫時熔斷中")));
            }
            self.pacer.wait_if_needed(&host).await;
            ensure_ip_literal_public(&host)?;

            let send_fut = self
                .client
                .get(current.clone())
                .header(USER_AGENT, &self.user_agent)
                .send();
            let response = match tokio::time::timeout(self.timeout, send_fut).await {
                Ok(Ok(resp)) => {
                    if is_circuit_failure_status(resp.status()) {
                        self.breaker.record_failure(&host);
                    } else {
                        self.breaker.record_success(&host);
                    }
                    self.pacer.observe_response_at(
                        &host,
                        resp.headers(),
                        std::time::Instant::now(),
                    );
                    resp
                }
                Ok(Err(err)) => {
                    self.breaker.record_failure(&host);
                    return Err(CoreError::http(format!("連線至 {host} 失敗：{err}")));
                }
                Err(_) => {
                    self.breaker.record_failure(&host);
                    return Err(CoreError::http(format!(
                        "連線至 {host} 逾時（等待回應標頭超過 {} 秒）",
                        self.timeout.as_secs()
                    )));
                }
            };

            if is_redirect_status(response.status()) {
                if hop == MAX_REDIRECT_HOPS {
                    return Err(CoreError::http("重導向次數超過安全上限"));
                }
                let loc = response
                    .headers()
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| CoreError::http("重導向回應缺少 Location 標頭"))?;
                current = resolve_redirect_url(current.as_str(), loc, allowed_hosts)?;
                continue;
            }

            if !response.status().is_success() {
                return Err(CoreError::http(format!(
                    "伺服器回應錯誤狀態碼：{}",
                    response.status()
                )));
            }
            return Ok(response);
        }

        Err(CoreError::http("重導向次數超過安全上限"))
    }
}

impl HttpDownloadClient {
    /// 以 HTTPS POST 送出 JSON 並讀取回應文字（受主機白名單、熔斷器與限速節流保護）。
    pub fn post_json_text(
        &self,
        url: &str,
        json_body: &str,
        allowed_hosts: &[&str],
        max_bytes: u64,
    ) -> CoreResult<String> {
        let parsed = TrustedHostPolicy::parse_trusted(url, allowed_hosts)?;
        let host = parsed
            .host_str()
            .ok_or_else(|| CoreError::http("網址缺少主機名稱"))?
            .to_owned();
        self.runtime.block_on(async {
            if self.breaker.is_open(&host) {
                return Err(CoreError::http(format!("主機 {host} 暫時熔斷中")));
            }
            self.pacer.wait_if_needed(&host).await;
            ensure_ip_literal_public(&host)?;

            let send_fut = self
                .client
                .post(parsed)
                .header(USER_AGENT, &self.user_agent)
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(json_body.to_owned())
                .send();
            let mut resp = match tokio::time::timeout(self.timeout, send_fut).await {
                Ok(Ok(r)) => {
                    if is_circuit_failure_status(r.status()) {
                        self.breaker.record_failure(&host);
                    } else {
                        self.breaker.record_success(&host);
                    }
                    self.pacer
                        .observe_response_at(&host, r.headers(), std::time::Instant::now());
                    r
                }
                Ok(Err(err)) => {
                    self.breaker.record_failure(&host);
                    return Err(CoreError::http(format!("POST 連線至 {host} 失敗：{err}")));
                }
                Err(_) => {
                    self.breaker.record_failure(&host);
                    return Err(CoreError::http(format!(
                        "POST 連線至 {host} 逾時（等待回應標頭超過 {} 秒）",
                        self.timeout.as_secs()
                    )));
                }
            };
            if !resp.status().is_success() {
                return Err(CoreError::http(format!(
                    "伺服器回應錯誤狀態碼：{}",
                    resp.status()
                )));
            }
            let init_cap = resp
                .content_length()
                .map(|n| n.min(max_bytes).min(256 * 1024) as usize)
                .unwrap_or(0);
            let mut out = Vec::with_capacity(init_cap);
            while let Some(chunk) = match tokio::time::timeout(self.timeout, resp.chunk()).await {
                Ok(Ok(chunk)) => chunk,
                Ok(Err(err)) => {
                    return Err(CoreError::http(format!("讀取 POST 回應失敗：{err}")));
                }
                Err(_) => {
                    return Err(CoreError::http(format!(
                        "讀取 POST 回應逾時（閒置超過 {} 秒未收到資料）",
                        self.timeout.as_secs()
                    )));
                }
            } {
                if (out.len() as u64).saturating_add(chunk.len() as u64) > max_bytes {
                    return Err(CoreError::http(format!(
                        "回應大小超過上限 {max_bytes} 位元組"
                    )));
                }
                out.extend_from_slice(&chunk);
            }
            String::from_utf8(out)
                .map_err(|e| CoreError::http(format!("POST 回應非有效 UTF-8：{e}")))
        })
    }

    /// 下載檔案至指定路徑（原子替換、限制大小與主機白名單；供未附雜湊之官方安裝器使用）。
    pub fn download_to_file(
        &self,
        url: &str,
        destination: &Path,
        allowed_hosts: &[&str],
        max_bytes: u64,
    ) -> CoreResult<()> {
        let _ = self.download_internal(url, destination, allowed_hosts, max_bytes, None, None)?;
        Ok(())
    }

    /// 下載檔案並於串流寫入時同步計算 SHA-256（避免寫檔後重讀計算 sidecar 雜湊）。
    pub fn download_to_file_returning_sha256(
        &self,
        url: &str,
        destination: &Path,
        allowed_hosts: &[&str],
        max_bytes: u64,
    ) -> CoreResult<String> {
        self.download_internal(
            url,
            destination,
            allowed_hosts,
            max_bytes,
            None,
            Some(HashAlgorithm::Sha256),
        )?
        .ok_or_else(|| CoreError::http("串流下載未回傳 SHA-256 雜湊結果"))
    }

    fn download_internal(
        &self,
        url: &str,
        destination: &Path,
        allowed_hosts: &[&str],
        max_bytes: u64,
        verify: Option<(HashAlgorithm, &str)>,
        compute_alg: Option<HashAlgorithm>,
    ) -> CoreResult<Option<String>> {
        let stable_dest = SafeFileSystem::resolve_stable_path(destination, true)?;
        let temp_path = SafeFileSystem::create_temp_sibling_path(&stable_dest);
        let res = self.runtime.block_on(async {
            let mut resp = self.send_get_with_redirects(url, allowed_hosts).await?;
            let file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp_path)
                .map_err(|e| CoreError::http(format!("建立下載暫存檔失敗：{e}")))?;
            let mut writer = std::io::BufWriter::with_capacity(256 * 1024, file);

            let effective_alg = verify.map(|(alg, _)| alg).or(compute_alg);
            let mut hasher = effective_alg.map(StreamingHasher::new);
            let mut total = 0u64;
            loop {
                let maybe_chunk = match tokio::time::timeout(self.timeout, resp.chunk()).await {
                    Ok(Ok(chunk)) => chunk,
                    Ok(Err(err)) => {
                        return Err(CoreError::http(format!("下載串流失敗：{err}")));
                    }
                    Err(_) => {
                        return Err(CoreError::http(format!(
                            "下載串流逾時（閒置超過 {} 秒未收到資料）",
                            self.timeout.as_secs()
                        )));
                    }
                };
                let Some(chunk) = maybe_chunk else {
                    break;
                };
                total = total.saturating_add(chunk.len() as u64);
                if total > max_bytes {
                    return Err(CoreError::http(format!(
                        "下載檔案大小超過上限 {max_bytes} 位元組"
                    )));
                }
                writer
                    .write_all(&chunk)
                    .map_err(|e| CoreError::http(format!("寫入下載暫存檔失敗：{e}")))?;
                if let Some(h) = hasher.as_mut() {
                    h.update(&chunk);
                }
            }
            writer
                .flush()
                .map_err(|e| CoreError::http(format!("沖寫下載暫存檔失敗：{e}")))?;
            let file = writer
                .into_inner()
                .map_err(|e| CoreError::http(format!("完成下載暫存檔寫入失敗：{e}")))?;
            file.sync_all()
                .map_err(|e| CoreError::http(format!("同步下載暫存檔失敗：{e}")))?;
            drop(file);

            let actual_hex = hasher.map(StreamingHasher::finalize_hex);
            if let (Some(actual), Some((_, expected))) = (actual_hex.as_deref(), verify)
                && !actual.eq_ignore_ascii_case(expected.trim())
            {
                return Err(CoreError::http(format!(
                    "下載檔案雜湊驗證失敗（預期 {}，實際 {}）",
                    expected.trim(),
                    actual
                )));
            }
            replace_file_atomic(&stable_dest, &temp_path)
                .map_err(|e| CoreError::http(format!("替換目標檔案失敗：{e}")))?;
            Ok(actual_hex)
        });

        if res.is_err() {
            SafeFileSystem::try_delete_file(&temp_path);
        }
        res
    }
}

impl HttpPort for HttpDownloadClient {
    fn get_text(&self, url: &str, allowed_hosts: &[&str], max_bytes: u64) -> CoreResult<String> {
        self.runtime.block_on(async {
            let mut resp = self.send_get_with_redirects(url, allowed_hosts).await?;
            let init_cap = resp
                .content_length()
                .map(|n| n.min(max_bytes).min(256 * 1024) as usize)
                .unwrap_or(0);
            let mut buf = Vec::with_capacity(init_cap);
            while let Some(chunk) = match tokio::time::timeout(self.timeout, resp.chunk()).await {
                Ok(Ok(chunk)) => chunk,
                Ok(Err(err)) => {
                    return Err(CoreError::http(format!("讀取回應內容失敗：{err}")));
                }
                Err(_) => {
                    return Err(CoreError::http(format!(
                        "讀取回應內容逾時（閒置超過 {} 秒未收到資料）",
                        self.timeout.as_secs()
                    )));
                }
            } {
                if (buf.len() as u64).saturating_add(chunk.len() as u64) > max_bytes {
                    return Err(CoreError::http(format!(
                        "回應內容超過上限 {max_bytes} 位元組"
                    )));
                }
                buf.extend_from_slice(&chunk);
            }
            String::from_utf8(buf).map_err(|e| CoreError::http(format!("回應非有效 UTF-8：{e}")))
        })
    }

    fn download_verified(
        &self,
        url: &str,
        destination: &Path,
        allowed_hosts: &[&str],
        expectation: &DownloadExpectation,
    ) -> CoreResult<()> {
        let _ = self.download_internal(
            url,
            destination,
            allowed_hosts,
            expectation.max_bytes,
            Some((expectation.algorithm, &expectation.expected_hex)),
            None,
        )?;
        Ok(())
    }
}

/// 串流讀取並驗證雜湊後原子寫入目標（供離線測試與共用下載驗證邏輯使用）。
pub fn copy_stream_verified<R: Read>(
    mut reader: R,
    destination: &Path,
    expectation: &DownloadExpectation,
) -> CoreResult<String> {
    let stable_dest = SafeFileSystem::resolve_stable_path(destination, true)?;
    let temp_path = SafeFileSystem::create_temp_sibling_path(&stable_dest);
    let result = (|| -> CoreResult<String> {
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
            .map_err(|e| CoreError::http(format!("建立暫存檔失敗：{e}")))?;
        let mut writer = std::io::BufWriter::with_capacity(256 * 1024, file);
        let mut hasher = StreamingHasher::new(expectation.algorithm);
        let mut buf = [0u8; 64 * 1024];
        let mut total = 0u64;

        loop {
            let n = reader
                .read(&mut buf)
                .map_err(|e| CoreError::http(format!("讀取串流失敗：{e}")))?;
            if n == 0 {
                break;
            }
            total = total.saturating_add(n as u64);
            if total > expectation.max_bytes {
                return Err(CoreError::http(format!(
                    "檔案大小超過上限 {} 位元組",
                    expectation.max_bytes
                )));
            }
            writer
                .write_all(&buf[..n])
                .map_err(|e| CoreError::http(format!("寫入暫存檔失敗：{e}")))?;
            hasher.update(&buf[..n]);
        }

        let file = writer
            .into_inner()
            .map_err(|e| CoreError::http(format!("沖寫暫存檔緩衝失敗：{e}")))?;
        file.sync_all()
            .map_err(|e| CoreError::http(format!("同步暫存檔失敗：{e}")))?;
        drop(file);

        let actual_hex = hasher.finalize_hex();
        if !actual_hex.eq_ignore_ascii_case(expectation.expected_hex.trim()) {
            return Err(CoreError::http(format!(
                "雜湊驗證失敗（預期 {}，實際 {}）",
                expectation.expected_hex.trim(),
                actual_hex
            )));
        }

        replace_file_atomic(&stable_dest, &temp_path)
            .map_err(|e| CoreError::http(format!("原子替換目標檔失敗：{e}")))?;
        Ok(actual_hex)
    })();

    if result.is_err() {
        SafeFileSystem::try_delete_file(&temp_path);
    }
    result
}

/// 計算指定位元組的十六進位雜湊值（小寫）。
pub fn compute_hex_digest(algorithm: HashAlgorithm, data: &[u8]) -> String {
    let mut hasher = StreamingHasher::new(algorithm);
    hasher.update(data);
    hasher.finalize_hex()
}

/// 串流讀取檔案並計算小寫十六進位雜湊值。
pub fn compute_file_hash_hex(path: &Path, algorithm: HashAlgorithm) -> CoreResult<String> {
    let mut file = std::fs::File::open(path)
        .map_err(|e| CoreError::io(format!("開啟檔案計算雜湊失敗 ({})：{e}", path.display())))?;
    let mut hasher = StreamingHasher::new(algorithm);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| {
            CoreError::io(format!("讀取檔案計算雜湊失敗 ({})：{e}", path.display()))
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

enum StreamingHasher {
    Sha256(Sha256),
    Sha512(Sha512),
}

impl StreamingHasher {
    fn new(algorithm: HashAlgorithm) -> Self {
        match algorithm {
            HashAlgorithm::Sha256 => Self::Sha256(Sha256::new()),
            HashAlgorithm::Sha512 => Self::Sha512(Sha512::new()),
        }
    }

    fn update(&mut self, data: &[u8]) {
        match self {
            Self::Sha256(h) => h.update(data),
            Self::Sha512(h) => h.update(data),
        }
    }

    fn finalize_hex(self) -> String {
        match self {
            Self::Sha256(h) => to_hex_lower(&h.finalize()),
            Self::Sha512(h) => to_hex_lower(&h.finalize()),
        }
    }
}

fn to_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn is_redirect_status(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::MOVED_PERMANENTLY
            | StatusCode::FOUND
            | StatusCode::SEE_OTHER
            | StatusCode::TEMPORARY_REDIRECT
            | StatusCode::PERMANENT_REDIRECT
    )
}

fn is_circuit_failure_status(status: StatusCode) -> bool {
    status.is_server_error()
}

fn ensure_ip_literal_public(host: &str) -> CoreResult<()> {
    if let Ok(ip) = host.parse::<IpAddr>()
        && !HttpUrlPolicy::is_public_ip(ip)
    {
        return Err(CoreError::http(format!("拒絕連線至非公開 IP：{ip}")));
    }
    Ok(())
}

/// 驗證重導向目標是否為受信任來源（供上層共用檢查）。
pub fn resolve_redirect_url(
    current_url: &str,
    location: &str,
    allowed_hosts: &[&str],
) -> CoreResult<Url> {
    let base = TrustedHostPolicy::parse_trusted(current_url, allowed_hosts)?;
    let next = base
        .join(location)
        .map_err(|e| CoreError::http(format!("重導向網址無效：{e}")))?;
    TrustedHostPolicy::parse_trusted(next.as_str(), allowed_hosts)
}
