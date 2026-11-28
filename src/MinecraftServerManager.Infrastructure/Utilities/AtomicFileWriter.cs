using System.Buffers;
using Microsoft.Win32.SafeHandles;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Logging;

namespace MinecraftServerManager.Infrastructure.Utilities;

/// <summary>原子寫入：先寫同目錄暫存檔，再一次替換目標</summary>
public static class AtomicFileWriter
{
    public const string TempFileExtension = ".tmp";

    /// <summary>產生同目錄的暫存檔路徑</summary>
    public static string CreateTempSiblingPath(string targetPath) =>
        $"{targetPath}.{Guid.NewGuid():N}{TempFileExtension}";

    private const int StripeCount = 128;
    // 5 次嘗試（4 次指數退避重試：50 / 100 / 200 / 400 ms，共 750 ms），耐受防毒軟體即時掃描短暫鎖檔
    private const int CommitMaxAttempts = 5;
    private const int CompareChunkSize = 8192;
    private static readonly TimeSpan CommitRetryDelay = TimeSpan.FromMilliseconds(50);
    private static readonly SemaphoreSlim[] StripeGates = [.. Enumerable.Range(0, StripeCount).Select(static _ => new SemaphoreSlim(1, 1))];

    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(AtomicFileWriter));

    private static SemaphoreSlim GetGateForPath(string path)
    {
        uint hash = (uint)StringComparer.OrdinalIgnoreCase.GetHashCode(path);
        return StripeGates[hash % StripeCount];
    }

    /// <summary>原子寫入位元組；<paramref name="durable"/> 為 true 時提交前強制寫入磁碟，可重建的快取傳 false</summary>
    public static bool WriteBytes(string filePath, ReadOnlySpan<byte> content, bool durable, bool skipIfUnchanged = false)
    {
        if (TryResolveTarget(filePath) is not { } target)
        {
            return false;
        }

        var gate = GetGateForPath(target);
        gate.Wait();
        string? temporary = null;
        bool committed = false;
        try
        {
            if (skipIfUnchanged && IsUnchanged(target, content))
            {
                return true;
            }

            temporary = CreateTempSiblingPath(target);
            using (SafeFileHandle handle = File.OpenHandle(temporary, FileMode.CreateNew, FileAccess.Write, FileShare.None, FileOptions.None, content.Length))
            {
                RandomAccess.Write(handle, content, fileOffset: 0);
                if (durable)
                {
                    RandomAccess.FlushToDisk(handle);
                }
            }

            CommitReplace(temporary, target);
            committed = true;
            return true;
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            Logger.Warning(ex, "原子寫入失敗: {Path}", target);
            return false;
        }
        finally
        {
            if (!committed)
            {
                SafeFileSystem.TryDeleteFile(temporary);
            }

            gate.Release();
        }
    }

    public static bool WriteText(string filePath, string content, bool durable, bool skipIfUnchanged = false) => WriteBytes(filePath, System.Text.Encoding.UTF8.GetBytes(content), durable, skipIfUnchanged);

    public static bool WriteJson<T>(string filePath, T? value, bool durable, bool indented = true, bool skipIfUnchanged = false)
    {
        byte[]? payload = JsonCodec.SerializeToUtf8Bytes(value, indented);
        return payload is not null && WriteBytes(filePath, payload, durable, skipIfUnchanged);
    }

    /// <summary>寫入失敗時擲出 <see cref="IOException"/></summary>
    public static void WriteTextOrThrow(string filePath, string content)
    {
        if (!WriteText(filePath, content, durable: true))
        {
            throw new IOException($"無法寫入檔案：{filePath}");
        }
    }

    /// <summary>寫入失敗時擲出 <see cref="IOException"/></summary>
    public static void WriteJsonOrThrow<T>(string filePath, T? value, bool indented = true)
    {
        if (!WriteJson(filePath, value, durable: true, indented))
        {
            throw new IOException($"無法寫入檔案：{filePath}");
        }
    }

    public static bool ReplaceFile(string sourcePath, string targetPath)
    {
        try
        {
            string source = SafeFileSystem.ResolveStablePath(sourcePath);
            string target = SafeFileSystem.ResolveStablePath(targetPath, createParent: true);
            if (!File.Exists(source))
            {
                return false;
            }

            var gate = GetGateForPath(target);
            gate.Wait();
            try
            {
                CommitReplace(source, target);
            }
            finally
            {
                gate.Release();
            }

            return true;
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            Logger.Warning(ex, "原子替換失敗: {SourcePath} -> {TargetPath}", sourcePath, targetPath);
            return false;
        }
    }

    private static string? TryResolveTarget(string filePath)
    {
        try
        {
            return SafeFileSystem.ResolveStablePath(filePath, createParent: true);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            Logger.Warning(ex, "原子寫入目標路徑無效或不安全: {Path}", filePath);
            return null;
        }
    }

    /// <summary>先比長度再以 8 KB 緩衝分塊串流比對；長度或首塊不符即提早結束，免配置整份檔案記憶體</summary>
    private static bool IsUnchanged(string target, ReadOnlySpan<byte> content)
    {
        if (!File.Exists(target))
        {
            return false;
        }

        try
        {
            using FileStream stream = SafeFileSystem.OpenRead(target, FileShare.Read, FileOptions.SequentialScan, bufferSize: 0);
            if (stream.Length != content.Length)
            {
                return false;
            }

            if (content.IsEmpty)
            {
                return true;
            }

            byte[] buffer = ArrayPool<byte>.Shared.Rent(CompareChunkSize);
            try
            {
                int offset = 0;
                while (offset < content.Length)
                {
                    int toRead = Math.Min(CompareChunkSize, content.Length - offset);
                    int read = stream.ReadAtLeast(buffer.AsSpan(0, toRead), toRead, throwOnEndOfStream: false);
                    if (read != toRead || !buffer.AsSpan(0, read).SequenceEqual(content.Slice(offset, read)))
                    {
                        return false;
                    }

                    offset += read;
                }

                // 確認檔案於比對期間未增長
                return stream.Read(buffer.AsSpan(0, 1)) == 0;
            }
            finally
            {
                ArrayPool<byte>.Shared.Return(buffer);
            }
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or SafeFileSystemException)
        {
            Logger.Warning(ex, "比對既有檔案內容失敗，改為直接重寫: {Path}", target);
            return false;
        }
    }

    /// <summary>以單一覆寫搬移提交；目標唯讀時先清除，短暫鎖檔時以指數退避重試</summary>
    private static void CommitReplace(string source, string target)
    {
        SafeFileSystem.ClearReadOnlyAttribute(target);

        // ERROR_SHARING_VIOLATION (32)、ERROR_LOCK_VIOLATION (33) 或防毒短暫拒絕存取
        SafeFileSystem.RetryOnTransientIo(
            () => File.Move(source, target, overwrite: true),
            target,
            CommitMaxAttempts,
            CommitRetryDelay,
            static (ex, _) => (ex is IOException io && SafeFileSystem.IsTransientFileLock(io)) || ex is UnauthorizedAccessException,
            exponentialBackoff: true);
    }
}
