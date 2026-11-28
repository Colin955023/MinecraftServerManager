using System.Collections.Frozen;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Http;

/// <summary>受信任來源驗證下載共用管線：初始主機白名單、重導向主機策略、串流進度、雜湊與選填檔案大小檢查</summary>
internal static class VerifiedDownloadHelper
{
    public readonly record struct VerifiedDownloadResult(bool Success, string? Error = null)
    {
        public static readonly VerifiedDownloadResult Ok = new(true);
        public static VerifiedDownloadResult Fail(string error) => new(false, error);
    }

    public static async Task<VerifiedDownloadResult> DownloadAsync(
        IHttpPort httpPort,
        string rawUrl,
        FrozenSet<string> allowedInitialHosts,
        RedirectHostPolicy redirectPolicy,
        string destinationPath,
        string expectedHash,
        string expectedHashAlgorithm,
        long? expectedFileSize = null,
        IProgress<int>? percentProgress = null,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(httpPort);
        ArgumentNullException.ThrowIfNull(allowedInitialHosts);
        ArgumentNullException.ThrowIfNull(redirectPolicy);
        ArgumentException.ThrowIfNullOrWhiteSpace(destinationPath);
        ArgumentException.ThrowIfNullOrWhiteSpace(expectedHash);
        ArgumentException.ThrowIfNullOrWhiteSpace(expectedHashAlgorithm);

        if (!TrustedHostPolicy.TryCreate(rawUrl, allowedInitialHosts, out Uri? uri))
        {
            return VerifiedDownloadResult.Fail($"不允許的下載來源主機：{rawUrl}");
        }

        IProgress<HttpProgress>? httpProgress = percentProgress is null
            ? null
            : new SynchronousProgress<HttpProgress>(p =>
            {
                if (p.TotalBytes > 0)
                {
                    percentProgress.Report(ProgressMapping.Map(p.BytesDownloaded, p.TotalBytes, 0, 100));
                }
            });

        HttpResult download = await httpPort.DownloadAsync(
            uri,
            destinationPath,
            redirectPolicy,
            progress: httpProgress,
            expectedHash: expectedHash,
            expectedHashAlgorithm: expectedHashAlgorithm,
            cancellationToken: cancellationToken).ConfigureAwait(false);

        if (!download.Success)
        {
            SafeFileSystem.TryDeleteFile(destinationPath);
            return VerifiedDownloadResult.Fail(download.Error ?? "下載失敗");
        }

        if (expectedFileSize is >= 0)
        {
            long actualSize = SafeFileSystem.GetFileLength(destinationPath);
            if (actualSize != expectedFileSize.Value)
            {
                SafeFileSystem.TryDeleteFile(destinationPath);
                return VerifiedDownloadResult.Fail($"檔案大小不符（預期 {expectedFileSize.Value} 位元組，實際 {actualSize} 位元組）");
            }
        }

        return VerifiedDownloadResult.Ok;
    }
}
