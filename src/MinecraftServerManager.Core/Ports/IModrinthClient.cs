using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;

namespace MinecraftServerManager.Core.Ports;

/// <summary>Modrinth REST API 查詢服務介面</summary>
public interface IModrinthClient
{
    /// <summary>依關鍵字、載入器與 Minecraft 版本搜尋線上模組或外掛</summary>
    public Task<IReadOnlyList<OnlineModInfo>> SearchModsAsync(
        string query,
        LoaderKind? loader = null,
        string? minecraftVersion = null,
        int limit = 20,
        int offset = 0,
        string index = "relevance",
        CancellationToken cancellationToken = default);

    /// <summary>取得指定專案的所有發布版本清單</summary>
    public Task<IReadOnlyList<OnlineModVersion>> GetProjectVersionsAsync(
        string projectIdOrSlug,
        LoaderKind? loader = null,
        string? minecraftVersion = null,
        CancellationToken cancellationToken = default);

    /// <summary>以版本 ID 取得單一版本；查無資料時回傳 null</summary>
    public Task<OnlineModVersion?> GetVersionAsync(string versionId, CancellationToken cancellationToken = default);

    /// <summary>批次以檔案雜湊清單查詢版本資訊；部分批次失敗時 <see cref="ModrinthHashLookup.IsComplete"/> 為 false</summary>
    public Task<ModrinthHashLookup> LookupVersionsByHashesAsync(
        IReadOnlyList<string> hashes,
        string algorithm = ModHelpers.PreferredHashAlgorithm,
        CancellationToken cancellationToken = default);

    /// <summary>批次取得專案名稱（以輸入的 ID 或 slug 為鍵；查不到者不列入）</summary>
    public Task<IReadOnlyDictionary<string, string>> GetProjectTitlesAsync(
        IReadOnlyCollection<string> projectIdsOrSlugs,
        CancellationToken cancellationToken = default);
}
