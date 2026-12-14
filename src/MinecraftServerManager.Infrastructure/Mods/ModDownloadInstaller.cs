using System.Collections.Frozen;
using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Http;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Mods;

/// <summary>線上模組下載與原子交易安裝實作</summary>
public sealed class ModDownloadInstaller
{
    private const string StagingDirName = ".download_staging";
    private static readonly TimeSpan StaleStagingAge = TimeSpan.FromMinutes(30);
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ModDownloadInstaller));
    private static readonly FrozenSet<string> ModrinthHosts = TrustedHostPolicy.Hosts("cdn.modrinth.com", "modrinth.com");
    private static readonly RedirectHostPolicy ModrinthRedirectPolicy = RedirectHostPolicy.AllowHosts("cdn.modrinth.com", "modrinth.com");

    private readonly IHttpPort _httpPort;

    public ModDownloadInstaller(IHttpPort httpPort)
    {
        ArgumentNullException.ThrowIfNull(httpPort);
        _httpPort = httpPort;
    }

    public async Task<ModFileOperationResult> InstallRemoteModAsync(
        string modsDirectory,
        string downloadUrl,
        string fileName,
        string? expectedHash = null,
        string? hashAlgorithm = null,
        IProgress<int>? progress = null,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(modsDirectory);
        ArgumentException.ThrowIfNullOrWhiteSpace(downloadUrl);
        ArgumentException.ThrowIfNullOrWhiteSpace(fileName);
        cancellationToken.ThrowIfCancellationRequested();

        if (!TrustedHostPolicy.TryCreate(downloadUrl, ModrinthHosts, out Uri? downloadUri))
        {
            return ModFileOperationResult.Fail("模組下載來源非官方 Modrinth CDN，已拒絕下載");
        }

        if (string.IsNullOrWhiteSpace(expectedHash))
        {
            return ModFileOperationResult.Fail("線上模組缺少驗證用雜湊值，已拒絕下載");
        }

        string rawFileName = Path.GetFileName(fileName);
        if (!SafeFileSystem.TrySanitizeRelativePath(rawFileName, allowTrailingSeparator: false, out string safeFileName)
            || safeFileName.Contains(Path.DirectorySeparatorChar)
            || safeFileName.Contains(Path.AltDirectorySeparatorChar)
            || !ModHelpers.IsJarFileName(safeFileName)
            || string.IsNullOrWhiteSpace(ModHelpers.ModFilenameStem(safeFileName)))
        {
            return ModFileOperationResult.Fail("模組檔名無效或非 .jar 格式");
        }

        string stableModsDir = SafeFileSystem.ResolveStableDirectory(modsDirectory, create: true);
        string stagingRoot = ResolveStagingRoot(stableModsDir);
        SafeFileSystem.ResolveStableDirectory(stagingRoot, create: true);
        string stagingDir = Path.Combine(stagingRoot, Guid.NewGuid().ToString("N"));
        SafeFileSystem.ResolveStableDirectory(stagingDir, create: true);

        string tempFilePath = AtomicFileWriter.CreateTempSiblingPath(Path.Combine(stagingDir, safeFileName));
        string finalTargetPath = Path.Combine(stableModsDir, safeFileName);
        string? backupFilePath = null;
        string algo = !string.IsNullOrEmpty(hashAlgorithm) ? hashAlgorithm : HashAlgorithmNames.Sha512;

        try
        {
            var downloadResult = await VerifiedDownloadHelper.DownloadAsync(
                _httpPort,
                downloadUri,
                ModrinthRedirectPolicy,
                tempFilePath,
                expectedHash: expectedHash,
                expectedHashAlgorithm: algo,
                progress: VerifiedDownloadHelper.ToPercentProgress(progress),
                cancellationToken: cancellationToken).ConfigureAwait(false);

            if (!downloadResult.Success)
            {
                Rollback(stableModsDir, tempFilePath, finalTargetPath, backupFilePath);
                return ModFileOperationResult.Fail($"下載或雜湊驗證失敗：{downloadResult.Error}");
            }

            if (SafeFileSystem.FileExists(finalTargetPath))
            {
                backupFilePath = Path.Combine(stagingDir, $"{safeFileName}.bak");
                if (!SafeFileSystem.MoveWithin(stableModsDir, finalTargetPath, backupFilePath))
                {
                    backupFilePath = null;
                    Rollback(stableModsDir, tempFilePath, finalTargetPath, backupFilePath);
                    return ModFileOperationResult.Fail("無法備份既有模組檔案");
                }
            }

            if (!SafeFileSystem.MoveWithin(stableModsDir, tempFilePath, finalTargetPath))
            {
                Rollback(stableModsDir, tempFilePath, finalTargetPath, backupFilePath);
                return ModFileOperationResult.Fail("無法移動模組檔案至目標位置");
            }

            if (backupFilePath is not null && SafeFileSystem.FileExists(backupFilePath))
            {
                SafeFileSystem.DeleteWithin(stagingDir, backupFilePath);
            }

            return ModFileOperationResult.Success("安裝成功");
        }
        catch (OperationCanceledException)
        {
            Logger.Information("線上模組安裝已取消，已回復暫存檔案: {FileName}", safeFileName);
            Rollback(stableModsDir, tempFilePath, finalTargetPath, backupFilePath);
            return ModFileOperationResult.Cancel("已取消安裝");
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "安裝線上模組失敗: {FileName}", safeFileName);
            Rollback(stableModsDir, tempFilePath, finalTargetPath, backupFilePath);
            return ModFileOperationResult.Fail($"安裝失敗：{ex.Message}");
        }
        finally
        {
            TryCleanupStagingDir(stableModsDir, stagingDir);
        }
    }

    /// <summary>清理模組目錄中的 .download_staging 暫存資料夾（避免誤刪併發進行中的下載子項）</summary>
    public static void CleanupStagingDirectory(string modsDirectory)
    {
        try
        {
            string stableModsDir = SafeFileSystem.ResolveStableDirectory(modsDirectory);
            string stagingRoot = ResolveStagingRoot(stableModsDir);
            if (!SafeFileSystem.DirectoryExists(stagingRoot))
            {
                return;
            }

            var now = DateTimeOffset.UtcNow;
            foreach (var entry in SafeFileSystem.ListBoundedDirectory(stagingRoot, rejectReparse: true))
            {
                if (entry.IsDirectory)
                {
                    if (SafeFileSystem.IsDirectoryEmpty(entry.FullPath) ||
                        (now - entry.LastWriteTimeUtc) > StaleStagingAge)
                    {
                        SafeFileSystem.DeleteWithin(stagingRoot, entry.FullPath);
                    }
                }
                else
                {
                    SafeFileSystem.DeleteWithin(stagingRoot, entry.FullPath);
                }
            }

            if (SafeFileSystem.IsDirectoryEmpty(stagingRoot))
            {
                SafeFileSystem.DeleteWithin(stableModsDir, stagingRoot);
            }
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "清理模組暫存目錄失敗");
        }
    }

    /// <summary>是否為官方 Modrinth 來源（HTTPS、預設埠、無使用者資訊）</summary>
    public static bool IsOfficialModrinthSource(string? url) => TrustedHostPolicy.IsTrusted(url, ModrinthHosts);

    private static string ResolveStagingRoot(string stableModsDir) => Path.Combine(stableModsDir, StagingDirName);

    private static void TryCleanupStagingDir(string stableModsDir, string stagingDir)
    {
        try
        {
            if (SafeFileSystem.DirectoryExists(stagingDir) && SafeFileSystem.IsDirectoryEmpty(stagingDir))
            {
                SafeFileSystem.DeleteWithin(stableModsDir, stagingDir);
            }
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "清理暫存子目錄失敗");
        }
    }

    private static void Rollback(string stableModsDir, string tempPath, string targetPath, string? backupPath)
    {
        try
        {
            foreach (string leftover in (ReadOnlySpan<string>)[tempPath, tempPath + ".part"])
            {
                if (SafeFileSystem.FileExists(leftover))
                {
                    SafeFileSystem.DeleteWithin(stableModsDir, leftover);
                }
            }

            if (backupPath is not null && SafeFileSystem.FileExists(backupPath))
            {
                if (!SafeFileSystem.MoveWithin(stableModsDir, backupPath, targetPath))
                {
                    Logger.Error("模組安裝復原失敗，原檔保留於: {BackupPath}", backupPath);
                }
            }
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "模組安裝復原（Rollback）失敗");
        }
    }
}
