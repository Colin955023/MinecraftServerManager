using MinecraftServerManager.Domain.Servers;

namespace MinecraftServerManager.Domain.Mods;

/// <summary>本機已安裝模組的中繼資料與雜湊資訊</summary>
public sealed record LocalModInfo
{
    public string Id { get; init => field = value ?? string.Empty; } = string.Empty;
    public string Name { get; init => field = value ?? string.Empty; } = string.Empty;
    public string FileName { get; init => field = value ?? string.Empty; } = string.Empty;
    public string Version { get; init => field = value ?? string.Empty; } = string.Empty;
    public string MinecraftVersion { get; init => field = value ?? string.Empty; } = string.Empty;
    public LoaderKind LoaderType { get; init; } = LoaderKind.Unknown;
    public string LoaderDisplayName => LoaderType == LoaderKind.Unknown ? string.Empty : LoaderDescriptor.For(LoaderType).DisplayName;
    public string Description { get; init => field = value ?? string.Empty; } = string.Empty;
    public string Author { get; init => field = value ?? string.Empty; } = string.Empty;
    public ModPlatform Platform { get; init; } = ModPlatform.Local;
    public string PlatformId { get; init => field = value ?? string.Empty; } = string.Empty;
    public string PlatformSlug { get; init => field = value ?? string.Empty; } = string.Empty;
    public ModStatus Status { get; init; } = ModStatus.Enabled;
    public long FileSize { get; init; }
    public double FileMtime { get; init; }
    public string CurrentHash { get; init => field = value ?? string.Empty; } = string.Empty;
    public string HashAlgorithm { get; init => field = value ?? string.Empty; } = string.Empty;
    public IReadOnlyList<string> Dependencies { get; init => field = value ?? []; } = [];

    /// <summary>比較所有欄位，Dependencies 依內容比對</summary>
    public bool Equals(LocalModInfo? other) =>
        other is not null
        && (ReferenceEquals(this, other)
            || (string.Equals(Id, other.Id, StringComparison.Ordinal)
                && string.Equals(Name, other.Name, StringComparison.Ordinal)
                && string.Equals(FileName, other.FileName, StringComparison.Ordinal)
                && string.Equals(Version, other.Version, StringComparison.Ordinal)
                && string.Equals(MinecraftVersion, other.MinecraftVersion, StringComparison.Ordinal)
                && LoaderType == other.LoaderType
                && string.Equals(Description, other.Description, StringComparison.Ordinal)
                && string.Equals(Author, other.Author, StringComparison.Ordinal)
                && Platform == other.Platform
                && string.Equals(PlatformId, other.PlatformId, StringComparison.Ordinal)
                && string.Equals(PlatformSlug, other.PlatformSlug, StringComparison.Ordinal)
                && Status == other.Status
                && FileSize == other.FileSize
                && FileMtime.Equals(other.FileMtime)
                && string.Equals(CurrentHash, other.CurrentHash, StringComparison.Ordinal)
                && string.Equals(HashAlgorithm, other.HashAlgorithm, StringComparison.Ordinal)
                && Dependencies.SequenceEqual(other.Dependencies, StringComparer.Ordinal)));

    public override int GetHashCode()
    {
        var hash = new HashCode();
        hash.Add(Id, StringComparer.Ordinal);
        hash.Add(Name, StringComparer.Ordinal);
        hash.Add(FileName, StringComparer.Ordinal);
        hash.Add(Version, StringComparer.Ordinal);
        hash.Add(MinecraftVersion, StringComparer.Ordinal);
        hash.Add(LoaderType);
        hash.Add(Description, StringComparer.Ordinal);
        hash.Add(Author, StringComparer.Ordinal);
        hash.Add(Platform);
        hash.Add(PlatformId, StringComparer.Ordinal);
        hash.Add(PlatformSlug, StringComparer.Ordinal);
        hash.Add(Status);
        hash.Add(FileSize);
        hash.Add(FileMtime);
        hash.Add(CurrentHash, StringComparer.Ordinal);
        hash.Add(HashAlgorithm, StringComparer.Ordinal);
        foreach (string dep in Dependencies)
        {
            hash.Add(dep, StringComparer.Ordinal);
        }

        return hash.ToHashCode();
    }

    /// <summary>回傳補上平台專案識別碼的副本（供以官方專案識別碼比對相依使用）</summary>
    public LocalModInfo WithPlatformId(string platformId) => this with { PlatformId = platformId };
}
