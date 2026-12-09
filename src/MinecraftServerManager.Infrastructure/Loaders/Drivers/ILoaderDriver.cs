using System.Collections.Frozen;
using MinecraftServerManager.Core.Loaders;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.Infrastructure.Loaders.Drivers;

/// <summary>載入器安裝器下載與快取規則</summary>
internal sealed record LoaderInstallerSpec(
    string Prefix,
    string Suffix,
    int KeepCount,
    Uri? MetaUri = null,
    FrozenSet<string>? AllowedHosts = null,
    bool PreferStable = false,
    bool ReadMetaHashes = false);

/// <summary>單一伺服器載入器的目錄查詢、安裝器與完整性檢查策略（零反射顯式註冊）</summary>
internal interface ILoaderDriver
{
    public LoaderKind Kind { get; }

    public RedirectHostPolicy RedirectPolicy { get; }

    public bool RequiresVanillaServerJar { get; }

    public LoaderInstallerSpec? InstallerSpec { get; }

    public bool IsMinecraftVersionSupported(string minecraftVersion);

    public Task<IReadOnlyList<LoaderVersion>> FetchLoaderVersionsAsync(
        IHttpPort httpPort,
        ComponentLogger logger,
        CancellationToken cancellationToken);

    public IReadOnlyList<LoaderVersion> PruneVersionsForCache(IReadOnlyList<LoaderVersion> versions);

    public List<LoaderVersion> FilterByMinecraftVersion(IReadOnlyList<LoaderVersion> versions, string minecraftVersion);

    public Uri BuildStaticInstallerUri(string minecraftVersion, string loaderVersion);

    public void AppendInstallerArguments(
        List<string> args,
        string minecraftVersion,
        string loaderVersion,
        string serverDirectory);

    public void CheckIntegrity(IIntegrityProbe probe, List<string> missing);
}
