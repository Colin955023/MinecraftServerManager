namespace MinecraftServerManager.Domain.Mods;

/// <summary>線上模組版本所包含的下載檔案資訊；<see cref="Hashes"/> 一律以不分大小寫的演算法名稱為鍵</summary>
public sealed record ModFile(
    string FileName,
    string Url = "",
    bool IsPrimary = false,
    long Size = 0,
    IReadOnlyDictionary<string, string>? Hashes = null)
{
    public IReadOnlyDictionary<string, string>? Hashes { get; init; } = NormalizeHashes(Hashes);

    private static Dictionary<string, string>? NormalizeHashes(IReadOnlyDictionary<string, string>? hashes)
    {
        if (hashes is null)
        {
            return null;
        }

        if (hashes is Dictionary<string, string> existing && ReferenceEquals(existing.Comparer, StringComparer.OrdinalIgnoreCase))
        {
            return existing;
        }

        // 大小寫不同的重複鍵保留第一個
        var normalized = new Dictionary<string, string>(hashes.Count, StringComparer.OrdinalIgnoreCase);
        foreach (var (key, value) in hashes)
        {
            normalized.TryAdd(key, value);
        }

        return normalized;
    }
}
