using System.Text.Json.Nodes;
using MinecraftServerManager.Core;
using MinecraftServerManager.Infrastructure.Services;

namespace MinecraftServerManager.UnitTests.Services;

public sealed class UpdateCheckerServiceTests
{
    private static readonly string RepoUrl = AppInfo.RepositoryUrl;
    private const string ZipName = GitHubReleaseTrustPolicy.ReleaseZipName;
    private const string ZipShaName = ZipName + ".sha256";

    private static string BuildReleasePayload(string tagName, params (string Name, string Url)[] assets) =>
        BuildReleasePayload(tagName, immutable: true, assets);

    private static string BuildReleasePayload(string tagName, bool? immutable, params (string Name, string Url)[] assets)
    {
        var root = new JsonObject
        {
            ["tag_name"] = tagName,
            ["name"] = $"Release {tagName}",
            ["body"] = "更新說明與修復內容",
            ["html_url"] = $"{RepoUrl}/releases/tag/{tagName}",
        };
        if (immutable is { } value)
        {
            root["immutable"] = value;
        }

        var assetArray = new JsonArray();
        foreach (var (name, url) in assets)
        {
            assetArray.Add(new JsonObject
            {
                ["name"] = name,
                ["browser_download_url"] = url,
            });
        }
        root["assets"] = assetArray;

        return root.ToJsonString();
    }

    [Fact]
    public async Task CheckForUpdateAsync_ReleaseAssets_SelectsZipAndSha256()
    {
        string json = BuildReleasePayload(
            "99.0.0",
            (ZipName, $"{RepoUrl}/releases/download/v99.0.0/{ZipName}"),
            (ZipShaName, $"{RepoUrl}/releases/download/v99.0.0/{ZipShaName}"));

        var http = new StubHttpPort(json);
        var checker = new UpdateCheckerService(http);

        var result = await checker.CheckForUpdateAsync(TestContext.Current.CancellationToken);

        Assert.True(result.HasUpdate);
        Assert.Equal($"{RepoUrl}/releases/download/v99.0.0/{ZipName}", result.DownloadUrl);
        Assert.Equal($"{RepoUrl}/releases/download/v99.0.0/{ZipShaName}", result.Sha256ChecksumUrl);
    }

    [Fact]
    public async Task CheckForUpdateAsync_EmptyResponse_ReturnsNoUpdate()
    {
        var http = new StubHttpPort();
        var checker = new UpdateCheckerService(http);

        var result = await checker.CheckForUpdateAsync(TestContext.Current.CancellationToken);

        Assert.False(result.HasUpdate);
        Assert.Null(result.DownloadUrl);
    }

    [Theory]
    [InlineData("not json at all")]
    [InlineData("[]")]
    [InlineData("""{"tag_name": 123}""")]
    public async Task CheckForUpdateAsync_InvalidPayload_ReturnsNoUpdate(string payload)
    {
        var checker = new UpdateCheckerService(new StubHttpPort(payload));

        var result = await checker.CheckForUpdateAsync(TestContext.Current.CancellationToken);

        Assert.False(result.HasUpdate);
        Assert.Null(result.DownloadUrl);
        Assert.Null(result.Sha256ChecksumUrl);
    }

    [Fact]
    public async Task CheckForUpdateAsync_MissingOptionalFields_UsesFallbacks()
    {
        string json = """{"tag_name": "v99.0.0", "immutable": true, "unknown_field": {"nested": [1, 2]}}""";
        var checker = new UpdateCheckerService(new StubHttpPort(json));

        var result = await checker.CheckForUpdateAsync(TestContext.Current.CancellationToken);

        Assert.True(result.HasUpdate);
        Assert.Equal("v99.0.0", result.LatestVersion);
        Assert.Equal("v99.0.0", result.ReleaseTitle);
        Assert.Equal(string.Empty, result.ReleaseNotes);
        Assert.Equal(RepoUrl + "/releases", result.ReleasePageUrl);
        Assert.Null(result.DownloadUrl);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(null)]
    public async Task CheckForUpdateAsync_ReleaseNotImmutable_ReturnsNoUpdate(bool? immutable)
    {
        string json = BuildReleasePayload(
            "99.0.0",
            immutable,
            (ZipName, $"{RepoUrl}/releases/download/v99.0.0/{ZipName}"),
            (ZipShaName, $"{RepoUrl}/releases/download/v99.0.0/{ZipShaName}"));

        var result = await new UpdateCheckerService(new StubHttpPort(json)).CheckForUpdateAsync(TestContext.Current.CancellationToken);

        Assert.False(result.HasUpdate);
        Assert.Null(result.DownloadUrl);
        Assert.Null(result.Sha256ChecksumUrl);
    }

