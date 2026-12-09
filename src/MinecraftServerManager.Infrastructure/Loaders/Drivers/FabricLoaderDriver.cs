using MinecraftServerManager.Core.Loaders;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Http;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.Infrastructure.Loaders.Drivers;

/// <summary>Fabric 載入器策略</summary>
internal sealed class FabricLoaderDriver : ILoaderDriver
{
    private const string LoaderVersionsUrl = "https://meta.fabricmc.net/v2/versions/loader";

    public LoaderKind Kind => LoaderKind.Fabric;

    public RedirectHostPolicy RedirectPolicy { get; } = RedirectHostPolicy.AllowHosts("meta.fabricmc.net", "maven.fabricmc.net");

    public bool RequiresVanillaServerJar => true;

    public LoaderInstallerSpec? InstallerSpec { get; } = new(
        Prefix: "fabric-installer-",
        Suffix: ".jar",
        KeepCount: 1,
        MetaUri: new Uri("https://meta.fabricmc.net/v2/versions/installer"),
        AllowedHosts: TrustedHostPolicy.Hosts("maven.fabricmc.net"),
        PreferStable: true,
        ReadMetaHashes: false);

    public bool IsMinecraftVersionSupported(string minecraftVersion) =>
        MinecraftVersionSemantics.IsFabricCompatible(minecraftVersion);

    public Task<IReadOnlyList<LoaderVersion>> FetchLoaderVersionsAsync(
        IHttpPort httpPort,
        ComponentLogger logger,
        CancellationToken cancellationToken) =>
        LoaderDriverHelpers.FetchMetaLoaderVersionsAsync(httpPort, LoaderVersionsUrl, logger, cancellationToken);

    public IReadOnlyList<LoaderVersion> PruneVersionsForCache(IReadOnlyList<LoaderVersion> versions) =>
        LoaderDriverHelpers.PruneMetaLoaderVersions(versions);

    public List<LoaderVersion> FilterByMinecraftVersion(IReadOnlyList<LoaderVersion> versions, string minecraftVersion) =>
        LoaderDriverHelpers.FilterMetaLoaderByMcVersion(versions, minecraftVersion);

    public Uri BuildStaticInstallerUri(string minecraftVersion, string loaderVersion) =>
        throw new NotSupportedException("Fabric 安裝器係透過中繼資料動態解析");

    public void AppendInstallerArguments(List<string> args, string minecraftVersion, string loaderVersion, string serverDirectory)
    {
        args.Add("server");
        args.Add("-mcversion");
        args.Add(minecraftVersion);
        if (!string.IsNullOrWhiteSpace(loaderVersion))
        {
            args.Add("-loader");
            args.Add(loaderVersion);
        }

        args.Add("-dir");
        args.Add(serverDirectory);
    }

    public void CheckIntegrity(IIntegrityProbe probe, List<string> missing) =>
        LoaderDriverHelpers.CheckFabricOrQuiltIntegrity(probe, LoaderKind.Fabric, missing);
}
