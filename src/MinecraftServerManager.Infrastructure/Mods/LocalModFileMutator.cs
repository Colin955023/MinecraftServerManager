using System.Buffers;
using System.Diagnostics.CodeAnalysis;
using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Mods;

/// <summary>本機模組檔案異動：啟用、停用、批次刪除與匯入</summary>
public static class LocalModFileMutator
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(LocalModFileMutator));

    public static async Task<LocalModMutationResult> SetModStateAsync(
        string modsDirectory,
        string modId,
        bool enable,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(modsDirectory);
        ArgumentException.ThrowIfNullOrWhiteSpace(modId);
        cancellationToken.ThrowIfCancellationRequested();

        string action = enable ? "啟用" : "停用";
        string stableModsDir = SafeFileSystem.ResolveStableDirectory(modsDirectory, create: true);
        if (!TryResolveModFilePaths(stableModsDir, modId, out string? enabledFile, out string? disabledFile))
        {
            return LocalModMutationResult.Failure($"{action}失敗", $"模組名稱或路徑無效：{modId}");
        }

        string cleanModId = ModHelpers.ModFilenameStem(Path.GetFileName(enabledFile));
        string srcFile = enable ? disabledFile : enabledFile;
        string dstFile = enable ? enabledFile : disabledFile;

        if (SafeFileSystem.FileExists(dstFile) && !SafeFileSystem.FileExists(srcFile))
        {
            return LocalModMutationResult.Success($"模組已處於{action}狀態");
        }

        if (SafeFileSystem.FileExists(dstFile) && SafeFileSystem.FileExists(srcFile))
        {
            if (SafeFileSystem.GetFileLength(srcFile) == SafeFileSystem.GetFileLength(dstFile)
                && await HasSameContentAsync(srcFile, dstFile, cancellationToken).ConfigureAwait(false))
            {
                return SafeFileSystem.DeleteWithin(stableModsDir, srcFile)
                    ? LocalModMutationResult.Success($"模組已處於{action}狀態並已清理重複檔案")
                    : LocalModMutationResult.Failure($"{action}失敗", $"無法清理重複的模組檔案：{Path.GetFileName(srcFile)}");
            }

            string bakFile = Path.Combine(stableModsDir, $"{cleanModId}.conflict.bak");
            if (SafeFileSystem.FileExists(bakFile))
            {
                bakFile = Path.Combine(stableModsDir, $"{cleanModId}.conflict.{DateTimeOffset.UtcNow.ToUnixTimeSeconds()}.bak");
            }

            return SafeFileSystem.MoveWithin(stableModsDir, srcFile, bakFile)
                ? LocalModMutationResult.Success($"偵測到衝突檔案，已改名保留備份：{Path.GetFileName(bakFile)}")
                : LocalModMutationResult.Failure($"{action}失敗", $"無法改名衝突的模組檔案：{Path.GetFileName(srcFile)}");
        }

        if (SafeFileSystem.FileExists(srcFile))
        {
            return SafeFileSystem.MoveWithin(stableModsDir, srcFile, dstFile)
                ? LocalModMutationResult.Success($"已成功{action}模組：{Path.GetFileName(dstFile)}")
                : LocalModMutationResult.Failure($"{action}失敗", $"無法移動模組檔案（可能被其他程式占用）：{Path.GetFileName(srcFile)}");
        }

        return LocalModMutationResult.Failure($"{action}失敗", $"找不到模組檔案：{Path.GetFileName(srcFile)}");
    }

    public static Task<LocalModMutationResult> DeleteModsAsync(
        string modsDirectory,
        IReadOnlyList<string> modIds,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(modsDirectory);
        cancellationToken.ThrowIfCancellationRequested();

        if (modIds is null || modIds.Count == 0)
        {
            return Task.FromResult(LocalModMutationResult.Failure("刪除失敗", "沒有可刪除的模組清單"));
        }

        return Task.Run(() =>
        {
            string stableModsDir = SafeFileSystem.ResolveStableDirectory(modsDirectory, create: true);
            // 目錄只列舉一次，供所有識別碼比對
            var modStems = ListModStems(stableModsDir);
            int deletedCount = 0;
            int missingCount = 0;
            int failedCount = 0;

            foreach (string modId in modIds)
            {
                cancellationToken.ThrowIfCancellationRequested();
                if (!TryResolveModFilePaths(stableModsDir, modId, out string? enabledPath, out string? disabledPath, modStems))
                {
                    missingCount++;
                    continue;
                }

                var (found, allSucceeded) = ModFileVariants.DeleteVariants(stableModsDir, enabledPath, disabledPath);
                if (!found)
                {
                    missingCount++;
                }
                else if (!allSucceeded)
                {
                    failedCount++;
                }
                else
                {
                    deletedCount++;
                }
            }

            if (deletedCount > 0 && missingCount == 0 && failedCount == 0)
            {
                return LocalModMutationResult.Success($"已成功刪除 {deletedCount} 個模組檔案", affectedCount: deletedCount);
            }

            if (deletedCount > 0)
            {
                string detail = failedCount > 0
                    ? $"已刪除 {deletedCount} 個模組，但有 {missingCount} 個未找到、{failedCount} 個無法刪除"
                    : $"已刪除 {deletedCount} 個模組，但有 {missingCount} 個未找到";
                return new LocalModMutationResult(ModOperationStatus.Partial, "部分刪除成功", detail, deletedCount);
            }

            return failedCount > 0
                ? LocalModMutationResult.Failure("刪除失敗", $"有 {failedCount} 個模組檔案無法刪除（可能被其他程式占用）")
                : LocalModMutationResult.Failure("刪除失敗", "找不到任何可刪除的模組檔案");
        }, cancellationToken);
    }

    public static Task<LocalModMutationResult> ImportLocalModAsync(
        string modsDirectory,
        string sourceFilePath,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(modsDirectory);
        ArgumentException.ThrowIfNullOrWhiteSpace(sourceFilePath);
        cancellationToken.ThrowIfCancellationRequested();

        return Task.Run(() =>
        {
            if (!SafeFileSystem.FileExists(sourceFilePath))
            {
                return LocalModMutationResult.Failure("匯入失敗", $"來源檔案不存在：{sourceFilePath}");
            }

            string fileName = Path.GetFileName(sourceFilePath);
            if (!ModHelpers.IsJarFileName(fileName))
            {
                return LocalModMutationResult.Failure("匯入失敗", "僅支援 .jar 格式模組檔案");
            }

            string stableModsDir = SafeFileSystem.ResolveStableDirectory(modsDirectory, create: true);
            string targetPath = Path.Combine(stableModsDir, fileName);
            if (!SafeFileSystem.IsPathWithin(stableModsDir, targetPath, strict: false))
            {
                return LocalModMutationResult.Failure("匯入失敗", "目標路徑超出模組資料夾邊界");
            }

            if (string.Equals(Path.GetFullPath(sourceFilePath), targetPath, StringComparison.OrdinalIgnoreCase))
            {
                return LocalModMutationResult.Success($"模組「{fileName}」已位於模組資料夾");
            }

            // 先複製至同目錄暫存檔再原子替換，避免中斷時留下不完整的 jar
            string tempPath = AtomicFileWriter.CreateTempSiblingPath(targetPath);
            try
            {
                SafeFileSystem.CopyFile(sourceFilePath, tempPath, overwrite: true);
                if (!AtomicFileWriter.ReplaceFile(tempPath, targetPath))
                {
                    return LocalModMutationResult.Failure("匯入失敗", $"無法寫入模組檔案（可能被其他程式占用）：{fileName}");
                }
            }
            finally
            {
                if (SafeFileSystem.FileExists(tempPath))
                {
                    SafeFileSystem.DeleteWithin(stableModsDir, tempPath);
                }
            }

            return LocalModMutationResult.Success($"模組「{fileName}」已成功匯入");
        }, cancellationToken);
    }

    /// <summary>列出模組目錄中所有模組檔的檔名主幹（不拒絕 reparse point，僅讀取名稱）</summary>
    private static List<string> ListModStems(string stableModsDir)
    {
        var stems = new List<string>();
        foreach (FileSystemEntry entry in SafeFileSystem.ListBoundedDirectory(stableModsDir, rejectReparse: false))
        {
            ReadOnlySpan<char> fileName = Path.GetFileName(entry.FullPath.AsSpan());
            if (!entry.IsDirectory && ModHelpers.IsModFileName(fileName))
            {
                stems.Add(ModHelpers.ModFilenameStem(fileName).ToString());
            }
        }

        return stems;
    }

    private static bool TryResolveModFilePaths(
        string stableModsDir,
        string modId,
        [NotNullWhen(true)] out string? enabledPath,
        [NotNullWhen(true)] out string? disabledPath,
        IReadOnlyList<string>? modStems = null)
    {
        enabledPath = disabledPath = null;
        ReadOnlySpan<char> raw = modId.AsSpan().Trim();
        int hashIdx = raw.IndexOf('#');
        if (hashIdx >= 0)
        {
            raw = raw[..hashIdx];
        }

        ReadOnlySpan<char> cleanSpan = ModHelpers.ModFilenameStem(Path.GetFileName(raw.Trim("'\" \r\n\t")));
        string cleanModId = cleanSpan.ToString();

        if (!ModFileVariants.TryGetPaths(stableModsDir, cleanModId, out string? resolvedEnabled, out string? resolvedDisabled, requireModExtension: false))
        {
            Logger.Warning("拒絕無效或超出目錄邊界的模組識別碼: {ModId}", modId);
            return false;
        }

        if (SafeFileSystem.FileExists(resolvedEnabled) || SafeFileSystem.FileExists(resolvedDisabled))
        {
            enabledPath = resolvedEnabled;
            disabledPath = resolvedDisabled;
            return true;
        }

        // 完全相符優先；前綴相符須唯一，避免 sodium 誤中 sodium-extra
        string? exact = null;
        var prefixed = new List<string>();
        foreach (string stem in modStems ?? ListModStems(stableModsDir))
        {
            if (stem.Equals(cleanModId, StringComparison.OrdinalIgnoreCase))
            {
                exact = stem;
                break;
            }

            if (stem.Length > cleanModId.Length
                && stem.StartsWith(cleanModId, StringComparison.OrdinalIgnoreCase)
                && stem[cleanModId.Length] is '-' or '_')
            {
                prefixed.Add(stem);
            }
        }

        string? matchedStem = exact ?? (prefixed.Distinct(StringComparer.OrdinalIgnoreCase).Count() == 1 ? prefixed[0] : null);
        if (matchedStem is not null && ModFileVariants.TryGetPaths(stableModsDir, matchedStem, out string? mEnabled, out string? mDisabled, requireModExtension: false))
        {
            enabledPath = mEnabled;
            disabledPath = mDisabled;
            return true;
        }

        if (prefixed.Count > 1)
        {
            Logger.Warning("模組識別碼對應到多個檔案，略過以免誤動: {ModId}", cleanModId);
        }

        enabledPath = resolvedEnabled;
        disabledPath = resolvedDisabled;
        return true;
    }

    /// <summary>逐塊比對內容（呼叫端已確認長度相同）；讀取失敗視為不同</summary>
    private static async Task<bool> HasSameContentAsync(string firstFile, string secondFile, CancellationToken cancellationToken)
    {
        const int ChunkSize = 1024 * 1024;
        byte[] firstBuffer = ArrayPool<byte>.Shared.Rent(ChunkSize);
        byte[] secondBuffer = ArrayPool<byte>.Shared.Rent(ChunkSize);
        try
        {
            // 以 1 MB 區塊直接讀取，停用 FileStream 內部緩衝
            using var first = SafeFileSystem.OpenRead(firstFile, FileShare.Read, FileOptions.SequentialScan | FileOptions.Asynchronous, bufferSize: 0);
            using var second = SafeFileSystem.OpenRead(secondFile, FileShare.Read, FileOptions.SequentialScan | FileOptions.Asynchronous, bufferSize: 0);
            while (true)
            {
                int firstRead = await first.ReadAtLeastAsync(firstBuffer.AsMemory(0, ChunkSize), ChunkSize, throwOnEndOfStream: false, cancellationToken).ConfigureAwait(false);
                int secondRead = await second.ReadAtLeastAsync(secondBuffer.AsMemory(0, ChunkSize), ChunkSize, throwOnEndOfStream: false, cancellationToken).ConfigureAwait(false);
                if (!firstBuffer.AsSpan(0, firstRead).SequenceEqual(secondBuffer.AsSpan(0, secondRead)))
                {
                    return false;
                }

                if (firstRead < ChunkSize)
                {
                    return true;
                }
            }
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            Logger.Warning(ex, "比對模組檔案內容失敗: {FilePath}", firstFile);
            return false;
        }
        finally
        {
            ArrayPool<byte>.Shared.Return(firstBuffer);
            ArrayPool<byte>.Shared.Return(secondBuffer);
        }
    }
}
