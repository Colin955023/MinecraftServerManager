using System.Text.Json.Serialization;
using MinecraftServerManager.Core;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Services;

/// <summary>GitHub Releases 應用程式更新檢查服務實作</summary>
public sealed class UpdateCheckerService : IUpdateCheckerService
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(UpdateCheckerService));

    private readonly IHttpPort _httpPort;

    public UpdateCheckerService(IHttpPort httpPort)
    {
        ArgumentNullException.ThrowIfNull(httpPort);
        _httpPort = httpPort;
    }

    public async Task<UpdateCheckResult> CheckForUpdateAsync(CancellationToken cancellationToken = default)
    {
        string currentVersionStr = AppInfo.Version;
        string defaultPageUrl = GitHubReleaseTrustPolicy.DefaultReleasePageUrl;

        UpdateCheckResult Unavailable(string title, string notes) => new(
            HasUpdate: false,
            CurrentVersion: currentVersionStr,
            LatestVersion: currentVersionStr,
            ReleaseTitle: title,
            ReleaseNotes: notes,
            DownloadUrl: null,
            Sha256ChecksumUrl: null,
            ReleasePageUrl: defaultPageUrl);

        try
        {
            using var response = await _httpPort.GetJsonDocumentAsync(GitHubReleaseTrustPolicy.LatestReleaseUri, cancellationToken).ConfigureAwait(false);
            if (!response.IsSuccess || response.Payload is null)
            {
                return Unavailable("無法取得更新資訊", "未能自 GitHub 取得 Release 資料");
            }

            if (JsonCodec.Deserialize<GitHubReleasePayload>(response.Payload.RootElement) is not { } release)
            {
                return Unavailable("無法解析更新資訊", "GitHub Release 資料格式無效");
            }

            string tagName = release.TagName ?? string.Empty;
            bool hasUpdate = VersionValue.TryParse(tagName, out var latestVer) &&
                VersionValue.TryParse(currentVersionStr, out var currentVer) &&
                latestVer > currentVer;

            // 僅接受正式發布（非草稿／非預覽）且 GitHub 標記為不可變更的 Release
            if (hasUpdate && (release.Draft == true || release.Prerelease == true))
            {
                Logger.Warning("最新 Release {Tag} 為草稿或預覽版，不提供更新", tagName);
                return Unavailable("無法驗證更新來源", "最新 Release 為草稿或預覽版，已略過此更新");
            }

            if (hasUpdate && release.Immutable != true)
            {
                Logger.Warning("最新 Release {Tag} 未標記為不可變更，不提供更新", tagName);
                return Unavailable("無法驗證更新來源", "最新 Release 未標記為不可變更，已略過此更新");
            }

            // 只接受發布 ZIP 與其 .sha256，且下載位址須綁定至該 Release 標籤
            List<GitHubReleaseAsset> assets = release.Assets ?? [];
            string? FindTrustedAssetUrl(string name) => assets
                .FirstOrDefault(a => string.Equals(a.Name, name, StringComparison.OrdinalIgnoreCase)
                    && !string.IsNullOrWhiteSpace(a.BrowserDownloadUrl)
                    && GitHubReleaseTrustPolicy.IsTrustedAssetUrl(a.BrowserDownloadUrl, tagName))
                ?.BrowserDownloadUrl;

            string? downloadUrl = FindTrustedAssetUrl(GitHubReleaseTrustPolicy.ReleaseZipName);
            string? checksumUrl = downloadUrl is null ? null : FindTrustedAssetUrl(GitHubReleaseTrustPolicy.ReleaseZipName + ".sha256");

            return new UpdateCheckResult(
                HasUpdate: hasUpdate,
                CurrentVersion: currentVersionStr,
                LatestVersion: tagName,
                ReleaseTitle: release.Name ?? tagName,
                ReleaseNotes: release.Body ?? string.Empty,
                DownloadUrl: downloadUrl,
                Sha256ChecksumUrl: checksumUrl,
                // 頁面連結會交給瀏覽器開啟，非官方 Release 頁一律改用預設頁
                ReleasePageUrl: GitHubReleaseTrustPolicy.IsTrustedReleasePageUrl(release.HtmlUrl) ? release.HtmlUrl! : defaultPageUrl);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "檢查應用程式更新失敗");
            return Unavailable("檢查更新時發生例外", ex.Message);
        }
    }
}

/// <summary>GitHub 最新 Release 回應中本服務使用的欄位</summary>
internal sealed record GitHubReleasePayload(
    [property: JsonPropertyName("tag_name")] string? TagName,
    [property: JsonPropertyName("name")] string? Name,
    [property: JsonPropertyName("body")] string? Body,
    [property: JsonPropertyName("html_url")] string? HtmlUrl,
    [property: JsonPropertyName("assets")] List<GitHubReleaseAsset>? Assets,
    [property: JsonPropertyName("immutable")] bool? Immutable,
    [property: JsonPropertyName("draft")] bool? Draft = null,
    [property: JsonPropertyName("prerelease")] bool? Prerelease = null);

/// <summary>GitHub Release 附件</summary>
internal sealed record GitHubReleaseAsset(
    [property: JsonPropertyName("name")] string? Name,
    [property: JsonPropertyName("browser_download_url")] string? BrowserDownloadUrl);
