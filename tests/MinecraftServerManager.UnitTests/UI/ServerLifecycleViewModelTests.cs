using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;
using MinecraftServerManager.Presentation.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class ServerLifecycleViewModelTests : IDisposable
{
    private readonly TempDirectory _temp = new("msm-lifecycle-vm-");

    public void Dispose() => _temp.Dispose();

    [Fact]
    public async Task StartServerByNameAsync_AlreadyRunning_BlocksSecondStart()
    {
        var ui = new ManualUiService();
        var host = new FakeServerRuntimeHost();
        var deps = TestDependencies.Create(_temp.FullName, ui, runtimeHost: host, javaDetector: new FixedJavaRuntimeDetector(21), javaRequirementService: new FixedJavaRequirementService(21));
        using var page = TestDependencies.CreateManagePage(deps);

        var created = await deps.ServerManager.CreateServerAsync(
            ServerCreationPlan.Create(
                ServerName.Parse("RunningSrv"),
                MinecraftVersion.Parse("1.21.4"),
                LoaderKind.Paper,
                memoryMaxMb: 2048),
            cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(created.Completed);

        host.GetFake("RunningSrv").IsRunning = true;

        bool started = await page.Lifecycle.StartServerByNameAsync("RunningSrv");

        Assert.False(started);
        Assert.Contains(ui.Notifications, static n => n.Type == NotificationType.Warning && n.Message.Contains("執行中", StringComparison.Ordinal));
    }

    [Fact]
    public async Task StartServerByNameAsync_UnknownServer_WarnsAndReturnsFalse()
    {
        var ui = new ManualUiService();
        var deps = TestDependencies.Create(_temp.FullName, ui);
        using var page = TestDependencies.CreateManagePage(deps);

        bool started = await page.Lifecycle.StartServerByNameAsync("NonExistentServer");

        Assert.False(started);
        Assert.Contains(ui.Notifications, static n => n.Message.Contains("找不到伺服器", StringComparison.Ordinal));
    }

    [Fact]
    public async Task MonitorServerAsync_OpenTwice_BringsExistingWindowToFront()
    {
        var ui = new MonitorTrackingUiService();
        var host = new FakeServerRuntimeHost();
        var deps = TestDependencies.Create(_temp.FullName, ui, runtimeHost: host);
        using var page = TestDependencies.CreateManagePage(deps);

        var created = await deps.ServerManager.CreateServerAsync(
            ServerCreationPlan.Create(
                ServerName.Parse("MonitorSrv"),
                MinecraftVersion.Parse("1.21.4"),
                LoaderKind.Paper,
                memoryMaxMb: 2048),
            cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(created.Completed);
        await page.List.RefreshAndSelectServerAsync("MonitorSrv");

        page.Lifecycle.MonitorServerCommand.Execute(null);
        page.Lifecycle.MonitorServerCommand.Execute(null);

        var window = Assert.Single(ui.OpenedMonitors);
        Assert.Equal(1, window.BringToFrontCount);
    }

    private sealed class MonitorTrackingUiService : ManualUiService
    {
        public List<TrackingMonitorWindow> OpenedMonitors { get; } = [];

        public override IMonitorWindow OpenServerMonitor(ServerMonitorViewModel viewModel)
        {
            var window = new TrackingMonitorWindow();
            OpenedMonitors.Add(window);
            return window;
        }
    }

    private sealed class TrackingMonitorWindow : IMonitorWindow
    {
        public bool IsOpen { get; private set; } = true;
        public int BringToFrontCount { get; private set; }
        public event Action? Closed;
        public void BringToFront() => BringToFrontCount++;
        public void Close()
        {
            IsOpen = false;
            Closed?.Invoke();
        }
    }
}
