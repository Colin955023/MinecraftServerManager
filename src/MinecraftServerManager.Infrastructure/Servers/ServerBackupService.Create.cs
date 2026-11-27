using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Servers;

public sealed partial class ServerBackupService
{
    public async Task<ServerBackupInfo> CreateBackupAsync(
        string serverName,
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
            backupFilePath = Path.GetFullPath(destinationPath);
            backupFileName = Path.GetFileName(backupFilePath);
            string? parentDir = Path.GetDirectoryName(backupFilePath);
            if (string.IsNullOrEmpty(parentDir))
            {
                throw new InvalidOperationException("無法解析備份檔案的父資料夾");
            }

            backupDirectory = ResolveExternalBackupDirectory(parentDir);
        }
        else
        {
            backupDirectory = ResolveExternalBackupDirectory(destinationPath);
            backupFilePath = Path.Combine(backupDirectory, backupFileName);
        }

        await Task.Run(() =>
        {
            List<FileSystemEntry> filesToBackup;
            try
            {
                var entries = SafeFileSystem.EnumerateBoundedTree(
                    serverDir,
                    rejectReparse: true,
                    // 只略過根目錄下的 logs、crash-reports 與 backups
                    pruneDirectory: (fullPath, name) =>
                        string.Equals(Path.GetDirectoryName(fullPath), serverDir, StringComparison.OrdinalIgnoreCase) &&
                        (name.Equals(ServerDefaults.LogsDirectoryName, StringComparison.OrdinalIgnoreCase) ||
                         name.Equals(ServerDefaults.CrashReportsDirectoryName, StringComparison.OrdinalIgnoreCase) ||
                         name.Equals(ServerDefaults.BackupsDirectoryName, StringComparison.OrdinalIgnoreCase)));

                filesToBackup = [.. entries
                    .Where(static e => !e.IsDirectory &&
                        !e.FullPath.EndsWith(AtomicFileWriter.TempFileExtension, StringComparison.OrdinalIgnoreCase) &&
                        !e.FullPath.EndsWith(".lock", StringComparison.OrdinalIgnoreCase))];
            }
            catch (SafeFileSystemException ex) when (ex.IsLimitExceeded)
            {
                throw new InvalidOperationException($"伺服器檔案數量或大小超過安全備份上限（安全上限：{SafeFileSystem.DefaultMaxEntries} 個項目或 128 GB）。請清理地圖快取或暫存檔案後重試。", ex);
            }

            long totalBytes = filesToBackup.Sum(static f => f.Length);
            long processedBytes = 0;
            var progressThrottle = new ProgressThrottle(ProgressReportInterval, _timeProvider);

            SafeZipArchive.WriteArchive(backupFilePath, writer =>
            {
                if (!string.IsNullOrWhiteSpace(comment))
                {
                    writer.SetComment(comment);
                }

                foreach (var entry in filesToBackup)
                {
                    cancellationToken.ThrowIfCancellationRequested();

                    string filePath = entry.FullPath;
                    string relativePath = Path.GetRelativePath(serverDir, filePath);
                    long writtenBytes = writer.WriteFile(relativePath, filePath);
                    processedBytes += writtenBytes;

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
                            CurrentFile: relativePath,
                            ProcessedBytes: processedBytes,
                            TotalBytes: totalBytes));
                    }
                }

                progress?.Report(new ServerBackupProgressReport(
                    PercentCompleted: 100,
                    CurrentFile: string.Empty,
                    ProcessedBytes: totalBytes,
                    TotalBytes: totalBytes));
            });
        }, cancellationToken).ConfigureAwait(false);

        FileSystemMetadata fileInfo = SafeFileSystem.GetFileMetadata(backupFilePath);

        // 依備份保留政策自動清理最舊備份
        await PruneOldBackupsAsync(serverName, backupDirectory, cancellationToken).ConfigureAwait(false);

        return new ServerBackupInfo(
            FileName: fileInfo.Name,
            FullPath: fileInfo.FullPath,
            SizeBytes: fileInfo.Length,
            CreatedAt: fileInfo.LastWriteTimeUtc);
    }

    public Task<bool> DeleteBackupAsync(
        string serverName,
        string backupFileName,
        string? backupDirectory = null,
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

        return Task.Run(() =>
        {
            string backupsDir = ResolveExternalBackupDirectory(backupDirectory);
            string targetPath = Path.Combine(backupsDir, backupFileName);
            if (!SafeFileSystem.IsPathWithin(backupsDir, targetPath, strict: true) || !SafeFileSystem.FileExists(targetPath))
            {
                return false;
            }

            SafeFileSystem.DeleteFile(targetPath);
            return true;
        }, cancellationToken);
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

        foreach (var backup in existing.Skip(maxRetentionCount))
        {
            try
            {
                await DeleteBackupAsync(serverName, backup.FileName, backupDirectory, cancellationToken).ConfigureAwait(false);
            }
            catch (Exception ex) when (ex is not OperationCanceledException)
            {
                // 單筆清理失敗不影響已完成的備份
                Logger.Warning(ex, "清理舊備份失敗: {FileName}", backup.FileName);
            }
        }
    }
}
