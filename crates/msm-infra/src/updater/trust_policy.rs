use crate::http::TrustedHostPolicy;

pub const REPOSITORY_PATH: &str = "Colin955023/MinecraftServerManager";
pub const RELEASE_EXE_NAME: &str = "MinecraftServerManager.exe";
pub const RELEASE_SHA256_NAME: &str = "MinecraftServerManager.exe.sha256";
pub const LATEST_RELEASE_API_URL: &str =
    "https://api.github.com/repos/Colin955023/MinecraftServerManager/releases/latest";
pub const DEFAULT_RELEASE_PAGE_URL: &str =
    "https://github.com/Colin955023/MinecraftServerManager/releases";

const TRUSTED_DOWNLOAD_HOSTS: &[&str] = &["github.com"];
pub const TRUSTED_ASSET_REDIRECT_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

pub struct GitHubReleaseTrustPolicy;

impl GitHubReleaseTrustPolicy {
    pub fn is_trusted_asset_url(raw_url: &str, expected_tag: &str) -> bool {
        let tag = expected_tag.trim();
        if tag.is_empty() {
            return false;
        }
        let Ok(parsed) = TrustedHostPolicy::validate_https_url(raw_url, TRUSTED_DOWNLOAD_HOSTS)
        else {
            return false;
        };
        if parsed.query().is_some() || parsed.fragment().is_some() {
            return false;
        }
        let prefix = format!("/{REPOSITORY_PATH}/releases/download/");
        let path = parsed.path();
        if !path
            .as_bytes()
            .get(..prefix.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(prefix.as_bytes()))
        {
            return false;
        }
        let remainder = &path[prefix.len()..];
        let Some((url_tag, asset_name)) = remainder.split_once('/') else {
            return false;
        };
        if url_tag.is_empty() || asset_name.is_empty() || asset_name.contains('/') {
            return false;
        }
        matches_expected_tag(url_tag, tag)
    }

    pub fn is_trusted_release_page_url(raw_url: &str) -> bool {
        let Ok(parsed) =
            TrustedHostPolicy::validate_https_url(raw_url.trim(), TRUSTED_DOWNLOAD_HOSTS)
        else {
            return false;
        };
        if parsed.query().is_some() || parsed.fragment().is_some() {
            return false;
        }
        let releases_path = format!("/{REPOSITORY_PATH}/releases");
        let path = parsed.path();
        path.eq_ignore_ascii_case(&releases_path)
            || (path
                .as_bytes()
                .get(..releases_path.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(releases_path.as_bytes()))
                && path.as_bytes().get(releases_path.len()) == Some(&b'/'))
    }
}

fn matches_expected_tag(url_tag: &str, expected_tag: &str) -> bool {
    if url_tag.eq_ignore_ascii_case(expected_tag) {
        return true;
    }
    !expected_tag.starts_with(['v', 'V'])
        && url_tag.eq_ignore_ascii_case(&format!("v{expected_tag}"))
}
