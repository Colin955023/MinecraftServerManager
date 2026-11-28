using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;

namespace MinecraftServerManager.UnitTests.TestSupport;

internal sealed class StubModrinthClient : IModrinthClient
{
    public Dictionary<string, IReadOnlyList<OnlineModVersion>> Versions { get; } = new(StringComparer.OrdinalIgnoreCase);

    public Dictionary<string, string> Titles { get; } = new(StringComparer.OrdinalIgnoreCase);

    public Dictionary<string, ModrinthVersionLookupResult> HashLookups { get; } = new(StringComparer.OrdinalIgnoreCase);

    public List<string> RequestedProjects { get; } = [];

    /// <summary>依「專案|載入器」提供版本，優先於 <see cref="Versions"/></summary>
    public Dictionary<string, IReadOnlyList<OnlineModVersion>> LoaderVersions { get; } = new(StringComparer.OrdinalIgnoreCase);

    public List<LoaderKind?> RequestedLoaders { get; } = [];

    public Action? OnSearchCalled { get; set; }

    public IReadOnlyList<OnlineModInfo> SearchResults { get; set; } = [];

    public Exception? SearchException { get; set; }

    public List<string> SearchSortIndices { get; } = [];

    public Task<IReadOnlyList<OnlineModVersion>> GetProjectVersionsAsync(
        string projectIdOrSlug,
        LoaderKind? loader = null,
        string? minecraftVersion = null,
        CancellationToken cancellationToken = default)
    {
        // 規劃器會並行查詢，記錄須加鎖
        lock (RequestedProjects)
        {
            RequestedProjects.Add(projectIdOrSlug);
            RequestedLoaders.Add(loader);
        }
        if (LoaderVersions.Count > 0)
        {
            string loaderKey = loader is { } kind ? LoaderKinds.ToModrinthId(kind) : string.Empty;
            return Task.FromResult(LoaderVersions.TryGetValue($"{projectIdOrSlug}|{loaderKey}", out var byLoader) ? byLoader : []);
        }

        return Task.FromResult(Versions.TryGetValue(projectIdOrSlug, out var list) ? list : []);
    }

    public Task<OnlineModVersion?> GetVersionAsync(string versionId, CancellationToken cancellationToken = default) =>
        Task.FromResult(Versions.Values.SelectMany(static v => v).FirstOrDefault(v => string.Equals(v.VersionId, versionId, StringComparison.OrdinalIgnoreCase)));

    public Task<IReadOnlyList<OnlineModInfo>> SearchModsAsync(
        string query,
        LoaderKind? loader = null,
        string? minecraftVersion = null,
        int limit = 20,
        int offset = 0,
        string index = "relevance",
        CancellationToken cancellationToken = default)
    {
        OnSearchCalled?.Invoke();
        SearchSortIndices.Add(index);
        if (SearchException is not null)
        {
            return Task.FromException<IReadOnlyList<OnlineModInfo>>(SearchException);
        }

        return Task.FromResult(SearchResults);
    }

    /// <summary>設為 false 時模擬部分批次查詢失敗</summary>
    public bool HashLookupComplete { get; set; } = true;

    public Task<ModrinthHashLookup> LookupVersionsByHashesAsync(
        IReadOnlyList<string> hashes,
        string algorithm = ModHelpers.Sha512HashAlgorithm,
        CancellationToken cancellationToken = default) =>
        Task.FromResult(new ModrinthHashLookup(
            HashLookups.Where(kv => hashes.Contains(kv.Key, StringComparer.OrdinalIgnoreCase))
                .ToDictionary(StringComparer.OrdinalIgnoreCase),
            HashLookupComplete));

    public Task<IReadOnlyDictionary<string, string>> GetProjectTitlesAsync(
        IReadOnlyCollection<string> projectIdsOrSlugs,
        CancellationToken cancellationToken = default) =>
        Task.FromResult<IReadOnlyDictionary<string, string>>(
            Titles.Where(t => projectIdsOrSlugs.Contains(t.Key, StringComparer.OrdinalIgnoreCase))
                .ToDictionary(StringComparer.OrdinalIgnoreCase));
}
