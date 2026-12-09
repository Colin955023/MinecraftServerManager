using MinecraftServerManager.Core.Loaders;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;
using MinecraftServerManager.Infrastructure.Servers;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class UpgradeServerViewModelTests : IDisposable
{
    private readonly TempDirectory _serverDirTemp = new("msm-upgrade-vm-");

    public void Dispose() => _serverDirTemp.Dispose();

    [Fact]
    public async Task InitializeAsync_WhileLoaderVersionsPending_KeepsIsLoadingVersionsTrueUntilAllComplete()
    {
        var loaderVersionsTcs = new TaskCompletionSource<IReadOnlyList<LoaderVersion>>();
        var catalog = new ControlledLoaderCatalog(
            [new("1.21.4"), new("1.21.1")],
            loaderVersionsTcs.Task);
        var ui = new ManualUiService();
        using var vm = CreateViewModel(catalog, ui);

        await vm.InitializeAsync();

        // LoadMinecraftVersionsAsync 雖已結束，但 OnSelectedMinecraftVersionChanged 觸發的 LoadLoaderVersionsAsync 仍在等待中
        Assert.True(vm.IsLoadingVersions);
        Assert.False(vm.StartUpgradeCommand.CanExecute(null));

        loaderVersionsTcs.SetResult([new("0.16.10")]);
        // 等待 LoadLoaderVersionsAsync 接續完成
        for (int i = 0; i < 20 && vm.IsLoadingVersions; i++)
        {
            await Task.Delay(10, TestContext.Current.CancellationToken);
        }

        Assert.False(vm.IsLoadingVersions);
        Assert.Equal("1.21.4", vm.SelectedMinecraftVersion);
        Assert.Equal("0.16.10", vm.SelectedLoaderVersion);
        Assert.True(vm.StartUpgradeCommand.CanExecute(null));
    }

    [Fact]
    public async Task StartUpgradeAsync_Success_ClosesDialogAndMarksSucceeded()
    {
        var catalog = new ControlledLoaderCatalog(
            [new("1.21.4")],
            Task.FromResult<IReadOnlyList<LoaderVersion>>([new("0.16.10")]));
        var upgradeService = new StubUpgradeService();
        var ui = new ManualUiService { ConfirmResult = true };
        using var vm = CreateViewModel(catalog, ui, upgradeService);

        bool? closedWith = null;
        var closed = new TaskCompletionSource();
        vm.RequestClose += result =>
        {
            closedWith = result;
            closed.TrySetResult();
        };

        await vm.InitializeAsync();
        for (int i = 0; i < 20 && vm.IsLoadingVersions; i++)
        {
            await Task.Delay(10, TestContext.Current.CancellationToken);
        }

        await vm.StartUpgradeCommand.ExecuteAsync(null);
        await closed.Task.WaitAsync(TimeSpan.FromSeconds(5), TestContext.Current.CancellationToken);

        Assert.True(vm.UpgradeSucceeded);
        Assert.Equal(true, closedWith);
        Assert.True(upgradeService.VerifyCalled);
    }

    private UpgradeServerViewModel CreateViewModel(
        ILoaderCatalogService catalog,
        ManualUiService ui,
        IServerUpgradeService? upgradeService = null)
    {
        var config = new ServerConfig(
            ServerName.Parse("FabricSrv"),
            MinecraftVersion.Parse("1.21.1"),
            LoaderKind.Fabric,
            "0.16.5",
            2048,
            path: _serverDirTemp.FullName,
            backupPath: Path.Combine(_serverDirTemp.FullName, "backups"));

        return new UpgradeServerViewModel(
            config,
            upgradeService ?? new StubUpgradeService(),
            new StubBackupService([]),
            catalog,
            NoOp.Create<IMinecraftJavaRequirementService>(),
            NoOp.Create<IJavaRuntimeDetector>(),
            new StubRuntimeHost(),
            static runtime => new ServerInitializationWorkflow(runtime, new ServerLaunchPlanner()),
            ui,
            ui,
            ui,
            ui);
    }

    private sealed class ControlledLoaderCatalog(
        IReadOnlyList<LoaderVersion> minecraftVersions,
        Task<IReadOnlyList<LoaderVersion>> loaderVersionsTask) : ILoaderCatalogService
    {
        public Task<IReadOnlyList<LoaderVersion>> GetMinecraftVersionsForLoaderAsync(
            LoaderKind loader,
            bool includeSnapshots = false,
            bool forceReload = false,
            CancellationToken cancellationToken = default) =>
            Task.FromResult(minecraftVersions);

        public Task<IReadOnlyList<LoaderVersion>> GetPaperMinecraftVersionsAsync(
            bool forceReload = false,
            CancellationToken cancellationToken = default) =>
            Task.FromResult<IReadOnlyList<LoaderVersion>>([]);

        public Task<IReadOnlyList<LoaderVersion>> GetLoaderVersionsAsync(
            LoaderKind loader,
            string minecraftVersion,
            CancellationToken cancellationToken = default) =>
            loaderVersionsTask;

        public Task ForceReloadAllLoadersAsync(CancellationToken cancellationToken = default) => Task.CompletedTask;

        public Task WarmupLoadersAsync(CancellationToken cancellationToken = default) => Task.CompletedTask;
    }

    private sealed class StubUpgradeService : IServerUpgradeService
    {
        public bool VerifyCalled { get; private set; }

        public async Task<ServerUpgradeResult> UpgradeServerAsync(
            string serverName,
            MinecraftVersion targetMinecraftVersion,
            string targetLoaderVersion,
            Func<ServerConfig, string, CancellationToken, Task<bool>> verifyServerAsync,
            IProgress<ServerUpgradeProgressReport>? progress = null,
            CancellationToken cancellationToken = default)
        {
            var config = new ServerConfig(
                ServerName.Parse(serverName),
                targetMinecraftVersion,
                LoaderKind.Fabric,
                targetLoaderVersion,
                2048);
            bool verified = await verifyServerAsync(config, "java", cancellationToken);
            VerifyCalled = true;
            return new ServerUpgradeResult(verified, verified ? "升級完成" : "驗證失敗", config);
        }
    }

    private sealed class StubRuntimeHost : IServerRuntimeHost
    {
        public event Action<string>? ServerStateChanged { add { } remove { } }
        public bool IsAnyRunning => false;
        public bool IsRunning(string serverName) => false;
        public IReadOnlyList<string> GetRunningServerNames() => [];
        public IServerRuntime GetRuntime(string serverName) => new FakeServerRuntime();
        public ValueTask DisposeAsync() => ValueTask.CompletedTask;
        public ValueTask<bool> ReleaseIdleRuntimeAsync(string serverName) => ValueTask.FromResult(true);
    }
}
