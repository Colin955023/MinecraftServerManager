using MinecraftServerManager.Core.Loaders;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Http;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.Infrastructure.Loaders.Drivers;

/// <summary>Quilt 載入器策略</summary>
internal sealed class QuiltLoaderDriver : ILoaderDriver
{
    private const string LoaderVersionsUrl = "https://meta.quiltmc.org/v3/versions/loader";

    public LoaderKind Kind => LoaderKind.Quilt;

    public RedirectHostPolicy RedirectPolicy { get; } = RedirectHostPolicy.AllowHosts("meta.quiltmc.org", "maven.quiltmc.org");

    public bool RequiresVanillaServerJar => true;

    public LoaderInstallerSpec? InstallerSpec { get; } = new(
        Prefix: "quilt-installer-",
        Suffix: ".jar",
        KeepCount: 1,
        MetaUri: new Uri("https://meta.quiltmc.org/v3/versions/installer"),
        AllowedHosts: TrustedHostPolicy.Hosts("maven.quiltmc.org"),
        PreferStable: false,
        ReadMetaHashes: true);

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
        throw new NotSupportedException("Quilt 安裝器係透過中繼資料動態解析");

    public void AppendInstallerArguments(List<string> args, string minecraftVersion, string loaderVersion, string serverDirectory)
    {
        args.Add("install");
        args.Add("server");
        args.Add(minecraftVersion);
        if (!string.IsNullOrWhiteSpace(loaderVersion))
        {
            args.Add(loaderVersion);
        }

        // WorkingDirectory 已設為 serverDirectory；使用 "." 可避開 quilt-installer 以空白切割參數導致含空白路徑失敗
        args.Add("--install-dir=.");
    }

    public void CheckIntegrity(IIntegrityProbe probe, List<string> missing) =>
        LoaderDriverHelpers.CheckFabricOrQuiltIntegrity(probe, LoaderKind.Quilt, missing);
}
