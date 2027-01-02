pub mod service;
pub mod trust_policy;

pub use service::{
    AppUpdateService, AvailableUpdateInfo, GitHubReleasePayload, ReleaseAssetInfo,
    clean_release_notes_for_language, select_release_notes_for_language,
};
pub use trust_policy::{
    DEFAULT_RELEASE_PAGE_URL, GitHubReleaseTrustPolicy, LATEST_RELEASE_API_URL, RELEASE_EXE_NAME,
    RELEASE_SHA256_NAME, REPOSITORY_PATH, TRUSTED_ASSET_REDIRECT_HOSTS,
};
