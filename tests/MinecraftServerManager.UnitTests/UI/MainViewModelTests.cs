using MinecraftServerManager.Presentation.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class MainViewModelTests : IDisposable
{
    private readonly TempDirectory _testDirTemp = new("msm_test_");
    private readonly string _testDir;

    public MainViewModelTests()
    {
        _testDir = _testDirTemp.FullName;
    }

    public void Dispose() => _testDirTemp.Dispose();

    private MainViewModel CreateIsolatedViewModel(string themeMode = "dark", NoOpUiService? uiService = null, Core.Ports.IRunningServerRegistry? registry = null)
    {
        var settings = new Infrastructure.Settings.SettingsManager(_testDir);
        settings.UpdatePreferences(p => p with { ThemeMode = themeMode });
        var deps = TestDependencies.Create(_testDir, uiService, settings: settings, runningServerRegistry: registry);
        return TestDependencies.CreateMainViewModel(deps);
    }

    [Fact]
    public void Constructor_Default_ShowsCreateServerPage()
    {
        var vm = CreateIsolatedViewModel();

        // 預設呈現建立新伺服器頁面
        Assert.NotNull(vm.CurrentPage);
        Assert.IsType<CreateServerViewModel>(vm.CurrentPage);
        Assert.Equal("建立新伺服器", vm.CurrentPage.Title);
    }

    [Theory]
    [InlineData("create", typeof(CreateServerViewModel), "建立新伺服器")]
    [InlineData("manage", typeof(ManageServerViewModel), "管理現有伺服器")]
    [InlineData("mods", typeof(ModsViewModel), "模組管理")]
    [InlineData("about_preferences", typeof(AboutPreferencesViewModel), "關於與設定")]
    public void Navigate_ValidKey_SwitchesPage(string key, Type expectedType, string expectedTitle)
    {
        var vm = CreateIsolatedViewModel();

        vm.Navigate(key);

        Assert.IsType(expectedType, vm.CurrentPage);
        Assert.Equal(expectedTitle, vm.CurrentPage.Title);
    }

    [Fact]
    public void Navigate_InvalidKey_ShowsError()
    {
        var ui = new ManualUiService();
        var vm = CreateIsolatedViewModel(uiService: ui);
        var initialPage = vm.CurrentPage;

        vm.Navigate("nonexistent_page");

        Assert.Same(initialPage, vm.CurrentPage);
        Assert.Equal(NotificationType.Error, ui.LastNotification?.Type);
        Assert.Contains("找不到頁面", ui.LastNotification?.Message);
    }

    [Fact]
    public async Task ImportServer_WhenDialogConfirmedWithoutInputs_DoesNotReportSuccess()
    {
        var ui = new ManualUiService { ImportServerResult = true };
        var vm = CreateIsolatedViewModel(uiService: ui);

        await vm.ImportServerCommand.ExecuteAsync(null);

        Assert.DoesNotContain(ui.Notifications, n => n.Type == NotificationType.Success);
    }

    [Fact]
    public async Task DisposePagesAsync_PendingPreferenceSave_Flushes()
    {
        var vm = CreateIsolatedViewModel();
        vm.Navigate("about_preferences");
        var about = Assert.IsType<AboutPreferencesViewModel>(vm.CurrentPage);
        about.BackupRetentionCount = 7;

        await vm.DisposePagesAsync();

        Assert.Equal(7, new Infrastructure.Settings.SettingsManager(_testDir).GetBackupRetentionCount());
    }

    [Theory]

    [InlineData(true, false, 0, 0)]

    [InlineData(true, true, 1, 1)]

    [InlineData(false, true, 0, 0)]

    public async Task CheckForUpdateOnStartup_AsksOnlyWhenEnabledAndUpdateAvailable(bool autoUpdate, bool hasUpdate, int expectedChecks, int expectedPrompts)

    {

        var ui = new ManualUiService { ConfirmResult = false };

        var settings = new Infrastructure.Settings.SettingsManager(_testDir);

        settings.UpdatePreferences(p => p with { AutoUpdateEnabled = autoUpdate });

        var checker = new StubUpdateChecker(new Core.Ports.UpdateCheckResult(hasUpdate, "2.3.0", "9.9.9", "t", "notes", null, null, "https://example.invalid"));

        var deps = TestDependencies.Create(_testDir, ui, settings: settings) with { UpdateChecker = checker };

        var vm = TestDependencies.CreateMainViewModel(deps);



        await vm.CheckForUpdateOnStartupAsync(TestContext.Current.CancellationToken);



        Assert.Equal(autoUpdate ? 1 : 0, checker.Calls);

        Assert.Equal(expectedPrompts, ui.ConfirmMessages.Count);

        Assert.Equal(expectedChecks, ui.ConfirmMessages.Count(m => m.Contains("9.9.9", StringComparison.Ordinal)));

        Assert.IsType<CreateServerViewModel>(vm.CurrentPage);

    }



    private sealed class StubUpdateChecker(Core.Ports.UpdateCheckResult result) : Core.Ports.IUpdateCheckerService

    {

        public int Calls { get; private set; }



        public Task<Core.Ports.UpdateCheckResult> CheckForUpdateAsync(CancellationToken cancellationToken = default)

        {

            Calls++;

            return Task.FromResult(result);

        }

    }



    private sealed class OrphanRegistry(params Core.Ports.TrackedServerProcess[] orphans) : Core.Ports.IRunningServerRegistry
    {
        public List<Core.Ports.TrackedServerProcess> Terminated { get; } = [];

        public void Record(string serverName, int pid) { }

        public void Remove(string serverName) { }

        public Task SetLiveBackupActiveAsync(string serverName, bool active) => Task.CompletedTask;

        public Task<IReadOnlyList<Core.Ports.TrackedServerProcess>> FindOrphansAsync(CancellationToken cancellationToken = default) =>
            Task.FromResult<IReadOnlyList<Core.Ports.TrackedServerProcess>>(orphans);

        public Task<bool> TerminateAsync(Core.Ports.TrackedServerProcess process, CancellationToken cancellationToken = default)
        {
            Terminated.Add(process);
            return Task.FromResult(true);
        }

        public Task FlushAsync() => Task.CompletedTask;
    }

    [Fact]
    public async Task CheckOrphanedServers_WhenNone_DoesNotAsk()
    {
        var ui = new ManualUiService();
        var vm = CreateIsolatedViewModel(uiService: ui, registry: new OrphanRegistry());

        await vm.CheckOrphanedServersOnStartupAsync(TestContext.Current.CancellationToken);

        Assert.Empty(ui.ChoiceMessages);
    }

    [Fact]
    public async Task CheckOrphanedServers_WhenUserChoosesTerminate_TerminatesAll()
    {
        var ui = new ManualUiService();
        ui.ChoiceResults.Enqueue(true);
        var registry = new OrphanRegistry(new Core.Ports.TrackedServerProcess("A", 100, 1, LiveBackupActive: false), new Core.Ports.TrackedServerProcess("B", 200, 2, LiveBackupActive: false));
        var vm = CreateIsolatedViewModel(uiService: ui, registry: registry);

        await vm.CheckOrphanedServersOnStartupAsync(TestContext.Current.CancellationToken);

        Assert.Equal(2, registry.Terminated.Count);
        Assert.Contains("PID 100", ui.ChoiceMessages[0].Message, StringComparison.Ordinal);
        Assert.Contains(ui.Notifications, static n => n.Type == NotificationType.Success);
    }

    [Fact]
    public async Task CheckOrphanedServers_InterruptedLiveBackup_AddsAutoSaveNote()
    {
        var ui = new ManualUiService();
        ui.ChoiceResults.Enqueue(false);
        var registry = new OrphanRegistry(
            new Core.Ports.TrackedServerProcess("A", 100, 1, LiveBackupActive: true),
            new Core.Ports.TrackedServerProcess("B", 200, 2, LiveBackupActive: false));
        var vm = CreateIsolatedViewModel(uiService: ui, registry: registry);

        await vm.CheckOrphanedServersOnStartupAsync(TestContext.Current.CancellationToken);

        string message = ui.ChoiceMessages[0].Message;
        Assert.Contains("「A」的備份中斷，自動存檔可能仍是關閉狀態", message, StringComparison.Ordinal);
        Assert.DoesNotContain("「B」", message, StringComparison.Ordinal);
    }

    [Fact]
    public async Task CheckOrphanedServers_WhenUserDefers_DoesNotTerminate()
    {
        var ui = new ManualUiService();
        ui.ChoiceResults.Enqueue(false);
        var registry = new OrphanRegistry(new Core.Ports.TrackedServerProcess("A", 100, 1, LiveBackupActive: false));
        var vm = CreateIsolatedViewModel(uiService: ui, registry: registry);

        await vm.CheckOrphanedServersOnStartupAsync(TestContext.Current.CancellationToken);

        Assert.Empty(registry.Terminated);
    }

    private sealed class CountingRuntimeHost : Core.Ports.IServerRuntimeHost
    {
        private readonly HashSet<string> _running = new(StringComparer.OrdinalIgnoreCase);

        public bool IsAnyRunning => _running.Count > 0;
        public int SubscriberCount => ServerStateChanged?.GetInvocationList().Length ?? 0;
        public event Action<string>? ServerStateChanged;

        public void SetRunning(string serverName, bool running)
        {
            if (running)
            {
                _running.Add(serverName);
            }
            else
            {
                _running.Remove(serverName);
            }

            ServerStateChanged?.Invoke(serverName);
        }

        public Core.Ports.IServerRuntime GetRuntime(string serverName) => new FakeServerRuntime();
        public bool IsRunning(string serverName) => _running.Contains(serverName);
        public IReadOnlyList<string> GetRunningServerNames() => [.. _running];
        public ValueTask<bool> ReleaseIdleRuntimeAsync(string serverName) => ValueTask.FromResult(!IsRunning(serverName));
        public ValueTask DisposeAsync() => ValueTask.CompletedTask;
    }

    private sealed class ManageJavaRecordingUiService : ManualUiService
    {
        public int ManageJavaOpenedCount { get; private set; }

        public override Task<bool?> ShowManageJavaAsync(ManageJavaViewModel viewModel)
        {
            ManageJavaOpenedCount++;
            return Task.FromResult<bool?>(false);
        }
    }

    [Fact]
    public async Task RunningServerCount_TracksHostEventsAndUnsubscribesOnDispose()
    {
        var host = new CountingRuntimeHost();
        var settings = new Infrastructure.Settings.SettingsManager(_testDir);
        var deps = TestDependencies.Create(_testDir, new ManualUiService(), settings: settings, runtimeHost: host);
        var vm = TestDependencies.CreateMainViewModel(deps);

        Assert.Equal(0, vm.RunningServerCount);
        Assert.False(vm.HasRunningServers);
        Assert.Equal(1, host.SubscriberCount);

        host.SetRunning("Alpha", true);
        Assert.Equal(1, vm.RunningServerCount);
        Assert.True(vm.HasRunningServers);

        host.SetRunning("Beta", true);
        Assert.Equal(2, vm.RunningServerCount);

        host.SetRunning("Alpha", false);
        Assert.Equal(1, vm.RunningServerCount);

        await vm.DisposePagesAsync();
        Assert.Equal(0, host.SubscriberCount);
    }

    [Fact]
    public async Task OpenManageJavaCommand_OpensManageJavaDialog()
    {
        var ui = new ManageJavaRecordingUiService();
        var vm = CreateIsolatedViewModel(uiService: ui);

        await vm.OpenManageJavaCommand.ExecuteAsync(null);

        Assert.Equal(1, ui.ManageJavaOpenedCount);
    }
}
