using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Servers;

public sealed partial class ServerBackupService
{
    public async Task<ServerBackupResult> CreateBackupAsync(
        string serverName,
        BackupMode mode,
        string? destinationPath = null,
        string? comment = null,
        IProgress<ServerBackupProgressReport>? progress = null,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);
        cancellationToken.ThrowIfCancellationRequested();

        string serverDir = GetServerDirectory(serverName);
        if (!SafeFileSystem.DirectoryExists(serverDir))
        {
            throw new DirectoryNotFoundException($"找不到伺服器目錄：{serverDir}");
        }

        if (string.IsNullOrWhiteSpace(destinationPath))
        {
            throw new InvalidOperationException("未指定備份目標路徑。備份必須存放於伺服器目錄以外之外部資料夾。");
        }

        if (IsInsideServersRoot(destinationPath))
        {
            throw new InvalidOperationException("備份路徑不得位於伺服器根目錄 (servers/) 或其子目錄內，請選擇其他儲存位置");
        }

        // 同伺服器的備份與還原互斥
        using var gate = await _serverGates.AcquireAsync(serverName, cancellationToken).ConfigureAwait(false);

        string backupFileName = BuildBackupFileName(serverName, Guid.NewGuid().ToString("N")[..6]);

        string backupDirectory;
        string backupFilePath;
        if (destinationPath.EndsWith(ZipExtension, StringComparison.OrdinalIgnoreCase))
        {
            string fullDestinationPath = Path.GetFullPath(destinationPath);
            backupFileName = Path.GetFileName(fullDestinationPath);
            string? parentDir = Path.GetDirectoryName(fullDestinationPath);
            if (string.IsNullOrEmpty(parentDir))
            {
                throw new InvalidOperationException("無法解析備份檔案的父資料夾");
            }

            backupDirectory = ResolveExternalBackupDirectory(parentDir, create: true);
            backupFilePath = Path.Combine(backupDirectory, backupFileName);
        }
        else
        {
            backupDirectory = ResolveExternalBackupDirectory(destinationPath, create: true);
            backupFilePath = Path.Combine(backupDirectory, backupFileName);
        }

        IReadOnlyList<string> skippedFiles = await Task.Run(() =>
        {
            string serverRoot = Path.TrimEndingDirectorySeparator(serverDir);
            List<FileSystemEntry> filesToBackup;
            try
            {
                var entries = SafeFileSystem.EnumerateBoundedTree(
                    serverDir,
                    rejectReparse: true,
                    // 只略過根目錄下的 logs、crash-reports 與 backups；先比對名稱再解析父目錄
                    // .lock（含世界的 session.lock）由執行中伺服器持有，一律不備份
                    pruneDirectory: (fullPath, name) =>
                        (name.Equals(ServerDefaults.LogsDirectoryName, StringComparison.OrdinalIgnoreCase) ||
                         name.Equals(ServerDefaults.CrashReportsDirectoryName, StringComparison.OrdinalIgnoreCase) ||
                         name.Equals(ServerDefaults.BackupsDirectoryName, StringComparison.OrdinalIgnoreCase)) &&
                        Path.GetDirectoryName(fullPath.AsSpan()).Equals(serverRoot, StringComparison.OrdinalIgnoreCase));

                filesToBackup = [.. entries
                    .Where(static e => !e.IsDirectory &&
                        !e.FullPath.EndsWith(AtomicFileWriter.TempFileExtension, StringComparison.OrdinalIgnoreCase) &&
                        !e.FullPath.EndsWith(".lock", StringComparison.OrdinalIgnoreCase))];
            }
            catch (SafeFileSystemException ex) when (ex.IsLimitExceeded)
            {
                throw new InvalidOperationException(BackupLimitExceededMessage, ex);
            }

            long totalBytes = filesToBackup.Sum(static f => f.Length);
            // 以未壓縮大小作為上限檢查，避免寫到一半磁碟已滿
            if (ServerSetupHelpers.CheckFreeSpace(backupDirectory, totalBytes) is { } insufficientSpace)
            {
                throw new IOException(insufficientSpace);
            }

            var progressThrottle = new ProgressThrottle(ProgressReportInterval, _timeProvider);
            List<string> skipped = WriteBackupArchive(backupFilePath, serverRoot, filesToBackup, totalBytes, mode, comment, progress, progressThrottle, cancellationToken);
            if (skipped.Count > 0)
            {
                List<string> criticalSkipped = [.. skipped.Where(IsCriticalBackupRelativePath)];
                if (criticalSkipped.Count > 0)
                {
                    Logger.Warning(
                        "伺服器「{Server}」執行中備份略過 {Count} 個重要檔案：{Files}",
                        serverName,
                        criticalSkipped.Count,
                        string.Join(", ", criticalSkipped));
                }
            }

            return skipped;
        }, cancellationToken).ConfigureAwait(false);

