using MinecraftServerManager.Core.Loaders;
using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.Infrastructure.Loaders.Drivers;

/// <summary>Paper 載入器策略</summary>
internal sealed class PaperLoaderDriver : ILoaderDriver
{
    public LoaderKind Kind => LoaderKind.Paper;

    public RedirectHostPolicy RedirectPolicy { get; } = RedirectHostPolicy.AllowHosts("api.papermc.io", "fill-data.papermc.io");

    public bool RequiresVanillaServerJar => false;

    public LoaderInstallerSpec? InstallerSpec => null;

    public bool IsMinecraftVersionSupported(string minecraftVersion) => true;

    public Task<IReadOnlyList<LoaderVersion>> FetchLoaderVersionsAsync(
        IHttpPort httpPort,
        ComponentLogger logger,
        CancellationToken cancellationToken) =>
        Task.FromResult<IReadOnlyList<LoaderVersion>>([]);

    public IReadOnlyList<LoaderVersion> PruneVersionsForCache(IReadOnlyList<LoaderVersion> versions) => versions;

    public List<LoaderVersion> FilterByMinecraftVersion(IReadOnlyList<LoaderVersion> versions, string minecraftVersion) => [];

    public Uri BuildStaticInstallerUri(string minecraftVersion, string loaderVersion) =>
        throw new NotSupportedException("Paper 不使用獨立安裝器 JAR");

    public void AppendInstallerArguments(List<string> args, string minecraftVersion, string loaderVersion, string serverDirectory) =>
        throw new NotSupportedException("Paper 不使用獨立安裝器 JAR");

    public void CheckIntegrity(IIntegrityProbe probe, List<string> missing)
    {
        IReadOnlyList<string> topFiles = probe.GetTopLevelNonEmptyFileNames();
        bool hasPaper = topFiles.Any(static f =>
            ModHelpers.IsJarFileName(f) &&
            (LoaderLayout.IsPaperJarName(f) || string.Equals(f, ServerDefaults.ServerJarFileName, StringComparison.OrdinalIgnoreCase)));
        if (!hasPaper)
        {
            missing.Add($"{LoaderLayout.For(LoaderKind.Paper).LaunchJarPrefix}.jar");
        }

        ServerIntegrityService.CheckConditionalBundlerLibraries(probe, missing);
    }
}
