//! GitHub Release 官方更新來源信任規則（僅允許不可變官方 Release 的 HTTPS 單一執行檔與 .sha256）。

use crate::http::TrustedHostPolicy;

/// 專案官方 GitHub 路徑。
pub const REPOSITORY_PATH: &str = "Colin955023/MinecraftServerManager";
/// 單一執行檔發布資產名稱。
pub const RELEASE_EXE_NAME: &str = "MinecraftServerManager.exe";
/// 單一執行檔 SHA-256 校驗檔資產名稱。
pub const RELEASE_SHA256_NAME: &str = "MinecraftServerManager.exe.sha256";
/// GitHub API 最新正式版本端點。
pub const LATEST_RELEASE_API_URL: &str =
    "https://api.github.com/repos/Colin955023/MinecraftServerManager/releases/latest";
/// 預設官方 Release 清單頁（遠端 `html_url` 未通過信任檢查時的退回位址）。
pub const DEFAULT_RELEASE_PAGE_URL: &str =
    "https://github.com/Colin955023/MinecraftServerManager/releases";

const TRUSTED_DOWNLOAD_HOSTS: &[&str] = &["github.com"];
/// GitHub Release 資產下載與重導向允許的 HTTPS 主機白名單（單一來源）。
pub const TRUSTED_ASSET_REDIRECT_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

/// GitHub Release 資產信任檢查。
pub struct GitHubReleaseTrustPolicy;

impl GitHubReleaseTrustPolicy {
    /// 驗證網址是否為本專案指定標籤的 Release 單層資產下載位址（禁止 query、fragment 與跨標籤路徑）。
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

    /// 驗證網址是否為本專案官方 Release 頁面（清單或單一版本頁，禁止 query 與 fragment）。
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
