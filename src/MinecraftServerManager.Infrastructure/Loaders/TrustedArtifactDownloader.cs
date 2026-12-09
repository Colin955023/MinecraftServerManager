using MinecraftServerManager.Core.Loaders;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Infrastructure.Http;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Loaders;

/// <summary>載入器構件下載：經 <see cref="VerifiedDownloadHelper"/> 驗證雜湊並轉為安裝進度，失敗擲出例外</summary>
internal static class TrustedArtifactDownloader
{
    public static async Task DownloadVerifiedAsync(
        IHttpPort httpPort,
        Uri downloadUri,
        RedirectHostPolicy redirectPolicy,
        string destinationFilePath,
        string expectedHash,
        string hashAlgorithm,
        IProgress<LoaderInstallProgress>? progress,
        int minProgressPct,
        int maxProgressPct,
        string artifactDisplayName,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(redirectPolicy);
        progress?.Report(new LoaderInstallProgress(LoaderInstallPhase.Downloading, $"正在下載 {artifactDisplayName}...", minProgressPct));

        var downloadResult = await VerifiedDownloadHelper.DownloadAsync(
            httpPort,
            downloadUri,
            redirectPolicy,
            destinationFilePath,
            expectedHash,
            hashAlgorithm,
            progress: progress is null ? null : new SynchronousProgress<HttpProgress>(p =>
            {
                int pct = ProgressMapping.Map(p.BytesDownloaded, p.TotalBytes, minProgressPct, maxProgressPct);
                progress.Report(new LoaderInstallProgress(LoaderInstallPhase.Downloading, $"正在下載 {artifactDisplayName} ({UnitFormatter.FormatBytes(p.BytesDownloaded)})...", pct));
            }),
            cancellationToken: cancellationToken).ConfigureAwait(false);

        if (!downloadResult.Success)
        {
            throw new InvalidOperationException($"下載 {artifactDisplayName} 失敗：{downloadResult.Error}");
        }
    }
}
