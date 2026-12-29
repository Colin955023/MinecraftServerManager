//! GitHub 不可變 Release 單一執行檔自動更新模組。

pub mod service;
pub mod trust_policy;

pub use service::{
    AppUpdateService, AvailableUpdateInfo, GitHubReleasePayload, ReleaseAssetInfo,
    clean_release_notes,
};
pub use trust_policy::{
    DEFAULT_RELEASE_PAGE_URL, GitHubReleaseTrustPolicy, LATEST_RELEASE_API_URL, RELEASE_EXE_NAME,
    RELEASE_SHA256_NAME, REPOSITORY_PATH, TRUSTED_ASSET_REDIRECT_HOSTS,
};
