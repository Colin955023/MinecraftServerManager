using System.Text;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Mods;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.UnitTests.Mods;

public sealed class ModManagerTests : IDisposable
{
    private readonly TempDirectory _testDirTemp = new("msm_test_modmgr_");
    private readonly string _testDir;

    public ModManagerTests()
    {
        _testDir = _testDirTemp.FullName;
    }

    public void Dispose() => _testDirTemp.Dispose();

    [Fact]
    public async Task ModManager_AllOperations_DelegatesToScannerAndInstaller()
    {
        var sampleMods = new List<LocalModInfo>
        {
            new()
            {
                Id = "testmod",
                Name = "Test Mod",
                FileName = "testmod.jar",
                Version = "1.0.0",
                MinecraftVersion = "1.20.1",
                LoaderType = LoaderKind.Fabric,
                Author = "DevTeam",
                Platform = ModPlatform.Local,
                Status = ModStatus.Enabled,
            }
        };

        var fakeScanner = new FakeScanner(sampleMods);
        var manager = new ModManager(fakeScanner, new ModDownloadInstaller(new StubHttpPort()));

        var mods = await manager.GetModsAsync(_testDir, cancellationToken: TestContext.Current.CancellationToken);
        var item = Assert.Single(mods);
        Assert.Equal("testmod", item.Id);
        Assert.Equal(Path.Combine(_testDir, ServerDefaults.ModsDirectoryName), fakeScanner.LastScannedDirectory);
    }

    [Fact]
    public async Task ModManager_PaperLoader_UsesPluginsDirectoryForAllOperations()
    {
        CancellationToken ct = TestContext.Current.CancellationToken;
        string serverDir = Path.Combine(_testDir, "paper-server");
        Directory.CreateDirectory(serverDir);

        string sourcePlugin = Path.Combine(_testDir, "sample-plugin-1.0.jar");
        TestZip.Create(sourcePlugin, ("paper-plugin.yml", "name: SamplePlugin\nversion: 1.0.0\napi-version: '1.21'\n"));

        const string remoteContent = "paper plugin payload";
        string sha512 = HashCalculator.DigestBytes(Encoding.UTF8.GetBytes(remoteContent), "sha512");
        var manager = new ModManager(new LocalModScanner(), new ModDownloadInstaller(StubHttpPort.WithDownloadContent(remoteContent)));

        var importResult = await manager.ImportModAsync(serverDir, sourcePlugin, LoaderKind.Paper, ct);
        Assert.True(importResult.Completed);

        string pluginsDir = Path.Combine(serverDir, ServerDefaults.PluginsDirectoryName);
        Assert.True(File.Exists(Path.Combine(pluginsDir, "sample-plugin-1.0.jar")));
        Assert.False(Directory.Exists(Path.Combine(serverDir, ServerDefaults.ModsDirectoryName)));

        var scanned = await manager.GetModsAsync(serverDir, loader: LoaderKind.Paper, cancellationToken: ct);
        var plugin = Assert.Single(scanned);
        Assert.Equal("SamplePlugin", plugin.Name);
        Assert.Equal(LoaderKind.Paper, plugin.LoaderType);

        var disableResult = await manager.SetModStateAsync(serverDir, "sample-plugin-1.0", enable: false, LoaderKind.Paper, ct);
        Assert.True(disableResult.Completed);
        Assert.True(File.Exists(Path.Combine(pluginsDir, "sample-plugin-1.0.jar.disabled")));

        var onlyEnabled = await manager.GetModsAsync(serverDir, includeDisabled: false, LoaderKind.Paper, cancellationToken: ct);
        Assert.Empty(onlyEnabled);

        var installResult = await manager.InstallOnlineModAsync(
            serverDir,
            "https://cdn.modrinth.com/data/PLG/versions/1.0/online-plugin.jar",
            "online-plugin.jar",
            expectedHash: sha512,
            hashAlgorithm: "sha512",
            loader: LoaderKind.Paper,
            cancellationToken: ct);
        Assert.True(installResult.Completed);
        Assert.True(File.Exists(Path.Combine(pluginsDir, "online-plugin.jar")));

        var deleteResult = await manager.DeleteModsAsync(serverDir, ["sample-plugin-1.0", "online-plugin"], LoaderKind.Paper, ct);
        Assert.True(deleteResult.Completed);
        Assert.False(File.Exists(Path.Combine(pluginsDir, "sample-plugin-1.0.jar.disabled")));
        Assert.False(File.Exists(Path.Combine(pluginsDir, "online-plugin.jar")));
    }

    private sealed class FakeScanner(IReadOnlyList<LocalModInfo> mods) : ILocalModScanner
    {
        public string? LastScannedDirectory { get; private set; }

        public Task<IReadOnlyList<LocalModInfo>> ScanModsAsync(string modsDirectory, bool computeMissingHashes = true, CancellationToken cancellationToken = default)
        {
            LastScannedDirectory = modsDirectory;
            return Task.FromResult(mods);
        }
    }
}
