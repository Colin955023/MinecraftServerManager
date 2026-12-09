using System.Globalization;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Servers;

/// <summary>伺服器備份與交易式還原服務</summary>
public sealed partial class ServerBackupService : IServerBackupService
{
    private const int CleanupRetryCount = 3;
    private const string BackupPrefix = "backup-";
    private const string ZipExtension = ".zip";
    private const string TimestampFormat = "yyyyMMdd-HHmmss";
    private static readonly string BackupLimitExceededMessage = $"伺服器檔案數量或大小超過安全備份上限（安全上限：{SafeFileSystem.DefaultMaxEntries} 個項目或 128 GB）。請清理地圖快取或暫存檔案後重試。";

    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ServerBackupService));
    private static readonly TimeSpan CleanupRetryDelay = TimeSpan.FromMilliseconds(200);
    private static readonly TimeSpan ProgressReportInterval = TimeSpan.FromMilliseconds(100);

    private readonly string _resolvedServersRoot;
    private readonly Func<int> _retentionCountProvider;
    private readonly KeyedAsyncLock _serverGates = new();
    private readonly TimeProvider _timeProvider;

    public ServerBackupService(string serversRoot, Func<int> retentionCountProvider, TimeProvider timeProvider)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serversRoot);
        ArgumentNullException.ThrowIfNull(retentionCountProvider);
        ArgumentNullException.ThrowIfNull(timeProvider);
        _timeProvider = timeProvider;
        _resolvedServersRoot = SafeFileSystem.ResolveStableDirectory(serversRoot);
        _retentionCountProvider = retentionCountProvider;
    }

    public Task<IReadOnlyList<ServerBackupInfo>> ListBackupsAsync(
        string serverName,
        string? backupDirectory = null,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);
        cancellationToken.ThrowIfCancellationRequested();

        if (string.IsNullOrWhiteSpace(backupDirectory))
        {
            return Task.FromResult<IReadOnlyList<ServerBackupInfo>>([]);
        }

        return Task.Run(() => ListBackups(serverName, backupDirectory), cancellationToken);
    }

    private IReadOnlyList<ServerBackupInfo> ListBackups(string serverName, string backupDirectory)
    {
        string backupsDir = ResolveExternalBackupDirectory(backupDirectory, create: false);
        return !SafeFileSystem.DirectoryExists(backupsDir)
            ? []
            : [.. EnumerateServerBackups(serverName, backupsDir).OrderByDescending(static b => b.CreatedAt)];
    }

    public Task<ServerBackupSummary> GetBackupSummaryAsync(string serverName, string? backupDirectory, CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);
        if (string.IsNullOrWhiteSpace(backupDirectory))
        {
            return Task.FromResult(new ServerBackupSummary(ServerBackupSummaryStatus.NotConfigured));
        }

        return Task.Run(() => GetBackupSummary(serverName, backupDirectory), cancellationToken);
    }

    private static ServerBackupSummary GetBackupSummary(string serverName, string backupDirectory)
    {
        try
        {
            if (!SafeFileSystem.DirectoryExists(backupDirectory))
            {
                return new ServerBackupSummary(ServerBackupSummaryStatus.DirectoryMissing);
            }

            int count = 0;
            DateTimeOffset? latestUtc = null;
            foreach (var backup in EnumerateServerBackups(serverName, backupDirectory))
            {
                count++;
                if (latestUtc is null || backup.CreatedAt > latestUtc)
                {
                    latestUtc = backup.CreatedAt;
                }
            }

            return count > 0
                ? new ServerBackupSummary(ServerBackupSummaryStatus.HasBackups, count, latestUtc?.ToLocalTime())
                : new ServerBackupSummary(ServerBackupSummaryStatus.NoBackups);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "讀取備份清單失敗 ({Path})", backupDirectory);
            return new ServerBackupSummary(ServerBackupSummaryStatus.ReadFailed);
        }
    }

    private static IEnumerable<ServerBackupInfo> EnumerateServerBackups(string serverName, string backupDirectory)
    {
        foreach (var entry in SafeFileSystem.ListBoundedDirectory(backupDirectory, rejectReparse: false))
        {
            if (entry.IsDirectory || !entry.FullPath.EndsWith(ZipExtension, StringComparison.OrdinalIgnoreCase))
            {
                continue;
            }

            string fileName = Path.GetFileName(entry.FullPath);
            if (IsBackupFileFor(serverName, fileName))
            {
                yield return new ServerBackupInfo(
                    FileName: fileName,
                    FullPath: entry.FullPath,
                    SizeBytes: entry.Length,
                    CreatedAt: new DateTimeOffset(DateTime.SpecifyKind(entry.LastWriteTimeUtc, DateTimeKind.Utc)));
            }
        }
    }

    public Task<string?> ValidateBackupDestinationAsync(string destinationPath, CancellationToken cancellationToken = default)
    {
        if (string.IsNullOrWhiteSpace(destinationPath))
        {
            return Task.FromResult<string?>("未指定備份路徑");
        }

        return Task.Run(() => ValidateBackupDestination(destinationPath), cancellationToken);
    }

    private string? ValidateBackupDestination(string destinationPath)
    {
        try
        {
            string targetDir = SafeFileSystem.FileExists(destinationPath) || destinationPath.EndsWith(ZipExtension, StringComparison.OrdinalIgnoreCase)
                ? (Path.GetDirectoryName(destinationPath) ?? destinationPath)
                : destinationPath;

            return IsInsideServersRoot(targetDir)
                ? "備份路徑不得位於伺服器存放目錄或其子目錄內，請重新選擇其他外部資料夾。"
                : null;
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "路徑邊界解析失敗");
            return $"路徑解析失敗：{ex.Message}";
        }
    }

    public Task<string> PrepareBackupFilePathAsync(string serverName, string destinationDirectory, CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);
        ArgumentException.ThrowIfNullOrWhiteSpace(destinationDirectory);

        return Task.Run(() =>
        {
            string resolvedDirectory = ResolveExternalBackupDirectory(destinationDirectory, create: true);
            return Path.Combine(resolvedDirectory, BuildBackupFileName(serverName, shortId: null));
        }, cancellationToken);
    }

    /// <summary>以本機時間產生備份檔名：<c>backup-{伺服器}-{時間戳記}[-{識別碼}].zip</c></summary>
    private string BuildBackupFileName(string serverName, string? shortId)
    {
        string timestamp = FormatLocalTimestamp();
        return shortId is null
            ? $"{BackupPrefix}{serverName}-{timestamp}{ZipExtension}"
            : $"{BackupPrefix}{serverName}-{timestamp}-{shortId}{ZipExtension}";
    }

    private string FormatLocalTimestamp() =>
        _timeProvider.GetLocalNow().ToString(TimestampFormat, CultureInfo.InvariantCulture);

    /// <summary>是否為指定伺服器的備份檔（名稱後須接時間戳記）</summary>
    internal static bool IsBackupFileFor(string serverName, string fileName)
    {
        ReadOnlySpan<char> file = fileName;
        ReadOnlySpan<char> name = serverName;
        return MatchesBackupName(file, BackupPrefix, name) || MatchesBackupName(file, default, name);
    }

    private static bool MatchesBackupName(ReadOnlySpan<char> fileName, ReadOnlySpan<char> prefix, ReadOnlySpan<char> serverName)
    {
        if (!fileName.StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
        {
            return false;
        }

        ReadOnlySpan<char> rest = fileName[prefix.Length..];
        if (!rest.StartsWith(serverName, StringComparison.OrdinalIgnoreCase))
        {
            return false;
        }

        rest = rest[serverName.Length..];
        if (rest.Equals(ZipExtension, StringComparison.OrdinalIgnoreCase))
        {
            return true;
        }

        // 時間戳記格式：-yyyyMMdd-HHmmss，後接選用識別碼與 .zip
        const int stampLength = 1 + 8 + 1 + 6;
        return rest.Length >= stampLength + ZipExtension.Length
            && rest.EndsWith(ZipExtension, StringComparison.OrdinalIgnoreCase)
            && rest[0] == '-'
            && rest.Slice(1, 8).ContainsAnyExceptInRange('0', '9') is false
            && rest[9] == '-'
            && rest.Slice(10, 6).ContainsAnyExceptInRange('0', '9') is false;
    }

    /// <summary>伺服器名稱須為單一路徑段且解析後位於伺服器根目錄內</summary>
    private string GetServerDirectory(string serverName, bool create = false) =>
        ServerSetupHelpers.ResolveServerDirectory(_resolvedServersRoot, serverName, create);

    private string ResolveExternalBackupDirectory(string backupDirectory, bool create)
    {
        if (IsInsideServersRoot(backupDirectory))
        {
            throw new InvalidOperationException("備份資料夾不得位於伺服器根目錄 (servers/) 或其子目錄內");
        }

        if (!create && !SafeFileSystem.DirectoryExists(backupDirectory))
        {
            return Path.GetFullPath(backupDirectory);
        }

        string resolved = SafeFileSystem.ResolveStableDirectory(backupDirectory, create: create);
        if (IsInsideServersRoot(resolved))
        {
            throw new InvalidOperationException("備份資料夾不得位於伺服器根目錄 (servers/) 或其子目錄內");
        }

        return resolved;
    }

    /// <summary>路徑是否位於伺服器存放目錄或其子目錄內（備份不得存放於此）</summary>
    private bool IsInsideServersRoot(string path) =>
        SafeFileSystem.IsPathWithinOrUnsafe(Path.GetFullPath(_resolvedServersRoot), Path.GetFullPath(path), strict: false);
}
