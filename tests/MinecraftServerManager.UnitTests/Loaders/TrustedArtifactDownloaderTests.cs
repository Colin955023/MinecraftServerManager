using System.Text;
using MinecraftServerManager.Core.Loaders;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Infrastructure.Loaders;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.UnitTests.Loaders;

public sealed class TrustedArtifactDownloaderTests : IDisposable
{
    private readonly TempDirectory _temp = new("msm-trusted-dl-");

    public void Dispose() => _temp.Dispose();

    [Fact]
    public async Task DownloadVerifiedAsync_PassesExplicitRedirectPolicyAndReportsProgress()
    {
        const string payload = "verified-loader-bytes";
        string expectedHash = HashCalculator.DigestBytes(Encoding.UTF8.GetBytes(payload));
        string targetPath = _temp.Combine("artifact.jar");
        var expectedPolicy = RedirectHostPolicy.AllowHosts("maven.fabricmc.net");
        var reports = new List<LoaderInstallProgress>();

        var http = new StubHttpPort
        {
            DownloadHandler = request =>
            {
                File.WriteAllText(request.TargetPath, payload);
                request.Progress?.Report(new HttpProgress(payload.Length, payload.Length));
                return Task.FromResult(new HttpResult(true));
            }
        };

        await TrustedArtifactDownloader.DownloadVerifiedAsync(
            http,
            new Uri("https://maven.fabricmc.net/installer.jar"),
            expectedPolicy,
            targetPath,
            expectedHash,
            HashAlgorithmNames.Sha256,
            new SynchronousProgress<LoaderInstallProgress>(reports.Add),
            minProgressPct: 20,
            maxProgressPct: 90,
            artifactDisplayName: "Fabric 安裝器",
            TestContext.Current.CancellationToken);

        Assert.Same(expectedPolicy, http.LastDownloadRedirectPolicy);
        Assert.True(File.Exists(targetPath));
        Assert.NotEmpty(reports);
        Assert.Equal(20, reports[0].PercentCompleted);
        Assert.Equal(90, reports[^1].PercentCompleted);
    }

    [Fact]
    public async Task DownloadVerifiedAsync_WhenDownloadFails_ThrowsInvalidOperationException()
    {
        string targetPath = _temp.Combine("failed.jar");
        var http = new StubHttpPort
        {
            DownloadHandler = _ => Task.FromResult(new HttpResult(false, "模擬重新導向遭拒"))
        };

        var ex = await Assert.ThrowsAsync<InvalidOperationException>(() =>
            TrustedArtifactDownloader.DownloadVerifiedAsync(
                http,
                new Uri("https://maven.fabricmc.net/installer.jar"),
                RedirectHostPolicy.AllowHosts("maven.fabricmc.net"),
                targetPath,
                new string('a', 64),
                HashAlgorithmNames.Sha256,
                progress: null,
                minProgressPct: 0,
                maxProgressPct: 100,
                artifactDisplayName: "Fabric 安裝器",
                TestContext.Current.CancellationToken));

        Assert.Contains("模擬重新導向遭拒", ex.Message, StringComparison.Ordinal);
    }
}