        FileSystemMetadata fileInfo = SafeFileSystem.GetFileMetadata(backupFilePath);

        // 依備份保留政策自動清理最舊備份
        await PruneOldBackupsAsync(serverName, backupDirectory, cancellationToken).ConfigureAwait(false);

        var backup = new ServerBackupInfo(
            FileName: fileInfo.Name,
            FullPath: fileInfo.FullPath,
            SizeBytes: fileInfo.Length,
            CreatedAt: fileInfo.LastWriteTimeUtc);
        return new ServerBackupResult(backup, skippedFiles);
    }

    /// <summary>寫入備份封存；回傳執行中模式下因被鎖定而略過的相對路徑</summary>
    private static List<string> WriteBackupArchive(
        string backupFilePath,
        string serverRoot,
        List<FileSystemEntry> filesToBackup,
        long totalBytes,
        BackupMode mode,
        string? comment,
        IProgress<ServerBackupProgressReport>? progress,
        ProgressThrottle progressThrottle,
        CancellationToken cancellationToken)
    {
        long processedBytes = 0;
        var skipped = new List<string>();
        // 上限與列舉一致，伺服器目錄可完整備份
        SafeZipArchive.WriteArchive(
            backupFilePath,
            writer =>
            {
                if (!string.IsNullOrWhiteSpace(comment))
                {
                    writer.SetComment(comment);
                }

                foreach (var entry in filesToBackup)
                {
                    cancellationToken.ThrowIfCancellationRequested();

                    string filePath = entry.FullPath;
                    string relativePath = filePath[(serverRoot.Length + 1)..];
                    if (mode == BackupMode.Live)
                    {
                        if (writer.TryWriteLiveFileUnder(serverRoot, relativePath) is { } liveBytes)
                        {
                            processedBytes += liveBytes;
                        }
                        else
                        {
                            skipped.Add(relativePath);
                            processedBytes += entry.Length;
                        }
                    }
                    else
                    {
                        processedBytes += writer.WriteFileUnder(serverRoot, relativePath);
                    }

                    if (progress is null)
                    {
                        continue;
                    }

                    // 大量小檔案時節流進度回報，避免灌爆 UI 執行緒
                    int percent = ProgressMapping.Map(processedBytes, totalBytes, 0, 100);
                    if (progressThrottle.ShouldReport(percent))
                    {
                        progress.Report(new ServerBackupProgressReport(
                            PercentCompleted: percent,
                            CurrentFile: relativePath));
                    }
                }

                progress?.Report(new ServerBackupProgressReport(
                    PercentCompleted: 100,
                    CurrentFile: string.Empty));
            },
            maxTotalBytes: SafeFileSystem.DefaultMaxTotalBytes);
        return skipped;
    }

    public Task<bool> DeleteBackupAsync(
        string serverName,
        string backupFileName,
        string backupDirectory,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);
        ArgumentException.ThrowIfNullOrWhiteSpace(backupFileName);
        cancellationToken.ThrowIfCancellationRequested();

        if (string.IsNullOrWhiteSpace(backupDirectory))
        {
            return Task.FromResult(false);
        }

        // 只允許刪除屬於該伺服器的備份檔，名稱不得含路徑
        if (!string.Equals(Path.GetFileName(backupFileName), backupFileName, StringComparison.Ordinal)
            || !IsBackupFileFor(serverName, backupFileName))
        {
            Logger.Warning("拒絕刪除非該伺服器之備份檔: {Server}: {FileName}", serverName, backupFileName);
            return Task.FromResult(false);
        }

        return Task.Run(() => DeleteBackupCore(ResolveExternalBackupDirectory(backupDirectory, create: false), backupFileName), cancellationToken);
    }

    /// <summary>於已解析的備份資料夾刪除單一備份檔</summary>
    private static bool DeleteBackupCore(string resolvedBackupDirectory, string backupFileName)
    {
        string targetPath = Path.Combine(resolvedBackupDirectory, backupFileName);
        if (!SafeFileSystem.IsPathWithin(resolvedBackupDirectory, targetPath, strict: true) || !SafeFileSystem.FileExists(targetPath))
        {
            return false;
        }

        SafeFileSystem.DeleteFile(targetPath);
        return true;
    }

    /// <summary>判斷執行中備份略過的相對路徑是否屬於重要核心、函式庫或關鍵設定檔案</summary>
    private static bool IsCriticalBackupRelativePath(string relativePath)
    {
        string normalized = relativePath.Replace('\\', '/').TrimStart('/');
        if (normalized.StartsWith(ServerDefaults.LibrariesDirectoryName + "/", StringComparison.OrdinalIgnoreCase))
        {
            return true;
        }

        string fileName = Path.GetFileName(normalized);
        return ModHelpers.IsJarFileName(fileName)
            || string.Equals(fileName, ServerDefaults.EulaFileName, StringComparison.OrdinalIgnoreCase)
            || string.Equals(fileName, ServerDefaults.ServerPropertiesFileName, StringComparison.OrdinalIgnoreCase)
            || string.Equals(fileName, ServerDefaults.StartServerBatFileName, StringComparison.OrdinalIgnoreCase)
            || string.Equals(fileName, ServerDefaults.RunBatFileName, StringComparison.OrdinalIgnoreCase)
            || string.Equals(fileName, ServerDefaults.UserJvmArgsFileName, StringComparison.OrdinalIgnoreCase)
            || string.Equals(fileName, ServerDefaults.WinArgsFileName, StringComparison.OrdinalIgnoreCase);
    }

    private async Task PruneOldBackupsAsync(
        string serverName,
        string backupDirectory,
        CancellationToken cancellationToken)
    {
        var existing = await ListBackupsAsync(serverName, backupDirectory, cancellationToken).ConfigureAwait(false);
        int maxRetentionCount = Math.Max(ServerDefaults.MinBackupRetentionCount, _retentionCountProvider());
        if (existing.Count <= maxRetentionCount)
        {
            return;
        }

        // 清單皆來自同一資料夾且已比對伺服器名稱，只解析一次目錄
        await Task.Run(() =>
        {
            string resolvedDirectory = ResolveExternalBackupDirectory(backupDirectory, create: false);
            foreach (var backup in existing.Skip(maxRetentionCount))
            {
                cancellationToken.ThrowIfCancellationRequested();
                try
                {
                    DeleteBackupCore(resolvedDirectory, backup.FileName);
                }
                catch (Exception ex) when (ex is not OperationCanceledException)
                {
                    // 單筆清理失敗不影響已完成的備份
                    Logger.Warning(ex, "清理舊備份失敗: {FileName}", backup.FileName);
                }
            }
        }, cancellationToken).ConfigureAwait(false);
    }
}
