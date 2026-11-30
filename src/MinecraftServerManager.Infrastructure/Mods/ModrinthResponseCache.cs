using System.Collections.Concurrent;
using MinecraftServerManager.Domain.Mods;

namespace MinecraftServerManager.Infrastructure.Mods;

/// <summary>Modrinth 回應記憶體快取：專案名稱快取（上限 1024 筆）與專案版本清單快取（TTL 5 分鐘、上限 256 筆）</summary>
internal sealed class ModrinthResponseCache
{
    internal static readonly TimeSpan VersionListTtl = TimeSpan.FromMinutes(5);
    internal const int MaxVersionListEntries = 256;
    internal const int MaxProjectTitleEntries = 1024;

    private readonly TimeProvider _timeProvider;
    private readonly ConcurrentDictionary<string, string> _projectTitles = new(StringComparer.OrdinalIgnoreCase);
    private readonly Lock _versionsLock = new();
    private readonly Dictionary<string, CachedVersionList> _versionLists = new(StringComparer.OrdinalIgnoreCase);

    public ModrinthResponseCache(TimeProvider timeProvider)
    {
        ArgumentNullException.ThrowIfNull(timeProvider);
        _timeProvider = timeProvider;
    }

    public bool TryGetTitle(string key, out string title) => _projectTitles.TryGetValue(key, out title!);

    /// <summary>超過上限時整批清空：名稱可隨時重新查詢，不需逐筆淘汰</summary>
    public void SetTitle(string key, string title)
    {
        if (_projectTitles.Count >= MaxProjectTitleEntries && !_projectTitles.ContainsKey(key))
        {
            _projectTitles.Clear();
        }

        _projectTitles[key] = title;
    }

    public bool TryGetProjectVersions(string requestUrl, out IReadOnlyList<OnlineModVersion> versions)
    {
        DateTimeOffset now = _timeProvider.GetUtcNow();
        lock (_versionsLock)
        {
            if (_versionLists.TryGetValue(requestUrl, out var entry))
            {
                if (entry.ExpiresAtUtc > now)
                {
                    versions = entry.Versions;
                    return true;
                }

                _versionLists.Remove(requestUrl);
            }
        }

        versions = [];
        return false;
    }

    public void SetProjectVersions(string requestUrl, IReadOnlyList<OnlineModVersion> versions)
    {
        DateTimeOffset now = _timeProvider.GetUtcNow();
        DateTimeOffset expiresAt = now + VersionListTtl;

        lock (_versionsLock)
        {
            if (!_versionLists.ContainsKey(requestUrl) && _versionLists.Count >= MaxVersionListEntries)
            {
                EvictExpiredOrOldestLocked(now);
            }

            _versionLists[requestUrl] = new CachedVersionList(versions, expiresAt);
        }
    }

    private void EvictExpiredOrOldestLocked(DateTimeOffset now)
    {
        List<string>? expiredKeys = null;
        string? oldestKey = null;
        DateTimeOffset oldestExpiry = DateTimeOffset.MaxValue;

        foreach (var (key, entry) in _versionLists)
        {
            if (entry.ExpiresAtUtc <= now)
            {
                expiredKeys ??= [];
                expiredKeys.Add(key);
            }
            else if (entry.ExpiresAtUtc < oldestExpiry)
            {
                oldestExpiry = entry.ExpiresAtUtc;
                oldestKey = key;
            }
        }

        if (expiredKeys is not null)
        {
            foreach (string key in expiredKeys)
            {
                _versionLists.Remove(key);
            }
        }

        if (_versionLists.Count >= MaxVersionListEntries && oldestKey is not null)
        {
            _versionLists.Remove(oldestKey);
        }
    }

    private readonly record struct CachedVersionList(IReadOnlyList<OnlineModVersion> Versions, DateTimeOffset ExpiresAtUtc);
}
