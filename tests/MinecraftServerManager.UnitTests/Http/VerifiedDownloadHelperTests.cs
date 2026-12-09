using System.Text;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Infrastructure.Http;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.UnitTests.Http;

public sealed class VerifiedDownloadHelperTests : IDisposable
{
    private readonly TempDirectory _temp = new("msm-verified-dl-");

    public void Dispose() => _temp.Dispose();

    [Fact]
    public async Task DownloadAsync_ValidPayloadAndSize_ReturnsOk()
    {
        const string content = "hello-verified-download";
        string hash = HashCalculator.DigestBytes(Encoding.UTF8.GetBytes(content));
        string target = _temp.Combine("ok.bin");
        var http = StubHttpPort.WithDownloadContent(content);

        var result = await VerifiedDownloadHelper.DownloadAsync(
            http,
            new Uri("https://cdn.modrinth.com/ok.bin"),
            RedirectHostPolicy.AllowHosts("cdn.modrinth.com"),
            target,
            hash,
            HashAlgorithmNames.Sha256,
            expectedFileSize: content.Length,
            cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(result.Success);
        Assert.Equal(content, File.ReadAllText(target));
    }

    [Fact]
    public async Task DownloadAsync_FileSizeMismatchWithDeletePart_RemovesTargetAndPart()
    {
        const string content = "short";
        string hash = HashCalculator.DigestBytes(Encoding.UTF8.GetBytes(content));
        string target = _temp.Combine("mismatch.bin");
        string part = target + ".part";
        var http = new StubHttpPort
        {
            DownloadHandler = request =>
            {
                File.WriteAllText(request.TargetPath, content);
                File.WriteAllText(request.TargetPath + ".part", "leftover");
                return Task.FromResult(new HttpResult(true));
            }
        };

        var result = await VerifiedDownloadHelper.DownloadAsync(
            http,
            new Uri("https://cdn.modrinth.com/mismatch.bin"),
            RedirectHostPolicy.AllowHosts("cdn.modrinth.com"),
            target,
            hash,
            HashAlgorithmNames.Sha256,
            expectedFileSize: 999,
            deletePartFileOnFailure: true,
            cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Success);
        Assert.Contains("檔案大小不符", result.Error, StringComparison.Ordinal);
        Assert.False(File.Exists(target));
        Assert.False(File.Exists(part));
    }

    [Fact]
    public void ToPercentProgress_MapsOnlyKnownTotalBytes()
    {
        var reported = new List<int>();
        var adapter = VerifiedDownloadHelper.ToPercentProgress(new SynchronousProgress<int>(reported.Add));

        Assert.NotNull(adapter);
        Assert.Null(VerifiedDownloadHelper.ToPercentProgress(null));

        adapter.Report(new HttpProgress(100, 0));
        adapter.Report(new HttpProgress(50, 200));

        Assert.Equal([25], reported);
    }
}
