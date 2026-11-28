namespace MinecraftServerManager.Infrastructure.Utilities;

/// <summary>依鍵值（預設不分大小寫）序列化非同步作業的互斥鎖；無人持有或等待時移除該鍵</summary>
internal sealed class KeyedAsyncLock(IEqualityComparer<string>? comparer = null)
{
    private readonly Dictionary<string, Entry> _gates = new(comparer ?? StringComparer.OrdinalIgnoreCase);
    private readonly Lock _sync = new();

    /// <summary>目前保留的鍵數（含持有與等待中）</summary>
    internal int Count
    {
        get
        {
            lock (_sync)
            {
                return _gates.Count;
            }
        }
    }

    /// <summary>取得指定鍵值的鎖；以 <c>using</c> 釋放</summary>
    public async Task<Releaser> AcquireAsync(string key, CancellationToken cancellationToken = default)
    {
        Entry entry;
        lock (_sync)
        {
            if (!_gates.TryGetValue(key, out entry!))
            {
                entry = new Entry();
                _gates[key] = entry;
            }

            entry.References++;
        }

        try
        {
            await entry.Gate.WaitAsync(cancellationToken).ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            ReleaseReference(key, entry);
            throw;
        }

        return new Releaser(this, key, entry);
    }

    private void ReleaseReference(string key, Entry entry)
    {
        lock (_sync)
        {
            if (--entry.References == 0)
            {
                _gates.Remove(key);
            }
        }
    }

    internal sealed class Entry
    {
        public SemaphoreSlim Gate { get; } = new(1, 1);

        public int References { get; set; }
    }

    /// <summary>釋放已取得的鎖</summary>
    public readonly struct Releaser : IDisposable
    {
        private readonly KeyedAsyncLock _owner;
        private readonly string _key;
        private readonly Entry _entry;

        internal Releaser(KeyedAsyncLock owner, string key, Entry entry)
        {
            _owner = owner;
            _key = key;
            _entry = entry;
        }

        public void Dispose()
        {
            _entry.Gate.Release();
            _owner.ReleaseReference(_key, _entry);
        }
    }
}
