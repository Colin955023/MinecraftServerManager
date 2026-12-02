namespace MinecraftServerManager.Domain.Mods;

/// <summary>批次雜湊查詢結果；<see cref="IsComplete"/> 為 false 表示有批次失敗、結果可能缺漏</summary>
public sealed record ModrinthHashLookup(IReadOnlyDictionary<string, ModrinthVersionLookupResult> Results, bool IsComplete);
