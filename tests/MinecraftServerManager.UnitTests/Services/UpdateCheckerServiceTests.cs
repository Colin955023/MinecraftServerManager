using System.Text.Json.Nodes;
using MinecraftServerManager.Core;
using MinecraftServerManager.Infrastructure.Services;

namespace MinecraftServerManager.UnitTests.Services;

public sealed class UpdateCheckerServiceTests
{
    private static readonly string RepoUrl = AppInfo.RepositoryUrl;
    private const string SingleExeName = "MinecraftServerManager.exe";
    private const string SingleShaName = "MinecraftServerManager.exe.sha256";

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
    public async Task CheckForUpdateAsync_ReleaseAssets_SelectsExeAndSha256()
    {
        string json = BuildReleasePayload(
            "99.0.0",
            (SingleExeName, $"{RepoUrl}/releases/download/v99.0.0/{SingleExeName}"),
            (SingleShaName, $"{RepoUrl}/releases/download/v99.0.0/{SingleShaName}"));

        var http = new StubHttpPort(json);
        var checker = new UpdateCheckerService(http);

        var result = await checker.CheckForUpdateAsync(TestContext.Current.CancellationToken);

        Assert.True(result.HasUpdate);
        Assert.Equal($"{RepoUrl}/releases/download/v99.0.0/{SingleExeName}", result.DownloadUrl);
        Assert.Equal($"{RepoUrl}/releases/download/v99.0.0/{SingleShaName}", result.Sha256ChecksumUrl);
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
            (SingleExeName, $"{RepoUrl}/releases/download/v99.0.0/{SingleExeName}"),
            (SingleShaName, $"{RepoUrl}/releases/download/v99.0.0/{SingleShaName}"));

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
            (SingleExeName, "https://evil.example.com/sc.exe"),
            (SingleShaName, "https://github.com/Other/Repo/releases/download/99.0.0/sc.sha256"));

        var checker = new UpdateCheckerService(new StubHttpPort(json));

        var result = await checker.CheckForUpdateAsync(TestContext.Current.CancellationToken);

        Assert.True(result.HasUpdate);
        Assert.Null(result.DownloadUrl);
        Assert.Null(result.Sha256ChecksumUrl);
    }
}