    [Fact]
    public async Task CheckForUpdateAsync_UntrustedAssetPath_Ignores()
    {
        string json = BuildReleasePayload(
            "99.0.0",
            (ZipName, "https://evil.example.com/sc.zip"),
            (ZipShaName, "https://github.com/Other/Repo/releases/download/99.0.0/sc.sha256"));

        var checker = new UpdateCheckerService(new StubHttpPort(json));

        var result = await checker.CheckForUpdateAsync(TestContext.Current.CancellationToken);

        Assert.True(result.HasUpdate);
        Assert.Null(result.DownloadUrl);
        Assert.Null(result.Sha256ChecksumUrl);
    }

    [Fact]
    public async Task CheckForUpdateAsync_OnlyLegacyExeAsset_ReturnsUpdateWithoutDownload()
    {
        string json = BuildReleasePayload(
            "99.0.0",
            ("MinecraftServerManager.exe", $"{RepoUrl}/releases/download/v99.0.0/MinecraftServerManager.exe"),
            ("MinecraftServerManager.exe.sha256", $"{RepoUrl}/releases/download/v99.0.0/MinecraftServerManager.exe.sha256"));

        var result = await new UpdateCheckerService(new StubHttpPort(json)).CheckForUpdateAsync(TestContext.Current.CancellationToken);

        Assert.True(result.HasUpdate);
        Assert.Null(result.DownloadUrl);
        Assert.Null(result.Sha256ChecksumUrl);
    }

    [Theory]
    [InlineData(true, false)]
    [InlineData(false, true)]
    public async Task CheckForUpdateAsync_DraftOrPrerelease_Rejects(bool draft, bool prerelease)
    {
        var root = JsonNode.Parse(BuildReleasePayload(
            "v99.0.0",
            (ZipName, $"{RepoUrl}/releases/download/v99.0.0/{ZipName}"),
            (ZipShaName, $"{RepoUrl}/releases/download/v99.0.0/{ZipShaName}")))!.AsObject();
        root["draft"] = draft;
        root["prerelease"] = prerelease;

        var result = await new UpdateCheckerService(new StubHttpPort(root.ToJsonString())).CheckForUpdateAsync(TestContext.Current.CancellationToken);

        Assert.False(result.HasUpdate);
        Assert.Null(result.DownloadUrl);
    }

    [Theory]
    [InlineData("v98.0.0", "")]
    [InlineData("v99.0.0", "?token=1")]
    [InlineData("v99.0.0", "#frag")]
    public async Task CheckForUpdateAsync_MismatchedTagOrQueryOrFragmentAssetUrl_Ignores(string urlTag, string suffix)
    {
        string json = BuildReleasePayload(
            "v99.0.0",
            (ZipName, $"{RepoUrl}/releases/download/{urlTag}/{ZipName}{suffix}"),
            (ZipShaName, $"{RepoUrl}/releases/download/{urlTag}/{ZipShaName}{suffix}"));

        var result = await new UpdateCheckerService(new StubHttpPort(json)).CheckForUpdateAsync(TestContext.Current.CancellationToken);

        Assert.True(result.HasUpdate);
        Assert.Null(result.DownloadUrl);
        Assert.Null(result.Sha256ChecksumUrl);
    }
}
