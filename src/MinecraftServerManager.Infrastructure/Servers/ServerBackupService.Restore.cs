using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Servers;

public sealed partial class ServerBackupService
{
    public async Task<bool> RestoreBackupAsync(
        string serverName,
        string backupFileName,
        string backupDirectory,
        IProgress<ServerBackupProgressReport>? progress = null,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);
        ArgumentException.ThrowIfNullOrWhiteSpace(backupFileName);
        cancellationToken.ThrowIfCancellationRequested();

        if (string.IsNullOrWhiteSpace(backupDirectory))
        {
            throw new InvalidOperationException("未指定備份資料夾路徑。備份必須位於伺服器目錄以外之外部資料夾。");
        }

        if (!string.Equals(Path.GetFileName(backupFileName), backupFileName, StringComparison.Ordinal)
            || !IsBackupFileFor(serverName, backupFileName))
        {
            Logger.Warning("拒絕還原非該伺服器之備份檔: {Server}: {FileName}", serverName, backupFileName);
            return false;
        }

        string backupsDir = ResolveExternalBackupDirectory(backupDirectory, create: false);
        string backupFilePath = Path.Combine(backupsDir, Path.GetFileName(backupFileName));

        if (!SafeFileSystem.FileExists(backupFilePath))
        {
            return false;
        }

        using var gate = await _serverGates.AcquireAsync(serverName, cancellationToken).ConfigureAwait(false);

        // 伺服器資料夾被刪除時仍可還原：確認備份檔存在並取得伺服器鎖後才於根目錄內重建；還原失敗時移除這個新建的空資料夾
        bool serverDirExisted = SafeFileSystem.DirectoryExists(Path.Combine(_resolvedServersRoot, serverName));
        string serverDir = GetServerDirectory(serverName, create: true);

        string stagingDir = Path.Combine(_resolvedServersRoot, $"{ServerDefaults.InternalPrefix}restore-staging-{Guid.NewGuid():N}");
        string rollbackDir = Path.Combine(_resolvedServersRoot, $"{ServerDefaults.InternalPrefix}restore-rollback-{Guid.NewGuid():N}");
        string preservedLogsDir = Path.Combine(_resolvedServersRoot, $"{ServerDefaults.InternalPrefix}restore-preserved-logs-{Guid.NewGuid():N}");
        bool hasPreservedLogs = false;
        bool snapshotCompleted = false;

        progress?.Report(new ServerBackupProgressReport(5, "正在暫存現場診斷記錄檔..."));

