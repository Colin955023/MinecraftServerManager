using System.Collections.Frozen;

namespace MinecraftServerManager.Domain.Servers;

/// <summary>各伺服器載入器的集中能力與中繼資料描述（Domain 單一真實來源）</summary>
public sealed record LoaderDescriptor(
    LoaderKind Kind,
    string DisplayName,
    string ModrinthId,
    IReadOnlyList<string> ModrinthQueryLoaders,
    bool IsPluginEcosystem,
    string ContentDirectoryName,
    string ContentTerm,
    bool SupportsCreation,
    bool SupportsUpgrade,
    bool SupportsModsOrPlugins,
    bool RequiresExplicitLoaderVersion,
    bool UsesDoubleDashNoGui,
    bool UsesUserJvmArgsFile,
    bool UsesWinArgsLibrary,
    string? MrpackDependencyKey,
    LoaderLayout Layout)
{
    private static readonly LoaderDescriptor UnknownDescriptor = new(
        Kind: LoaderKind.Unknown,
        DisplayName: "未知",
        ModrinthId: "unknown",
        ModrinthQueryLoaders: [],
        IsPluginEcosystem: false,
        ContentDirectoryName: ServerDefaults.ModsDirectoryName,
        ContentTerm: "模組",
        SupportsCreation: false,
        SupportsUpgrade: false,
        SupportsModsOrPlugins: false,
        RequiresExplicitLoaderVersion: false,
        UsesDoubleDashNoGui: false,
        UsesUserJvmArgsFile: false,
        UsesWinArgsLibrary: false,
        MrpackDependencyKey: null,
        Layout: LoaderLayout.For(LoaderKind.Unknown));

    private static readonly FrozenDictionary<LoaderKind, LoaderDescriptor> Descriptors =
        new Dictionary<LoaderKind, LoaderDescriptor>
        {
            [LoaderKind.Unknown] = UnknownDescriptor,
            [LoaderKind.Vanilla] = UnknownDescriptor with
            {
                Kind = LoaderKind.Vanilla,
                DisplayName = "Vanilla",
                ModrinthId = "vanilla",
            },
            [LoaderKind.Paper] = new(
                Kind: LoaderKind.Paper,
                DisplayName: "Paper",
                ModrinthId: "paper",
                ModrinthQueryLoaders: ["paper"],
                IsPluginEcosystem: true,
                ContentDirectoryName: ServerDefaults.PluginsDirectoryName,
                ContentTerm: "外掛",
                SupportsCreation: true,
                SupportsUpgrade: true,
                SupportsModsOrPlugins: true,
                RequiresExplicitLoaderVersion: false,
                UsesDoubleDashNoGui: true,
                UsesUserJvmArgsFile: false,
                UsesWinArgsLibrary: false,
                MrpackDependencyKey: null,
                Layout: LoaderLayout.For(LoaderKind.Paper)),
            [LoaderKind.Fabric] = new(
                Kind: LoaderKind.Fabric,
                DisplayName: "Fabric",
                ModrinthId: "fabric",
                ModrinthQueryLoaders: ["fabric"],
                IsPluginEcosystem: false,
                ContentDirectoryName: ServerDefaults.ModsDirectoryName,
                ContentTerm: "模組",
                SupportsCreation: true,
                SupportsUpgrade: true,
                SupportsModsOrPlugins: true,
                RequiresExplicitLoaderVersion: true,
                UsesDoubleDashNoGui: false,
                UsesUserJvmArgsFile: false,
                UsesWinArgsLibrary: false,
                MrpackDependencyKey: "fabric-loader",
                Layout: LoaderLayout.For(LoaderKind.Fabric)),
            [LoaderKind.Quilt] = new(
                Kind: LoaderKind.Quilt,
                DisplayName: "Quilt",
                ModrinthId: "quilt",
                ModrinthQueryLoaders: ["quilt", "fabric"],
                IsPluginEcosystem: false,
                ContentDirectoryName: ServerDefaults.ModsDirectoryName,
                ContentTerm: "模組",
                SupportsCreation: true,
                SupportsUpgrade: true,
                SupportsModsOrPlugins: true,
                RequiresExplicitLoaderVersion: true,
                UsesDoubleDashNoGui: false,
                UsesUserJvmArgsFile: false,
                UsesWinArgsLibrary: false,
                MrpackDependencyKey: "quilt-loader",
                Layout: LoaderLayout.For(LoaderKind.Quilt)),
            [LoaderKind.Forge] = new(
                Kind: LoaderKind.Forge,
                DisplayName: "Forge",
                ModrinthId: "forge",
                ModrinthQueryLoaders: ["forge"],
                IsPluginEcosystem: false,
                ContentDirectoryName: ServerDefaults.ModsDirectoryName,
                ContentTerm: "模組",
                SupportsCreation: true,
                SupportsUpgrade: true,
                SupportsModsOrPlugins: true,
                RequiresExplicitLoaderVersion: true,
                UsesDoubleDashNoGui: false,
                UsesUserJvmArgsFile: true,
                UsesWinArgsLibrary: true,
                MrpackDependencyKey: "forge",
                Layout: LoaderLayout.For(LoaderKind.Forge)),
            [LoaderKind.NeoForge] = new(
                Kind: LoaderKind.NeoForge,
                DisplayName: "NeoForge",
                ModrinthId: "neoforge",
                ModrinthQueryLoaders: ["neoforge", "forge"],
                IsPluginEcosystem: false,
                ContentDirectoryName: ServerDefaults.ModsDirectoryName,
                ContentTerm: "模組",
                SupportsCreation: true,
                SupportsUpgrade: true,
                SupportsModsOrPlugins: true,
                RequiresExplicitLoaderVersion: true,
                UsesDoubleDashNoGui: false,
                UsesUserJvmArgsFile: true,
                UsesWinArgsLibrary: true,
                MrpackDependencyKey: "neoforge",
                Layout: LoaderLayout.For(LoaderKind.NeoForge)),
        }.ToFrozenDictionary();

    private static readonly FrozenDictionary<string, LoaderDescriptor> ByMrpackKey =
        Descriptors.Values
            .Where(static d => d.MrpackDependencyKey is not null)
            .ToFrozenDictionary(static d => d.MrpackDependencyKey!, StringComparer.OrdinalIgnoreCase);

    /// <summary>可於介面建立與升級的五大受支援伺服器載入器清單（固定順序）</summary>
    public static IReadOnlyList<LoaderDescriptor> CreatableLoaders { get; } =
    [
        Descriptors[LoaderKind.Paper],
        Descriptors[LoaderKind.Fabric],
        Descriptors[LoaderKind.Quilt],
        Descriptors[LoaderKind.Forge],
        Descriptors[LoaderKind.NeoForge],
    ];

    /// <summary>取得指定 <see cref="LoaderKind"/> 的描述符；未定義值回傳 <see cref="LoaderKind.Unknown"/> 描述符</summary>
    public static LoaderDescriptor For(LoaderKind kind) =>
        Descriptors.GetValueOrDefault(kind, UnknownDescriptor);

    /// <summary>依 <c>modrinth.index.json</c> 的相依鍵解析受支援的模組載入器描述符</summary>
    public static bool TryGetByMrpackDependencyKey(string? key, out LoaderDescriptor descriptor)
    {
        if (key is not null && ByMrpackKey.TryGetValue(key, out var found))
        {
            descriptor = found;
            return true;
        }

        descriptor = UnknownDescriptor;
        return false;
    }
}
