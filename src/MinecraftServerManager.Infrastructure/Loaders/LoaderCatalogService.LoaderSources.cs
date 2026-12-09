using MinecraftServerManager.Core.Loaders;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Loaders.Drivers;

namespace MinecraftServerManager.Infrastructure.Loaders;

public sealed partial class LoaderCatalogService
{
    private Task<IReadOnlyList<LoaderVersion>> FetchLoaderVersionsAsync(LoaderKind loader, CancellationToken cancellationToken) =>
        LoaderDriverRegistry.Default.TryGet(loader, out var driver)
            ? driver.FetchLoaderVersionsAsync(_httpPort, Logger, cancellationToken)
            : Task.FromResult<IReadOnlyList<LoaderVersion>>([]);

    private static List<LoaderVersion> FilterLoaderByMcVersion(
        IReadOnlyList<LoaderVersion> versions,
        LoaderKind loader,
        string minecraftVersion) =>
        LoaderDriverRegistry.Default.TryGet(loader, out var driver)
            ? driver.FilterByMinecraftVersion(versions, minecraftVersion)
            : [];
}
