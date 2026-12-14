using System.Buffers;
using System.Reflection.PortableExecutable;
using MinecraftServerManager.Core;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Http;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Services;

/// <summary>自動更新：下載驗證 ZIP，備份後覆蓋主程式並重啟</summary>
public sealed partial class AppUpdateService : IAppUpdateService
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(AppUpdateService));
    /// <summary>ZIP 內的主程式檔名</summary>
    internal const string PackageExecutableName = "MinecraftServerManager.exe";

    /// <summary>更新用的暫存與備份資料夾名稱</summary>
    internal const string StagingDirectoryName = "update_staging";
    internal const string BackupDirectoryName = "update_backup";

    private static readonly SearchValues<char> InvalidFileNameChars = SearchValues.Create(Path.GetInvalidFileNameChars());
    private static readonly RedirectHostPolicy GitHubAssetRedirectPolicy = RedirectHostPolicy.AllowHosts(
        "github.com",
        "objects.githubusercontent.com",
        "release-assets.githubusercontent.com");

    private readonly IHttpPort _httpPort;
    private readonly string _updatesDirectory;
    private readonly IProcessRunner _processRunner;
    private readonly TimeProvider _timeProvider;

    /// <summary>下載後超過此時間仍未套用的更新檔視為過期</summary>
    private static readonly TimeSpan StalePackageAge = TimeSpan.FromDays(7);

    public AppUpdateService(
        IHttpPort httpPort,
        string updatesDirectory,
        IProcessRunner processRunner,
        TimeProvider timeProvider)
    {
        ArgumentNullException.ThrowIfNull(httpPort);
        ArgumentException.ThrowIfNullOrWhiteSpace(updatesDirectory);
        ArgumentNullException.ThrowIfNull(processRunner);
        ArgumentNullException.ThrowIfNull(timeProvider);
        _httpPort = httpPort;
        _updatesDirectory = updatesDirectory;
        _processRunner = processRunner;
        _timeProvider = timeProvider;
    }

    public async Task<VerifiedUpdate> DownloadAndVerifyUpdateAsync(
        UpdateCheckResult update,
        IProgress<(int Percentage, string StatusMessage)>? progress = null,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(update);

        if (!VersionValue.TryParse(update.LatestVersion, out var latestVersion) ||
            !VersionValue.TryParse(AppInfo.Version, out var currentVersion) ||
            latestVersion <= currentVersion)
        {
            throw new InvalidDataException($"更新版本（{update.LatestVersion}）必須嚴格大於目前版本（{AppInfo.Version}），已拒絕降級或重新安裝。");
        }

        if (string.IsNullOrWhiteSpace(update.DownloadUrl) || !Uri.TryCreate(update.DownloadUrl, UriKind.Absolute, out var downloadUri))
        {
            throw new InvalidOperationException("更新資訊中缺少有效的下載位址。");
        }

        if (!GitHubReleaseTrustPolicy.IsTrustedAssetUrl(update.DownloadUrl, update.LatestVersion))
        {
            throw new InvalidDataException("更新檔下載位址不是本專案官方 GitHub Release，已拒絕自動更新。");
        }

        if (!GitHubReleaseTrustPolicy.IsTrustedAssetUrl(update.Sha256ChecksumUrl, update.LatestVersion)
            || !Uri.TryCreate(update.Sha256ChecksumUrl, UriKind.Absolute, out var checksumUri))
        {
            throw new InvalidDataException("更新資訊缺少有效的官方 SHA-256 雜湊檔網址，已拒絕自動更新。");
        }

        progress?.Report((5, "正在取得安全驗證資訊 (SHA-256)..."));
        string? checksumText = await _httpPort.GetTextAsync(checksumUri, GitHubAssetRedirectPolicy, cancellationToken).ConfigureAwait(false);
        if (ParseExpectedSha256(checksumText, Path.GetFileName(downloadUri.LocalPath)) is not { } expectedSha256)
        {
            throw new InvalidDataException("無法取得有效的 SHA-256 雜湊值，已拒絕自動更新。");
        }

        Logger.Information("成功取得預期 SHA-256 雜湊值: {Hash}", expectedSha256);

        string targetDir = _updatesDirectory;
        SafeFileSystem.CreateDirectory(targetDir);

        string targetFilePath = ResolveTargetFilePath(targetDir, downloadUri, update.LatestVersion);

        // 已下載且雜湊相符時直接沿用
        if (SafeFileSystem.FileExists(targetFilePath))
        {
            string existingHash = await HashCalculator.ComputeFileHashAsync(targetFilePath, HashAlgorithmNames.Sha256, cancellationToken: cancellationToken).ConfigureAwait(false);
            if (string.Equals(existingHash, expectedSha256, StringComparison.OrdinalIgnoreCase) && IsUpdatePackage(targetFilePath))
            {
                Logger.Information("更新檔案已存在且通過 SHA-256 驗證: {Path}", targetFilePath);
                progress?.Report((100, "更新檔案已備妥且驗證通過。"));
                return new VerifiedUpdate(targetFilePath, expectedSha256);
            }
        }

        progress?.Report((10, "正在下載主程式更新檔..."));
        var httpProgress = progress is null ? null : new SynchronousProgress<HttpProgress>(p =>
        {
            int percent = ProgressMapping.Map(p.BytesDownloaded, p.TotalBytes, 10, 90, unknown: 50);
            string msg = p.TotalBytes > 0
                ? $"正在下載主程式更新檔 ({UnitFormatter.FormatBytes(p.BytesDownloaded)} / {UnitFormatter.FormatBytes(p.TotalBytes)})..."
                : $"正在下載主程式更新檔 ({UnitFormatter.FormatBytes(p.BytesDownloaded)})...";
            progress.Report((percent, msg));
        });

        // 下載時已驗證 SHA-256 並限定 GitHub 資產重導向主機白名單，失敗時一併清除 .part
        var downloadResult = await VerifiedDownloadHelper.DownloadAsync(
            _httpPort,
            downloadUri,
            GitHubAssetRedirectPolicy,
            targetFilePath,
            expectedHash: expectedSha256,
            expectedHashAlgorithm: HashAlgorithmNames.Sha256,
            progress: httpProgress,
            deletePartFileOnFailure: true,
            cancellationToken: cancellationToken).ConfigureAwait(false);

        if (!downloadResult.Success)
        {
            throw new InvalidOperationException($"下載或驗證更新檔案失敗: {downloadResult.Error}");
        }

        progress?.Report((95, "正在驗證更新套件結構..."));
        if (!IsUpdatePackage(targetFilePath))
        {
            DeleteDownloadArtifacts(targetFilePath);
            throw new InvalidDataException($"更新檔案不是根目錄含 {PackageExecutableName} 的發布 ZIP，已拒絕更新。");
        }

        progress?.Report((100, "更新檔案驗證通過！"));
        Logger.Information("主程式更新檔下載並通過所有安全驗證: {Path}", targetFilePath);
        return new VerifiedUpdate(targetFilePath, expectedSha256);
    }

    public void ApplyUpdateAndRestart(VerifiedUpdate update, Action<Action> launchReplacement)
    {
        ArgumentNullException.ThrowIfNull(update);
        ArgumentNullException.ThrowIfNull(launchReplacement);

        string? currentExePath = Environment.ProcessPath;
        if (string.IsNullOrWhiteSpace(currentExePath) || !SafeFileSystem.FileExists(currentExePath))
        {
            throw new InvalidOperationException("無法判斷目前應用程式的執行檔路徑，無法套用自動更新。");
        }

        ApplyUpdateAndRestartCore(currentExePath, update, launchReplacement);
    }

    /// <summary>解壓縮、備份舊檔、搬入新檔並啟動；失敗即還原</summary>
    internal void ApplyUpdateAndRestartCore(string currentExePath, VerifiedUpdate update, Action<Action> launchReplacement)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(currentExePath);
        ArgumentNullException.ThrowIfNull(update);
        ArgumentException.ThrowIfNullOrWhiteSpace(update.FilePath);
        string verifiedPackagePath = update.FilePath;
        ArgumentNullException.ThrowIfNull(launchReplacement);

        if (!SafeFileSystem.FileExists(verifiedPackagePath))
        {
            throw new FileNotFoundException("找不到已驗證的更新檔案。", verifiedPackagePath);
        }

        if (!SafeFileSystem.FileExists(currentExePath) || Path.GetDirectoryName(currentExePath) is not { Length: > 0 } installDir)
        {
            throw new InvalidOperationException("無法判斷目前應用程式的執行檔路徑，無法套用自動更新。");
        }

        // 重新計算雜湊，防止檔案在驗證後遭替換
        string packageHash = HashCalculator.ComputeFileSha256(verifiedPackagePath);
        if (!string.Equals(packageHash, update.Sha256, StringComparison.OrdinalIgnoreCase))
        {
            throw new InvalidDataException("更新檔案的 SHA-256 與驗證時不符，已拒絕套用。");
        }

        string stagingDir = Path.Combine(installDir, StagingDirectoryName);
        string backupDir = Path.Combine(installDir, BackupDirectoryName);
        List<string> replaced = [];
        List<string> added = [];
        try
        {
            // 資料夾無法寫入時會在此失敗，改為引導手動下載
            DeleteDirectoryIfExists(installDir, stagingDir);
            DeleteDirectoryIfExists(installDir, backupDir);

            // 與主程式位於同一磁碟，搬移檔案只需重新命名
            SafeZipArchive.Extract(verifiedPackagePath, stagingDir);
            string stagedExe = Path.Combine(stagingDir, PackageExecutableName);
            if (!SafeFileSystem.FileExists(stagedExe) || !IsX64Executable(stagedExe))
            {
                throw new InvalidDataException($"更新套件缺少結構合法的 x64 {PackageExecutableName}，已拒絕套用。");
            }

            try
            {
                foreach (string stagedFile in SafeFileSystem.EnumerateFiles(stagingDir, "*", SearchOption.AllDirectories))
                {
                    string relativePath = Path.GetRelativePath(stagingDir, stagedFile);
                    string target = Path.Combine(installDir, relativePath);
                    if (SafeFileSystem.FileExists(target))
                    {
                        // Windows 允許重新命名執行中的 exe 與已載入的 DLL
                        SafeFileSystem.MovePath(target, Path.Combine(backupDir, relativePath));
                        replaced.Add(relativePath);
                    }
                    else
                    {
                        added.Add(relativePath);
                    }

                    SafeFileSystem.MovePath(stagedFile, target);
                }

                string newExePath = Path.Combine(installDir, PackageExecutableName);
                launchReplacement(() => _processRunner.StartDetached(new ProcessStartSpec(
                    newExePath,
                    [],
                    WorkingDirectory: installDir,
                    CreateNoWindow: false)));
            }
            catch (Exception swapEx)
            {
                RestorePreviousVersion(installDir, backupDir, replaced, added);
                throw new InvalidOperationException($"覆蓋或啟動新版主程式失敗，已嘗試復原: {swapEx.Message}", swapEx);
            }

            Logger.Information("新版主程式已覆蓋並啟動: Directory={Directory}, Replaced={Replaced}, Added={Added}", installDir, replaced.Count, added.Count);
            SafeFileSystem.TryDeleteFile(verifiedPackagePath);
        }
        catch (Exception ex) when (ex is not InvalidOperationException and not FileNotFoundException and not InvalidDataException)
        {
            Logger.Error(ex, "套用自動更新失敗");
            throw new InvalidOperationException($"套用自動更新發生錯誤: {ex.Message}", ex);
        }
        finally
        {
            TryDeleteDirectory(installDir, stagingDir);
        }
    }

    /// <summary>刪除新增的檔案，並將備份移回原位</summary>
    private static void RestorePreviousVersion(string installDir, string backupDir, List<string> replaced, List<string> added)
    {
        foreach (string relativePath in added)
        {
            SafeFileSystem.TryDeleteFile(Path.Combine(installDir, relativePath));
        }

        bool restoredAll = true;
        foreach (string relativePath in replaced)
        {
            try
            {
                SafeFileSystem.MovePath(Path.Combine(backupDir, relativePath), Path.Combine(installDir, relativePath), overwrite: true);
            }
            catch (Exception rollbackEx) when (rollbackEx is not OperationCanceledException)
            {
                restoredAll = false;
                Logger.Error(rollbackEx, "復原舊版主程式檔案失敗，備份保留於 {Backup}: {Path}", backupDir, relativePath);
            }
        }

        if (restoredAll)
        {
            TryDeleteDirectory(installDir, backupDir);
        }
    }

    private static void DeleteDirectoryIfExists(string installDir, string directory)
    {
        if (SafeFileSystem.DirectoryExists(directory) && !SafeFileSystem.DeleteWithin(installDir, directory))
        {
            throw new IOException($"無法清除前次更新殘留的資料夾：{directory}");
        }
    }

    private static bool TryDeleteDirectory(string installDir, string directory)
    {
        try
        {
            return SafeFileSystem.DirectoryExists(directory) && SafeFileSystem.DeleteWithin(installDir, directory);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            Logger.Warning(ex, "清理更新資料夾失敗: {Path}", directory);
            return false;
        }
    }

    /// <summary>由下載位址取得安全檔名；非 .zip 或含無效字元時改用版本命名，並確認位於更新目錄內</summary>
    internal static string ResolveTargetFilePath(string targetDir, Uri downloadUri, string latestVersion)
    {
        string fileName = Path.GetFileName(downloadUri.LocalPath);
        if (!IsSafePackageFileName(fileName))
        {
            fileName = $"MinecraftServerManager-{latestVersion}.zip";
        }

        if (!IsSafePackageFileName(fileName))
        {
            fileName = "MinecraftServerManager-update.zip";
        }

        string targetFilePath = Path.Combine(targetDir, fileName);
        if (!SafeFileSystem.IsPathWithin(targetDir, targetFilePath, strict: false))
        {
            throw new InvalidDataException("更新檔案路徑超出更新目錄，已拒絕自動更新。");
        }

        return targetFilePath;
    }

    private static bool IsSafePackageFileName(string? fileName) =>
        !string.IsNullOrWhiteSpace(fileName) &&
        fileName.EndsWith(".zip", StringComparison.OrdinalIgnoreCase) &&
        fileName.AsSpan().IndexOfAny(InvalidFileNameChars) < 0 &&
        fileName.Trim().Length == fileName.Length &&
        !fileName.StartsWith('.');

    /// <summary>逐行解析「雜湊 檔名」格式，優先取檔名相符者；僅有一行且無檔名時接受該雜湊</summary>
    internal static string? ParseExpectedSha256(string? checksumText, string fileName)
    {
        if (string.IsNullOrWhiteSpace(checksumText))
        {
            return null;
        }

        string? bareHash = null;
        int hashLines = 0;
        foreach (var lineRange in checksumText.AsSpan().EnumerateLines())
        {
            ReadOnlySpan<char> line = lineRange.Trim();
            if (line.IsEmpty)
            {
                continue;
            }

            int separator = line.IndexOfAny(' ', '\t');
            ReadOnlySpan<char> hash = separator < 0 ? line : line[..separator];
            if (!HashCalculator.IsHexDigest(hash, 64))
            {
                continue;
            }

            hashLines++;
            if (separator < 0)
            {
                bareHash = hash.ToString().ToLowerInvariant();
                continue;
            }

            // 二進位模式以 * 前綴標示檔名
            ReadOnlySpan<char> name = line[separator..].TrimStart().TrimStart('*');
            if (name.Equals(fileName, StringComparison.OrdinalIgnoreCase))
            {
                return hash.ToString().ToLowerInvariant();
            }
        }

        return hashLines == 1 ? bareHash : null;
    }

    /// <summary>ZIP 安全且根目錄有主程式</summary>
    private static bool IsUpdatePackage(string filePath)
    {
        try
        {
            using var archive = SafeZipArchive.OpenRead(filePath);
            // 頂層不得含更新用的暫存或備份資料夾，否則覆蓋時會寫進這兩個資料夾
            return archive.Entries.Any(static e => string.Equals(e.FullName, PackageExecutableName, StringComparison.OrdinalIgnoreCase))
                && !archive.Entries.Any(static e => IsReservedTopLevel(e.FullName));
        }
        catch (IOException ex)
        {
            Logger.Warning(ex, "更新檔案不是有效的 ZIP: {Path}", filePath);
            return false;
        }
    }

    private static bool IsReservedTopLevel(string entryName)
    {
        ReadOnlySpan<char> name = entryName.AsSpan().TrimStart('/');
        int separator = name.IndexOfAny('/', '\\');
        ReadOnlySpan<char> first = separator < 0 ? name : name[..separator];
        return first.Equals(StagingDirectoryName, StringComparison.OrdinalIgnoreCase)
            || first.Equals(BackupDirectoryName, StringComparison.OrdinalIgnoreCase);
    }

    /// <summary>主程式僅發布 x64；拒絕 DLL 與其他架構</summary>
    private static bool IsX64Executable(string filePath) =>
        PortableExecutableInspector.TryReadExecutableMachine(filePath) == Machine.Amd64;

    private static void DeleteDownloadArtifacts(string targetFilePath)
    {
        SafeFileSystem.TryDeleteFile(targetFilePath);
        SafeFileSystem.TryDeleteFile(targetFilePath + ".part");
    }

    /// <summary>刪除前次更新的備份與暫存資料夾，以及過期的更新下載檔（背景呼叫）</summary>
    public void CleanupPreviousUpdateBackup()
    {
        if (Path.GetDirectoryName(Environment.ProcessPath) is { Length: > 0 } installDir)
        {
            CleanupUpdateDirectories(installDir);
        }

        CleanupStalePackages();
    }

    /// <summary>刪除超過 7 天未套用的更新 ZIP 與未完成下載；失敗只記錄警告</summary>
    internal void CleanupStalePackages()
    {
        if (!SafeFileSystem.DirectoryExists(_updatesDirectory))
        {
            return;
        }

        DateTime cutoffUtc = _timeProvider.GetUtcNow().UtcDateTime - StalePackageAge;
        try
        {
            foreach (FileSystemEntry entry in SafeFileSystem.ListBoundedDirectory(_updatesDirectory, rejectReparse: true))
            {
                if (!entry.IsDirectory
                    && entry.LastWriteTimeUtc < cutoffUtc
                    && (entry.FullPath.EndsWith(".zip", StringComparison.OrdinalIgnoreCase) || entry.FullPath.EndsWith(".part", StringComparison.OrdinalIgnoreCase))
                    && SafeFileSystem.TryDeleteFile(entry.FullPath))
                {
                    Logger.Information("已刪除過期的更新下載檔: {Path}", entry.FullPath);
                }
            }
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            Logger.Warning(ex, "清理過期的更新下載檔失敗: {Path}", _updatesDirectory);
        }
    }

    /// <summary>刪除更新備份與暫存資料夾</summary>
    internal static void CleanupUpdateDirectories(string installDir)
    {
        foreach (string name in (string[])[BackupDirectoryName, StagingDirectoryName])
        {
            string directory = Path.Combine(installDir, name);
            if (SafeFileSystem.DirectoryExists(directory) && TryDeleteDirectory(installDir, directory))
            {
                Logger.Information("已清理前次更新資料夾: {Path}", directory);
            }
        }
    }
}
