using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Mods;

/// <summary>模組快取索引持久化管理員</summary>
public sealed class ModIndexPersistence
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ModIndexPersistence));
    private readonly string _indexFilePath;
    private readonly Lock _lock = new();
    private readonly Lock _writeLock = new();
    private Dictionary<string, ModCacheEntry> _index = new(StringComparer.OrdinalIgnoreCase);
    private bool _dirty;

    /// <summary>索引檔存放於 <paramref name="modsDirectory"/> 下的 <c>.modcache</c></summary>
    public ModIndexPersistence(string modsDirectory)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(modsDirectory);
        string stableModsDir = SafeFileSystem.ResolveStableDirectory(modsDirectory, create: true);
        string cacheDir = Path.Combine(stableModsDir, ".modcache");
        SafeFileSystem.ResolveStableDirectory(cacheDir, create: true);

        try
        {
            SafeFileSystem.SetDirectoryHidden(cacheDir, hidden: true);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "設定快取目錄隱藏屬性失敗");
        }

        _indexFilePath = Path.Combine(cacheDir, "mod_index.json");
        LoadIndex();
    }

    public IReadOnlyDictionary<string, string>? GetCachedMetadata(string fileName, long fileSizeBytes, long lastWriteTimeUtcTicks)
    {
        lock (_lock)
        {
            return _index.TryGetValue(fileName, out var entry)
                && entry.FileSizeBytes == fileSizeBytes
                && entry.LastWriteTimeUtcTicks == lastWriteTimeUtcTicks
                    ? entry.Metadata
                    : null;
        }
    }

    public void CacheMetadata(string fileName, IReadOnlyDictionary<string, string> metadata, long fileSizeBytes, long lastWriteTimeUtcTicks)
    {
        lock (_lock)
        {
            if (!_index.TryGetValue(fileName, out var entry))
            {
                entry = new ModCacheEntry();
                _index[fileName] = entry;
            }
            else if (entry.FileSizeBytes != fileSizeBytes || entry.LastWriteTimeUtcTicks != lastWriteTimeUtcTicks)
            {
                // 檔案已變更（含變為 0 位元組）：舊雜湊失效
                entry.Hashes = null;
            }

            entry.Metadata = metadata is Dictionary<string, string> dict && dict.Comparer == StringComparer.OrdinalIgnoreCase
                ? dict
                : new Dictionary<string, string>(metadata, StringComparer.OrdinalIgnoreCase);
            entry.FileSizeBytes = fileSizeBytes;
            entry.LastWriteTimeUtcTicks = lastWriteTimeUtcTicks;
            _dirty = true;
        }
    }

    /// <summary>取得快取雜湊；檔案大小或最後修改時間不符時視為失效</summary>
    public string? GetCachedHash(string fileName, string algorithm, long fileSizeBytes, long lastWriteTimeUtcTicks)
    {
        lock (_lock)
        {
            return _index.TryGetValue(fileName, out var entry)
                && entry.FileSizeBytes == fileSizeBytes
                && entry.LastWriteTimeUtcTicks == lastWriteTimeUtcTicks
                && entry.Hashes is not null
                && entry.Hashes.TryGetValue(algorithm, out string? hash)
                    ? hash
                    : null;
        }
    }

    /// <summary>寫入雜湊；檔案大小或最後修改時間與既有項目不符時，先清除舊中繼資料與雜湊</summary>
    public void CacheHash(string fileName, string algorithm, string hash, long fileSizeBytes, long lastWriteTimeUtcTicks)
    {
        lock (_lock)
        {
            if (!_index.TryGetValue(fileName, out var entry))
            {
                entry = new ModCacheEntry();
                _index[fileName] = entry;
            }
            else if (entry.FileSizeBytes != fileSizeBytes || entry.LastWriteTimeUtcTicks != lastWriteTimeUtcTicks)
            {
                entry.Metadata = null;
                entry.Hashes = null;
            }

            entry.FileSizeBytes = fileSizeBytes;
            entry.LastWriteTimeUtcTicks = lastWriteTimeUtcTicks;
            entry.Hashes ??= new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            entry.Hashes[algorithm] = hash;
            _dirty = true;
        }
    }

    public void CleanupStaleEntries(IEnumerable<string> existingFileNames)
    {
        var existingSet = new HashSet<string>(existingFileNames, StringComparer.OrdinalIgnoreCase);
        lock (_lock)
        {
            // .NET Core 起 Dictionary 允許列舉時 Remove
            foreach (string key in _index.Keys)
            {
                if (!existingSet.Contains(key))
                {
                    _index.Remove(key);
                    _dirty = true;
                }
            }
        }
    }

    /// <summary>鎖內序列化，鎖外寫檔；寫入失敗時恢復 dirty 旗標，下次 Flush 重試</summary>
    public void Flush()
    {
        lock (_writeLock)
        {
            byte[]? utf8Bytes;
            lock (_lock)
            {
                if (!_dirty)
                {
                    return;
                }

                try
                {
                    utf8Bytes = JsonCodec.SerializeToUtf8Bytes(_index, indented: false);
                }
                catch (Exception ex) when (ex is not OperationCanceledException)
                {
                    Logger.Warning(ex, "序列化模組索引失敗: {IndexFilePath}", _indexFilePath);
                    return;
                }

                if (utf8Bytes is null)
                {
                    return;
                }

                _dirty = false;
            }

            bool written = false;
            try
            {
                written = AtomicFileWriter.WriteBytes(_indexFilePath, utf8Bytes, durable: false);
            }
            catch (Exception ex) when (ex is not OperationCanceledException)
            {
                Logger.Warning(ex, "寫入模組索引檔案失敗: {IndexFilePath}", _indexFilePath);
            }

            if (!written)
            {
                lock (_lock)
                {
                    _dirty = true;
                }
            }
        }
    }

    private void LoadIndex()
    {
        lock (_lock)
        {
            var loaded = JsonCodec.TryReadOrPreserveCorrupt<Dictionary<string, ModCacheEntry>>(_indexFilePath);
            _index = loaded is not null
                ? new Dictionary<string, ModCacheEntry>(loaded, StringComparer.OrdinalIgnoreCase)
                : new Dictionary<string, ModCacheEntry>(StringComparer.OrdinalIgnoreCase);
        }
    }
}

internal sealed class ModCacheEntry
{
    public Dictionary<string, string>? Metadata { get; set; }
    public Dictionary<string, string>? Hashes { get; set; }
    public long FileSizeBytes { get; set; }
    public long LastWriteTimeUtcTicks { get; set; }
}
