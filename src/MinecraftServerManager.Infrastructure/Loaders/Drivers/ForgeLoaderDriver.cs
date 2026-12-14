using MinecraftServerManager.Core.Loaders;
using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.Infrastructure.Loaders.Drivers;

/// <summary>Forge 載入器策略</summary>
internal sealed class ForgeLoaderDriver : ILoaderDriver
{
    private const string MavenMetadataUrl = "https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml";

    public LoaderKind Kind => LoaderKind.Forge;

    public RedirectHostPolicy RedirectPolicy { get; } = RedirectHostPolicy.AllowHosts("maven.minecraftforge.net", "files.minecraftforge.net");

    public bool RequiresVanillaServerJar => false;

    public LoaderInstallerSpec? InstallerSpec { get; } = new("forge-", "-installer.jar", KeepCount: 5);

    public bool IsMinecraftVersionSupported(string minecraftVersion) => true;

    public Task<IReadOnlyList<LoaderVersion>> FetchLoaderVersionsAsync(
        IHttpPort httpPort,
        ComponentLogger logger,
        CancellationToken cancellationToken) =>
        LoaderDriverHelpers.FetchMavenVersionsAsync(httpPort, MavenMetadataUrl, RedirectPolicy, isNeoForge: false, logger, cancellationToken);

    public IReadOnlyList<LoaderVersion> PruneVersionsForCache(IReadOnlyList<LoaderVersion> versions) =>
        LoaderDriverHelpers.PruneForgeLikeVersions(versions);

    public List<LoaderVersion> FilterByMinecraftVersion(IReadOnlyList<LoaderVersion> versions, string minecraftVersion) =>
        [.. versions
            .Where(v => string.Equals(v.MinecraftVersion, minecraftVersion, StringComparison.OrdinalIgnoreCase))
            .Where(static v => !LoaderDriverHelpers.ContainsPreReleaseKeyword(v.Version))
            .OrderByDescending(LoaderDriverHelpers.VersionSortKey)
            .Take(4)];

    public Uri BuildStaticInstallerUri(string minecraftVersion, string loaderVersion)
    {
        string escapedMc = Uri.EscapeDataString(minecraftVersion);
        string escapedLoader = Uri.EscapeDataString(loaderVersion);
        return new($"https://maven.minecraftforge.net/net/minecraftforge/forge/{escapedMc}-{escapedLoader}/forge-{escapedMc}-{escapedLoader}-installer.jar");
    }

    public void AppendInstallerArguments(List<string> args, string minecraftVersion, string loaderVersion, string serverDirectory) =>
        args.Add("--installServer");

    public void CheckIntegrity(IIntegrityProbe probe, List<string> missing)
    {
        var layout = LoaderLayout.For(LoaderKind.Forge);
        IReadOnlyList<string> topFiles = probe.GetTopLevelNonEmptyFileNames();
        bool hasShimJar = topFiles.Any(f => ModHelpers.IsJarFileName(f) && layout.IsLaunchJarName(f) && LoaderLayout.IsShimJar(f));
        bool hasLegacyForgeJar = topFiles.Any(f => ModHelpers.IsJarFileName(f) && layout.IsLaunchJarName(f) && !LoaderLayout.IsShimJar(f));
        bool hasWinArgs = probe.HasAnyNonEmptyFileInSubtree(layout.LibraryRelativePath, ServerIntegrityService.IsWinArgsFileName);

        if (!hasLegacyForgeJar || hasShimJar || hasWinArgs)
        {
            ServerIntegrityService.CheckModernForgeLike(probe, LoaderKind.Forge, missing);
            return;
        }

        if (!topFiles.Any(static f => ModHelpers.IsJarFileName(f) && LoaderLayout.IsVanillaServerJarName(f)))
        {
            missing.Add(ServerDefaults.ServerJarFileName);
        }

        ServerIntegrityService.CheckLibrariesDirectory(probe, missing);
    }
}
