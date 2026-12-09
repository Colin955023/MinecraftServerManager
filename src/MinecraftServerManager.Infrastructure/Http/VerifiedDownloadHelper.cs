using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Http;

/// <summary>受信任來源驗證下載共用管線：重導向主機策略、串流進度、雜湊、選填檔案大小檢查與失敗清理</summary>
internal static class VerifiedDownloadHelper
{
    public readonly record struct VerifiedDownloadResult(bool Success, string? Error = null)
    {
        public static readonly VerifiedDownloadResult Ok = new(true);
        public static VerifiedDownloadResult Fail(string error) => new(false, error);
    }

    /// <summary>下載並驗證；<paramref name="downloadUri"/> 須已由 <see cref="TrustedHostPolicy.TryCreate"/> 驗證，失敗時刪除目的檔</summary>
    public static async Task<VerifiedDownloadResult> DownloadAsync(
        IHttpPort httpPort,
        Uri downloadUri,
        RedirectHostPolicy redirectPolicy,
        string destinationPath,
        string expectedHash,
        string expectedHashAlgorithm,
        long? expectedFileSize = null,
        IProgress<HttpProgress>? progress = null,
        bool deletePartFileOnFailure = false,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(httpPort);
        ArgumentNullException.ThrowIfNull(downloadUri);
        ArgumentNullException.ThrowIfNull(redirectPolicy);
        ArgumentException.ThrowIfNullOrWhiteSpace(destinationPath);
        ArgumentException.ThrowIfNullOrWhiteSpace(expectedHash);
        ArgumentException.ThrowIfNullOrWhiteSpace(expectedHashAlgorithm);

        HttpResult download = await httpPort.DownloadAsync(
            downloadUri,
            destinationPath,
            redirectPolicy,
            progress: progress,
            expectedHash: expectedHash,
            expectedHashAlgorithm: expectedHashAlgorithm,
            cancellationToken: cancellationToken).ConfigureAwait(false);

        if (!download.Success)
        {
            CleanupDownloadFailure(destinationPath, deletePartFileOnFailure);
            return VerifiedDownloadResult.Fail(download.Error ?? "下載失敗");
        }

        if (expectedFileSize is >= 0)
        {
            long actualSize = SafeFileSystem.GetFileLength(destinationPath);
            if (actualSize != expectedFileSize.Value)
            {
                CleanupDownloadFailure(destinationPath, deletePartFileOnFailure);
                return VerifiedDownloadResult.Fail($"檔案大小不符（預期 {expectedFileSize.Value} 位元組，實際 {actualSize} 位元組）");
            }
        }

        return VerifiedDownloadResult.Ok;
    }

    private static void CleanupDownloadFailure(string destinationPath, bool deletePartFileOnFailure)
    {
        SafeFileSystem.TryDeleteFile(destinationPath);
        if (deletePartFileOnFailure)
        {
            SafeFileSystem.TryDeleteFile(destinationPath + ".part");
        }
    }

    /// <summary>將位元組進度轉為 0–100 百分比；總長未知時不回報</summary>
    public static IProgress<HttpProgress>? ToPercentProgress(IProgress<int>? percentProgress) =>
        percentProgress is null
            ? null
            : new SynchronousProgress<HttpProgress>(p =>
            {
                if (p.TotalBytes > 0)
                {
                    percentProgress.Report(ProgressMapping.Map(p.BytesDownloaded, p.TotalBytes, 0, 100));
                }
            });
}
