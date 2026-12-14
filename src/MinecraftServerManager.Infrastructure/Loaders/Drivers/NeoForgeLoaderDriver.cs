using MinecraftServerManager.Core.Loaders;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.Infrastructure.Loaders.Drivers;

/// <summary>NeoForge 載入器策略</summary>
internal sealed class NeoForgeLoaderDriver : ILoaderDriver
{
    private const string MavenMetadataUrl = "https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml";

    public LoaderKind Kind => LoaderKind.NeoForge;

    public RedirectHostPolicy RedirectPolicy { get; } = RedirectHostPolicy.AllowHosts("maven.neoforged.net");

    public bool RequiresVanillaServerJar => false;

    public LoaderInstallerSpec? InstallerSpec { get; } = new("neoforge-", "-installer.jar", KeepCount: 5);

    public bool IsMinecraftVersionSupported(string minecraftVersion) => true;

    public Task<IReadOnlyList<LoaderVersion>> FetchLoaderVersionsAsync(
        IHttpPort httpPort,
        ComponentLogger logger,
        CancellationToken cancellationToken) =>
        LoaderDriverHelpers.FetchMavenVersionsAsync(httpPort, MavenMetadataUrl, RedirectPolicy, isNeoForge: true, logger, cancellationToken);

    public IReadOnlyList<LoaderVersion> PruneVersionsForCache(IReadOnlyList<LoaderVersion> versions) =>
        LoaderDriverHelpers.PruneForgeLikeVersions(versions);

    public List<LoaderVersion> FilterByMinecraftVersion(IReadOnlyList<LoaderVersion> versions, string minecraftVersion)
    {
        if (!MinecraftVersionSemantics.IsNeoForgeCompatible(minecraftVersion))
        {
            return [];
        }

        bool isMc26Plus = VersionValue.TryParse(minecraftVersion, out var val) && val.Major >= 26;
        string prefixedVersion = isMc26Plus ? $"1.{minecraftVersion}" : minecraftVersion;

        return [.. versions
            .Where(v => string.Equals(v.MinecraftVersion, minecraftVersion, StringComparison.OrdinalIgnoreCase)
                     || (isMc26Plus && string.Equals(v.MinecraftVersion, prefixedVersion, StringComparison.OrdinalIgnoreCase)))
            .OrderByDescending(LoaderDriverHelpers.VersionSortKey)
            .Take(4)];
    }

    public Uri BuildStaticInstallerUri(string minecraftVersion, string loaderVersion)
    {
        string escapedLoader = Uri.EscapeDataString(loaderVersion);
        return new($"https://maven.neoforged.net/releases/net/neoforged/neoforge/{escapedLoader}/neoforge-{escapedLoader}-installer.jar");
    }

    public void AppendInstallerArguments(List<string> args, string minecraftVersion, string loaderVersion, string serverDirectory) =>
        args.Add("--installServer");

    public void CheckIntegrity(IIntegrityProbe probe, List<string> missing) =>
        ServerIntegrityService.CheckModernForgeLike(probe, LoaderKind.NeoForge, missing);
}
