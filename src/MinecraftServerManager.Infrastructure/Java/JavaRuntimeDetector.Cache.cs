using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Servers;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Java;

public sealed partial class JavaRuntimeDetector
{
    /// <summary>快取讀取結果；指紋不符時只含檔案未變的項目</summary>
    private sealed record CachedRuntimes(JavaRuntimeInfo[] Runtimes, bool FingerprintMatched);

    private async Task<CachedRuntimes?> TryLoadFromCacheAsync(string fingerprint, long generation, CancellationToken cancellationToken)
    {
        try
        {
            string cachePath = Path.Combine(_sources.CacheDirectory, CacheFileName);
            if (!SafeFileSystem.FileExists(cachePath))
            {
                return null;
            }

            var cacheData = await JsonCodec.ReadFileAsync<JavaCachePayload>(cachePath, cancellationToken).ConfigureAwait(false);
            if (cacheData?.Candidates is null or { Count: 0 })
            {
                return null;
            }

            bool fingerprintMatched = string.Equals(cacheData.SourceFingerprint, fingerprint, StringComparison.Ordinal);
            var validRuntimes = new List<JavaRuntimeInfo>();
            var toProbe = new List<string>();
            bool cacheChanged = false;
            foreach (var item in cacheData.Candidates)
            {
                cancellationToken.ThrowIfCancellationRequested();
                if (!string.IsNullOrWhiteSpace(item.Path) &&
                    SafeScriptValidator.IsLocalDriveAbsolutePath(item.Path) &&
                    SafeScriptValidator.IsJavaExecutableName(Path.GetFileName(item.Path)) &&
                    !IsIgnoredJavaPath(item.Path))
                {
                    try
                    {
                        // 單次 stat 同時判斷存在與取得大小、時間
                        if (SafeFileSystem.TryGetFileMetadata(item.Path) is not { } fileInfo)
                        {
                            cacheChanged = true;
                            continue;
                        }

                        if (item.LastWriteTimeUtcTicks > 0 &&
                            fileInfo.LastWriteTimeUtc.Ticks == item.LastWriteTimeUtcTicks &&
                            fileInfo.Length == item.FileSizeBytes &&
                            item.MajorVersion > 0 &&
                            !string.IsNullOrWhiteSpace(item.DetailedVersion) &&
                            IsValidJavawPath(item.JavawPath))
                        {
                            validRuntimes.Add(new JavaRuntimeInfo(
                                item.Path,
                                item.MajorVersion,
                                item.Is64Bit,
                                item.JavawPath,
                                item.Vendor ?? string.Empty,
                                item.DetailedVersion));
                            continue;
                        }
                    }
                    catch (Exception ex) when (ex is not OperationCanceledException)
                    {
                        Logger.Warning(ex, "讀取 Java 快取檔案中繼資料失敗: {Path}", item.Path);
                    }

                    // 檔案已變更或快取欄位無效：重新偵測，結果不論成敗都需回寫快取；指紋不符時交由完整列舉探測
                    cacheChanged = true;
                    if (!fingerprintMatched || IsShimLauncher(item.Path))
                    {
                        continue;
                    }

                    toProbe.Add(item.Path);
                }
                else
                {
                    cacheChanged = true;
                }
            }

            // 變動的項目平行重新偵測，參數與完整列舉相同
            if (toProbe.Count > 0)
            {
                var probed = new System.Collections.Concurrent.ConcurrentBag<JavaRuntimeInfo>();
                await Parallel.ForEachAsync(toProbe, CreateProbeOptions(cancellationToken), async (path, ct) =>
                {
                    if (await TryReadRuntimeAsync(path, ct).ConfigureAwait(false) is { } runtime)
                    {
                        probed.Add(runtime);
                    }
                }).ConfigureAwait(false);
                validRuntimes.AddRange(probed);
            }

            var normalized = Normalize(validRuntimes);
            if (!fingerprintMatched)
            {
                return new CachedRuntimes(normalized, FingerprintMatched: false);
            }

            if (normalized.Length == 0)
            {
                return null;
            }

            if (cacheChanged || normalized.Length != validRuntimes.Count)
            {
                SaveToCache(normalized, fingerprint, generation);
            }

            return new CachedRuntimes(normalized, FingerprintMatched: true);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "讀取 Java 偵測快取失敗，改為重新偵測");
            return null;
        }
    }

    /// <summary>javaw 路徑須為本機磁碟機完整路徑、合法檔名且檔案存在</summary>
    private static bool IsValidJavawPath(string? javawPath) =>
        !string.IsNullOrWhiteSpace(javawPath) &&
        SafeScriptValidator.IsLocalDriveAbsolutePath(javawPath) &&
        SafeScriptValidator.IsJavaExecutableName(Path.GetFileName(javawPath)) &&
        SafeFileSystem.FileExists(javawPath);

    private void SaveToCache(IReadOnlyList<JavaRuntimeInfo> runtimes, string fingerprint, long generation)
    {
        // 已有較新一輪偵測開始時，捨棄本輪結果
        if (Volatile.Read(ref _generation) != generation)
        {
            Logger.Information("Java 偵測結果已過時，略過寫入快取 (世代 {Generation})", generation);
            return;
        }

        try
        {
            string cacheDir = _sources.CacheDirectory;
            SafeFileSystem.CreateDirectory(cacheDir);
            string cachePath = Path.Combine(cacheDir, CacheFileName);

            // runtimes 已由 Normalize 去重排序
            var entries = runtimes
                .Where(static r => !string.IsNullOrWhiteSpace(r.ExecutablePath) &&
                            SafeScriptValidator.IsLocalDriveAbsolutePath(r.ExecutablePath))
                .Select(static r =>
                {
                    long lastWriteTicks = 0;
                    long fileSize = 0;
                    try
                    {
                        FileSystemMetadata fi = SafeFileSystem.GetFileMetadata(r.ExecutablePath);
                        lastWriteTicks = fi.LastWriteTimeUtc.Ticks;
                        fileSize = fi.Length;
                    }
                    catch (Exception ex) when (ex is not OperationCanceledException)
                    {
                        Logger.Warning(ex, "取得 Java 檔案中繼資料失敗: {Path}", r.ExecutablePath);
                    }
                    return new JavaCacheEntry(
                        r.ExecutablePath,
                        r.MajorVersion,
                        r.Is64Bit,
                        r.JavawPath,
                        r.Vendor,
                        lastWriteTicks,
                        fileSize,
                        r.DetailedVersion);
                })
                .ToList();

            var payload = new JavaCachePayload(entries, fingerprint);

            AtomicFileWriter.WriteJson(cachePath, payload, durable: false);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "寫入 Java 偵測快取失敗");
        }
    }
}
