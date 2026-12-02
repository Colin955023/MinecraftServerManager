using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Mods;

namespace MinecraftServerManager.UnitTests.Mods;

public sealed class ModFileServiceTests : IDisposable
{
    private readonly TempDirectory _tempDir = new("msm_test_modfilesvc_");

    public void Dispose() => _tempDir.Dispose();

    [Fact]
    public async Task PaperLoader_UsesPluginsDirectoryForEnsureResolveDeleteAndCleanup()
    {
        CancellationToken ct = TestContext.Current.CancellationToken;
        string serverDir = Path.Combine(_tempDir.FullName, "paper-srv");
        Directory.CreateDirectory(serverDir);

        IModFileService service = new ModFileService();
        string pluginsDir = await service.EnsureModsDirectoryAsync(serverDir, LoaderKind.Paper, ct);

        Assert.Equal(Path.Combine(serverDir, ServerDefaults.PluginsDirectoryName), pluginsDir);
        Assert.True(Directory.Exists(pluginsDir));
        Assert.False(Directory.Exists(Path.Combine(serverDir, ServerDefaults.ModsDirectoryName)));

        string enabledPath = Path.Combine(pluginsDir, "essentials.jar");
        string disabledPath = Path.Combine(pluginsDir, "worldedit.jar.disabled");
        File.WriteAllText(enabledPath, "enabled");
        File.WriteAllText(disabledPath, "disabled");

        Assert.Equal(enabledPath, await service.ResolveModFilePathAsync(serverDir, "essentials.jar", LoaderKind.Paper, ct));
        Assert.Equal(disabledPath, await service.ResolveModFilePathAsync(serverDir, "worldedit.jar", LoaderKind.Paper, ct));
        Assert.Equal(pluginsDir, await service.ResolveModFilePathAsync(serverDir, "missing.jar", LoaderKind.Paper, ct));

        string stagingDir = Path.Combine(pluginsDir, ".download_staging");
        Directory.CreateDirectory(stagingDir);
        File.WriteAllText(Path.Combine(stagingDir, "leftover.tmp"), "tmp");

        await service.CleanupStagingDirectoryAsync(serverDir, LoaderKind.Paper, ct);
        Assert.False(Directory.Exists(stagingDir));

        await service.DeleteModFileVariantsAsync(serverDir, "essentials.jar", LoaderKind.Paper, ct);
        Assert.False(File.Exists(enabledPath));
    }

    [Fact]
    public async Task NonPaperLoader_UsesModsDirectory()
    {
        CancellationToken ct = TestContext.Current.CancellationToken;
        string serverDir = Path.Combine(_tempDir.FullName, "fabric-srv");
        Directory.CreateDirectory(serverDir);

        IModFileService service = new ModFileService();
        string modsDir = await service.EnsureModsDirectoryAsync(serverDir, LoaderKind.Fabric, ct);

        Assert.Equal(Path.Combine(serverDir, ServerDefaults.ModsDirectoryName), modsDir);
        Assert.True(Directory.Exists(modsDir));
        Assert.False(Directory.Exists(Path.Combine(serverDir, ServerDefaults.PluginsDirectoryName)));
    }
}
