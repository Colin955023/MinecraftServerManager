//! 安全 HTTP 下載與來源驗證模組。

pub mod circuit_breaker;
pub mod client;
pub mod policy;
pub mod rate_limiter;

pub use circuit_breaker::HostCircuitBreaker;
pub(crate) use client::PublicIpDnsResolver;
pub use client::{
    HttpDownloadClient, MAX_REDIRECT_HOPS, compute_file_hash_hex, compute_hex_digest,
    copy_stream_verified, resolve_redirect_url,
};
pub use policy::{HttpUrlPolicy, TrustedHostPolicy};
pub use rate_limiter::{DEFAULT_BACKOFF, HostRateLimitPacer, LOW_REMAINING_THRESHOLD, MAX_BACKOFF};