        return await Task.Run(() =>
        {
            try
            {
                // 階段零：暫存 logs 與 crash-reports
                if (SafeFileSystem.DirectoryExists(serverDir))
                {
                    SafeFileSystem.RemoveReadOnlyAttributesRecursive(serverDir);
                    PreserveLiveDiagnostics(serverDir, preservedLogsDir, cancellationToken);
                    hasPreservedLogs = SafeFileSystem.DirectoryExists(preservedLogsDir) && !SafeFileSystem.IsDirectoryEmpty(preservedLogsDir);
                }

                // 階段一：在暫存 staging 目錄解壓縮並驗證完整性
                SafeFileSystem.CreateDirectory(stagingDir);
                progress?.Report(new ServerBackupProgressReport(10, "正在解壓縮備份檔案..."));
                var extractThrottle = new ProgressThrottle(ProgressReportInterval, _timeProvider);
                SafeZipArchive.Extract(backupFilePath, stagingDir, (extracted, total) =>
                {
                    if (progress is null)
                    {
                        return;
                    }

                    int pct = ProgressMapping.Map(extracted, total, 10, 60, unknown: 35);
                    if (extractThrottle.ShouldReport(pct))
                    {
                        progress.Report(new ServerBackupProgressReport(pct, $"正在解壓縮檔案 ({pct}%)..."));
                    }
                }, cancellationToken);
                SafeFileSystem.RemoveReadOnlyAttributesRecursive(stagingDir);

                // 階段二：建立既有伺服器檔案之 rollback 快照
                progress?.Report(new ServerBackupProgressReport(65, "正在建立伺服器現況快照..."));
                SafeFileSystem.CreateDirectory(rollbackDir);
                string legacyBackupsDir = Path.Combine(serverDir, ServerDefaults.BackupsDirectoryName);
                SafeFileSystem.MoveChildren(
                    serverDir,
                    rollbackDir,
                    // 保留歷史 backups 目錄不移動
                    skip: entry => string.Equals(entry.FullPath, legacyBackupsDir, StringComparison.OrdinalIgnoreCase),
                    beforeMove: (entry, _) => SafeFileSystem.ClearReadOnlyAttribute(entry.FullPath));
                snapshotCompleted = true;

                // 階段三：將 staging 中的還原內容搬移至伺服器目錄
                progress?.Report(new ServerBackupProgressReport(80, "正在還原備份檔案至伺服器目錄..."));

                string stagedBackupsDir = Path.Combine(stagingDir, ServerDefaults.BackupsDirectoryName);
                SafeFileSystem.MoveChildren(
                    stagingDir,
                    serverDir,
                    // 備份檔內若含舊版 backups/ 目錄，一律略過以保留伺服器現有歷史備份目錄
                    skip: entry =>
                    {
                        if (!string.Equals(entry.FullPath, stagedBackupsDir, StringComparison.OrdinalIgnoreCase))
                        {
                            return false;
                        }

                        Logger.Information("備份還原略過壓縮檔內的 {BackupsDir} 目錄，保留伺服器現有歷史備份", ServerDefaults.BackupsDirectoryName);
                        return true;
                    },
                    beforeMove: (entry, _) => SafeFileSystem.ClearReadOnlyAttribute(entry.FullPath));

                // 階段四：將現場保留之診斷記錄檔安全合併移回伺服器目錄
                if (hasPreservedLogs)
                {
                    progress?.Report(new ServerBackupProgressReport(92, "正在合併保留之診斷記錄檔..."));
                    RestorePreservedDiagnostics(preservedLogsDir, serverDir);
                }

                // 還原成功後清理 rollback 快照與 staging 暫存目錄
                progress?.Report(new ServerBackupProgressReport(96, "正在清理暫存快照環境..."));
                SafeFileSystem.DeleteWithin(_resolvedServersRoot, rollbackDir);
                SafeFileSystem.DeleteWithin(_resolvedServersRoot, stagingDir);
                SafeFileSystem.DeleteWithin(_resolvedServersRoot, preservedLogsDir);

                progress?.Report(new ServerBackupProgressReport(100, "備份還原完成！"));
                return true;
            }
            catch (Exception ex)
            {
                Logger.Error(ex, "還原備份失敗，執行交易復原");
                // 發生例外時自動執行交易復原
                bool rollbackSucceeded = false;
                try
                {
                    if (SafeFileSystem.DirectoryExists(rollbackDir))
                    {
                        if (snapshotCompleted)
                        {
                            // 快照完成後先清除已搬入的還原內容，避免新舊檔案混雜；單項失敗不阻擋搬回快照
                            RemoveRestoredLeftovers(serverDir);
                        }

                        SafeFileSystem.MoveChildren(
                            rollbackDir,
                            serverDir,
                            beforeMove: (_, targetLive) =>
                            {
                                SafeFileSystem.RetryOnTransientIo(
                                    () =>
                                    {
                                        if (SafeFileSystem.FileExists(targetLive))
                                        {
                                            SafeFileSystem.ClearReadOnlyAttribute(targetLive);
                                            SafeFileSystem.DeleteFile(targetLive);
                                        }
                                        else if (SafeFileSystem.DirectoryExists(targetLive))
                                        {
                                            SafeFileSystem.ClearReadOnlyAttribute(targetLive);
                                            SafeFileSystem.DeleteDirectory(targetLive, recursive: true);
                                        }
                                    },
                                    targetLive,
                                    maxAttempts: 3,
                                    baseDelay: TimeSpan.FromMilliseconds(100),
                                    shouldRetry: static (ioEx, _) => ioEx is IOException or UnauthorizedAccessException);
                            });
                    }

                    rollbackSucceeded = true;
                }
                catch (Exception rbEx) when (rbEx is not OperationCanceledException)
                {
                    Logger.Error(rbEx, "還原失敗後嘗試復原現場檔案時發生錯誤，保留快照目錄供人工復原: {RollbackDir}", rollbackDir);
                }
                finally
                {
                    // 復原未完成時快照內仍有原始檔案，不可刪除
                    if (rollbackSucceeded)
                    {
                        SafeFileSystem.DeleteWithin(_resolvedServersRoot, rollbackDir);
                        if (!serverDirExisted && SafeFileSystem.DirectoryExists(serverDir) && SafeFileSystem.IsDirectoryEmpty(serverDir))
                        {
                            SafeFileSystem.DeleteWithin(_resolvedServersRoot, serverDir);
                        }
                    }

                    SafeFileSystem.DeleteWithin(_resolvedServersRoot, stagingDir);
                    SafeFileSystem.DeleteWithin(_resolvedServersRoot, preservedLogsDir);
                }

                if (ex is OperationCanceledException)
                {
                    throw;
                }

                return false;
            }
        }, cancellationToken).ConfigureAwait(false);
    }

    /// <summary>逐項刪除伺服器目錄內已搬入的還原內容（保留 backups），失敗項目重試後記錄警告</summary>
    private static void RemoveRestoredLeftovers(string serverDir)
    {
        string keptBackupsDir = Path.Combine(serverDir, ServerDefaults.BackupsDirectoryName);
        foreach (var leftover in SafeFileSystem.ListBoundedDirectory(serverDir, rejectReparse: false))
        {
            if (string.Equals(leftover.FullPath, keptBackupsDir, StringComparison.OrdinalIgnoreCase))
            {
                continue;
            }

            try
            {
                SafeFileSystem.RetryOnTransientIo(
                    () =>
                    {
                        if (leftover.IsDirectory)
                        {
                            SafeFileSystem.DeleteDirectory(leftover.FullPath, recursive: true);
                        }
                        else
                        {
                            SafeFileSystem.DeleteFile(leftover.FullPath);
                        }
                    },
                    leftover.FullPath,
                    CleanupRetryCount,
                    CleanupRetryDelay,
                    static (ex, _) => ex is IOException or UnauthorizedAccessException);
            }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
            {
                Logger.Warning(ex, "交易復原時無法清除還原殘留: {Path}", leftover.FullPath);
            }
        }
    }

    private static void PreserveLiveDiagnostics(string serverDir, string destinationDir, CancellationToken cancellationToken = default)
    {
        string liveLogs = Path.Combine(serverDir, ServerDefaults.LogsDirectoryName);
        string liveCrash = Path.Combine(serverDir, ServerDefaults.CrashReportsDirectoryName);

        if (SafeFileSystem.DirectoryExists(liveLogs))
        {
            SafeFileSystem.CopyDirectoryTreeSafe(liveLogs, Path.Combine(destinationDir, ServerDefaults.LogsDirectoryName), cancellationToken);
        }
        if (SafeFileSystem.DirectoryExists(liveCrash))
        {
            SafeFileSystem.CopyDirectoryTreeSafe(liveCrash, Path.Combine(destinationDir, ServerDefaults.CrashReportsDirectoryName), cancellationToken);
        }
    }

    private void RestorePreservedDiagnostics(string sourceDir, string serverDir)
    {
        MergeMissingFiles(Path.Combine(sourceDir, ServerDefaults.CrashReportsDirectoryName), Path.Combine(serverDir, ServerDefaults.CrashReportsDirectoryName));
        MergeMissingFiles(Path.Combine(sourceDir, ServerDefaults.LogsDirectoryName), Path.Combine(serverDir, ServerDefaults.LogsDirectoryName), (file, targetFile) =>
        {
            // 還原出的 latest.log 已存在時，現場記錄另存為 pre-restore；該名稱已被占用則加時間戳記
            if (!string.Equals(Path.GetFileName(file), ServerDefaults.LatestLogFileName, StringComparison.OrdinalIgnoreCase))
            {
                return;
            }

            string targetDir = Path.GetDirectoryName(targetFile)!;
            string preRestoreFile = Path.Combine(targetDir, "latest.log.pre-restore");
            if (SafeFileSystem.FileExists(preRestoreFile))
            {
                string stamp = FormatLocalTimestamp();
                preRestoreFile = Path.Combine(targetDir, $"latest.log.pre-restore-{stamp}");
            }

            if (!SafeFileSystem.FileExists(preRestoreFile))
            {
                SafeFileSystem.CopyFile(file, preRestoreFile);
            }
        });
    }

    /// <summary>遞迴把來源資料夾中目標沒有的檔案複製過去；同名檔交由 onExisting（來源檔、目標檔）處理</summary>
    private static void MergeMissingFiles(string sourceDir, string targetDir, Action<string, string>? onExisting = null)
    {
        if (!SafeFileSystem.DirectoryExists(sourceDir))
        {
            return;
        }

        SafeFileSystem.CreateDirectory(targetDir);
        foreach (var entry in SafeFileSystem.EnumerateBoundedTree(sourceDir))
        {
            string targetPath = Path.Combine(targetDir, Path.GetRelativePath(sourceDir, entry.FullPath));
            if (entry.IsDirectory)
            {
                SafeFileSystem.CreateDirectory(targetPath);
            }
            else if (!SafeFileSystem.FileExists(targetPath))
            {
                SafeFileSystem.CreateDirectory(Path.GetDirectoryName(targetPath)!);
                SafeFileSystem.CopyFile(entry.FullPath, targetPath);
            }
            else
            {
                onExisting?.Invoke(entry.FullPath, targetPath);
            }
        }
    }
}
