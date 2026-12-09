using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Servers;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class ServerDialogFactoryTests : IDisposable
{
    private readonly TempDirectory _temp = new("msm-dialog-factory-");

    public void Dispose() => _temp.Dispose();

    [Fact]
    public void CreateMethods_ValidServices_ProduceExpectedDialogViewModels()
    {
        var ui = new ManualUiService();
        var runtimeHost = new FakeServerRuntimeHost();
        var stopCoordinator = TestStopCoordinators.Create(ui, runtimeHost);
        var serverManager = TestServerManagers.Create(_temp.FullName);
        var factory = new ServerDialogFactory(
            serverManager,
            new StubBackupService([]),
            NoOp.Create<IServerUpgradeService>(),
            NoOp.Create<IServerIntegrityService>(),
            NoOp.Create<ILoaderCatalogService>(),
            NoOp.Create<IServerPropertiesStore>(),
            NoOp.Create<IServerPlayerConfigStore>(),
            NoOp.Create<IServerLogReader>(),
            runtimeHost,
            stopCoordinator,
            new LocalFileSystem(),
            NoOp.Create<IExternalLauncher>(),
            new FixedJavaRuntimeDetector(21),
            new FixedJavaRequirementService(21),
            NoOp.Create<IJavaInstaller>(),
            ui,
            ui,
            ui,
            ui,
            ui,
            static rt => new ServerInitializationWorkflow(rt, new ServerLaunchPlanner()));

        var config = new ServerConfig(
            ServerName.Parse("FactorySrv"),
            MinecraftVersion.Parse("1.21.4"),
            LoaderKind.Paper,
            "1.21.4",
            2048,
            path: _temp.FullName);

        using var propsVm = factory.CreateProperties("FactorySrv");
        using var playersVm = factory.CreatePlayerManagement("FactorySrv", _temp.FullName);
        using var upgradeVm = factory.CreateUpgrade(config);
        using var javaVm = factory.CreateManageJava(minecraftVersion: "1.21.4");
        using var monitorVm = factory.CreateMonitor(new FakeServerRuntime(), "FactorySrv", _temp.FullName, "1.21.4", static () => Task.CompletedTask);
        using var initVm = factory.CreateInitialization(new FakeServerRuntime(), config, "java");
        var backupSettingsVm = factory.CreateBackupSettings(config, static (_, _) => Task.FromResult(true));
        using var restoreVm = factory.CreateRestoreBackup("FactorySrv", LoaderKind.Paper, _temp.FullName, static () => false);
        var importVm = factory.CreateImportServer();
        var memoryVm = factory.CreateServerMemory(config, static (_, _) => Task.FromResult(true), 16384);
        var jvmArgsVm = factory.CreateJvmArgs(21, 2048, LoaderKind.Paper);

        Assert.NotNull(propsVm);
        Assert.NotNull(playersVm);
        Assert.NotNull(upgradeVm);
        Assert.NotNull(javaVm);
        Assert.NotNull(monitorVm);
        Assert.NotNull(initVm);
        Assert.NotNull(backupSettingsVm);
        Assert.NotNull(restoreVm);
        Assert.NotNull(importVm);
        Assert.NotNull(memoryVm);
        Assert.NotNull(jvmArgsVm);
    }
}
