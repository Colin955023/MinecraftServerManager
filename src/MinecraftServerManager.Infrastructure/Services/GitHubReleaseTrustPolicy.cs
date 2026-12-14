using System.Collections.Frozen;
using System.Diagnostics.CodeAnalysis;
using MinecraftServerManager.Core;
using MinecraftServerManager.Infrastructure.Http;

namespace MinecraftServerManager.Infrastructure.Services;

/// <summary>更新檢查與下載共用的 GitHub Release 來源信任規則：只接受本專案官方 Release 的 HTTPS 位址</summary>
internal static class GitHubReleaseTrustPolicy
{
    private static readonly FrozenSet<string> TrustedHosts = TrustedHostPolicy.Hosts("github.com");
    private static readonly string RepositoryPath = new Uri(AppInfo.RepositoryUrl).AbsolutePath.Trim('/');
    private static readonly string ReleasesPath = $"/{RepositoryPath}/releases";
    private static readonly string AssetPathPrefix = $"/{RepositoryPath}/releases/download/";

    /// <summary>發布 ZIP 資產名稱（固定不含版本號）</summary>
    public const string ReleaseZipName = "MinecraftServerManager-win-x64.zip";

    /// <summary>GitHub API 最新 Release 端點</summary>
    public static Uri LatestReleaseUri { get; } = new($"https://api.github.com/repos/{RepositoryPath}/releases/latest");

    /// <summary>Release 清單頁</summary>
    public static string DefaultReleasePageUrl { get; } = AppInfo.RepositoryUrl + "/releases";

    /// <summary>是否為本專案指定標籤的 Release 附件下載位址（禁止 Query／Fragment 與跨標籤或巢狀路徑）</summary>
    public static bool IsTrustedAssetUrl(string? url, string? expectedTagName)
    {
        if (string.IsNullOrWhiteSpace(expectedTagName)
            || !TryParseTrusted(url, out Uri? uri)
            || !string.IsNullOrEmpty(uri.Query)
            || !string.IsNullOrEmpty(uri.Fragment)
            || !uri.AbsolutePath.StartsWith(AssetPathPrefix, StringComparison.OrdinalIgnoreCase))
        {
            return false;
        }

        string remainder = uri.AbsolutePath[AssetPathPrefix.Length..];
        int slashIndex = remainder.IndexOf('/');
        if (slashIndex <= 0 || slashIndex == remainder.Length - 1 || remainder.IndexOf('/', slashIndex + 1) >= 0)
        {
            return false;
        }

        string urlTag = remainder[..slashIndex];
        return MatchesExpectedTag(urlTag, expectedTagName.Trim());
    }

    private static bool MatchesExpectedTag(string urlTag, string expectedTag)
    {
        string escapedTag = Uri.EscapeDataString(expectedTag);
        if (string.Equals(urlTag, escapedTag, StringComparison.OrdinalIgnoreCase))
        {
            return true;
        }

        return !expectedTag.StartsWith('v')
            && !expectedTag.StartsWith('V')
            && string.Equals(urlTag, "v" + escapedTag, StringComparison.OrdinalIgnoreCase);
    }

    /// <summary>是否為本專案 Release 頁面（清單或單一版本頁）</summary>
    public static bool IsTrustedReleasePageUrl(string? url) =>
        TryParseTrusted(url, out Uri? uri) &&
        (uri.AbsolutePath.Equals(ReleasesPath, StringComparison.OrdinalIgnoreCase) ||
         uri.AbsolutePath.StartsWith(ReleasesPath + "/", StringComparison.OrdinalIgnoreCase));

    /// <summary>HTTPS、github.com、預設埠且不含使用者資訊</summary>
    private static bool TryParseTrusted(string? url, [NotNullWhen(true)] out Uri? uri) =>
        TrustedHostPolicy.TryCreate(url, TrustedHosts, out uri);
}
