using System.Text;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Servers;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Servers;
using MinecraftServerManager.Presentation.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class ServerMonitorViewModelTests : IDisposable
{
    private readonly TempDirectory _tempRootTemp = new("msm-monitor-test-");
    private readonly string _tempRoot;
    private readonly string _tempServerDir;
    private readonly FakeServerRuntime _runtime;
    private readonly ServerLogReader _logReader = new();
    private readonly ServerPropertiesStore _propertiesStore;
    private readonly LocalFileSystem _fileSystem = new();
    private readonly RecordingLauncher _launcher = new();

    public ServerMonitorViewModelTests()
    {
        _tempRoot = _tempRootTemp.FullName;
        _tempServerDir = Path.Combine(_tempRoot, "TestServer");
        Directory.CreateDirectory(_tempServerDir);
        _propertiesStore = new ServerPropertiesStore(_tempRoot);
        _runtime = new FakeServerRuntime();
        var host = new FakeServerRuntimeHost();
        host.Add("TestServer", _runtime);
        StopCoordinator = TestStopCoordinators.Create(NoOpUiService.Instance, host);
    }

    private ServerStopCoordinator StopCoordinator { get; }

    public void Dispose() => _tempRootTemp.Dispose();

    [Theory]
    [InlineData("[12:00:00] [Server thread/INFO]: Steve joined the game", "Steve")]
    [InlineData("[12:00:00] [Server thread/INFO] [minecraft/MinecraftServer]: Steve joined the game", "Steve")]
    [InlineData("[12:00:00] [Server thread/INFO]: .Steve joined the game", ".Steve")]
    public void PlayerJoin_RealLogFormats_AreRecognized(string line, string expectedPlayer)
    {
        using var vm = CreateMonitor();

        _runtime.RaiseOutputLine(line);

        Assert.Equal([expectedPlayer], vm.OnlinePlayers.ToArray());
    }

    [Theory]
    [InlineData("[12:00:00] [Server thread/INFO]: <Alice> hi: Bob joined the game")]
    [InlineData("[12:00:00] [Server thread/INFO]: <Alice> ]: Bob joined the game")]
    [InlineData("[12:00:00] [Server thread/INFO]: <Alice> ]: Bob left the game")]
    public void OutputLine_SpoofedJoinChat_KeepsOnlinePlayers(string line)
    {
        using var vm = CreateMonitor();

        _runtime.RaiseOutputLine(line);

        Assert.Empty(vm.OnlinePlayers);
    }

    [Fact]
    public void OutputLine_SpoofedPlayerCount_KeepsCount()
    {
        using var vm = CreateMonitor();
        _runtime.RaiseOutputLine("[12:00:00] [Server thread/INFO]: There are 1 of a max of 20 players online: Steve");
        Assert.Equal("1 / 20", vm.OnlinePlayersText);

        _runtime.RaiseOutputLine("[12:00:01] [Server thread/INFO]: <Alice> There are 9 of a max of 20 players online: Bob");

        Assert.Equal("1 / 20", vm.OnlinePlayersText);
        Assert.Equal(["Steve"], vm.OnlinePlayers.ToArray());
    }

    [Theory]
    [InlineData(0, 0, 5, "00:00:05")]
    [InlineData(25, 3, 9, "25:03:09")]
    [InlineData(100, 59, 59, "100:59:59")]
    public void FormatUptime_Over24Hours_DoesNotWrap(int hours, int minutes, int seconds, string expected) =>
        Assert.Equal(expected, ServerMonitorViewModel.FormatUptime(new TimeSpan(hours, minutes, seconds)));

    [Fact]
    public void PlayerJoinLeave_CaseInsensitive_UpdatesCountWithMaxPlayers()
    {
        using var vm = CreateMonitor();
        _runtime.RaiseOutputLine("[12:00:00] [Server thread/INFO]: There are 0 of a max of 50 players online:");

        _runtime.RaiseOutputLine("[12:00:01] [Server thread/INFO]: Steve joined the game");
        _runtime.RaiseOutputLine("[12:00:02] [Server thread/INFO]: steve joined the game");
        Assert.Equal("1 / 50", vm.OnlinePlayersText);

        _runtime.RaiseOutputLine("[12:00:03] [Server thread/INFO]: STEVE left the game");
        Assert.Empty(vm.OnlinePlayers);
        Assert.Equal("0 / 50", vm.OnlinePlayersText);
    }

    [Fact]
    public void Commands_ServerStopped_AreDisabled()
    {
        _runtime.IsRunning = false;
        using var vm = CreateMonitor();

        Assert.False(vm.SendCommandCommand.CanExecute(null));
        Assert.False(vm.ForceKillCommand.CanExecute(null));
    }

    [Fact]
    public void OutputLine_AfterDispose_IsIgnored()
    {
        var vm = CreateMonitor();
        vm.Dispose();

        _runtime.RaiseOutputLine("[12:00:00] [Server thread/INFO]: Steve joined the game");

        Assert.Empty(vm.OnlinePlayers);
    }

    private ServerMonitorViewModel CreateMonitor(NoOpUiService? uiService = null, IServerRuntime? runtime = null)
    {
        var ui = uiService ?? NoOpUiService.Instance;
        return new(
            runtime ?? _runtime,
            _logReader,
            _propertiesStore,
            "TestServer",
            ui,
            ui,
            ui,
            _tempServerDir,
            string.Empty,
            StopCoordinator,
            static () => Task.CompletedTask,
            _fileSystem,
            _launcher);
    }

    [Fact]
    public async Task StopServerCommand_Running_StopsGracefullyViaCoordinator()
    {
        _runtime.IsRunning = true;
        _runtime.WaitResults.Enqueue(new ProcessExitResult(0, false));
        using var vm = CreateMonitor();

        await vm.StopServerCommand.ExecuteAsync(null);

        Assert.Equal(["stop"], _runtime.SentCommands);
        Assert.Equal(0, _runtime.StopCount);
    }

    [Fact]
    public void NavigateHistory_WithoutSentCommands_ReturnsNullAndKeepsText()
    {
        using var vm = CreateMonitor();
        vm.CommandText = "draft";

        Assert.Null(vm.NavigateHistory(previous: true));
        Assert.Null(vm.NavigateHistory(previous: false));
        Assert.Equal("draft", vm.CommandText);
    }

    [Fact]
    public async Task NavigateHistory_SentCommands_BrowsesAndRestoresDraft()
    {
        _runtime.IsRunning = true;
        using var vm = CreateMonitor();

        foreach (string command in (string[])["list", "say hi", "say hi", "  op Steve  "])
        {
            vm.CommandText = command;
            await vm.SendCommandAsync();
        }

        Assert.Equal(string.Empty, vm.CommandText);
        vm.CommandText = "draft";

        // 往上：由最新往最舊，連續重複的指令只記一次，到頂後停在最舊一筆
        Assert.Equal("op Steve", vm.NavigateHistory(previous: true));
        Assert.Equal("say hi", vm.NavigateHistory(previous: true));
        Assert.Equal("list", vm.NavigateHistory(previous: true));
        Assert.Equal("list", vm.NavigateHistory(previous: true));

        // 往下：回到最新後再往下還原草稿，之後維持草稿
        Assert.Equal("say hi", vm.NavigateHistory(previous: false));
        Assert.Equal("op Steve", vm.NavigateHistory(previous: false));
        Assert.Equal("draft", vm.NavigateHistory(previous: false));
        Assert.Equal("draft", vm.NavigateHistory(previous: false));

        // 送出新指令後從最新一筆重新開始
        vm.CommandText = "stop";
        await vm.SendCommandAsync();
        Assert.Equal("stop", vm.NavigateHistory(previous: true));
    }

    [Fact]
    public void ParsesPlayerList_DifferentCoreFormats_UpdatesCountAndPlayerList()
    {
        using var vm = CreateMonitor();

        // 格式 1: Vanilla / Paper 繁複格式: There are 2 of a max of 20 players online: Steve, Alex
        _runtime.RaiseOutputLine("[12:00:00 INFO]: There are 2 of a max of 20 players online: Steve, Alex");

        Assert.Equal("2 / 20", vm.OnlinePlayersText);
        Assert.Equal(2, vm.OnlinePlayers.Count);
        Assert.Contains("Steve", vm.OnlinePlayers);
        Assert.Contains("Alex", vm.OnlinePlayers);
        Assert.False(vm.HasNoOnlinePlayers);

        // 格式 2: 簡短斜線格式: There are 1/20 players online: Steve
        _runtime.RaiseOutputLine("[12:01:00 INFO]: There are 1/20 players online: Steve");

        Assert.Equal("1 / 20", vm.OnlinePlayersText);
        Assert.Single(vm.OnlinePlayers);
        Assert.Contains("Steve", vm.OnlinePlayers);

        // 格式 3: 0 人線上: There are 0 of a max 20 players online:
        _runtime.RaiseOutputLine("[12:02:00 INFO]: There are 0 of a max 20 players online:");

        Assert.Equal("0 / 20", vm.OnlinePlayersText);
        Assert.Empty(vm.OnlinePlayers);
        Assert.True(vm.HasNoOnlinePlayers);
    }

    [Fact]
    public void OutputLine_PlayerJoinAndLeave_UpdatesOnlinePlayers()
    {
        using var vm = CreateMonitor();

        _runtime.RaiseOutputLine("[12:00:00 INFO]: PlayerOne joined the game");
        Assert.Single(vm.OnlinePlayers);
        Assert.Contains("PlayerOne", vm.OnlinePlayers);

        _runtime.RaiseOutputLine("[12:01:00 INFO]: PlayerTwo joined the game");
        Assert.Equal(2, vm.OnlinePlayers.Count);
        Assert.Contains("PlayerTwo", vm.OnlinePlayers);

        _runtime.RaiseOutputLine("[12:02:00 INFO]: PlayerOne left the game");
        Assert.Single(vm.OnlinePlayers);
        Assert.DoesNotContain("PlayerOne", vm.OnlinePlayers);
        Assert.Contains("PlayerTwo", vm.OnlinePlayers);
    }

    [Fact]
    public async Task Constructor_ExistingLog_LoadsHistory()
    {
        string logsDir = Path.Combine(_tempServerDir, "logs");
        Directory.CreateDirectory(logsDir);
        string logFile = Path.Combine(logsDir, "latest.log");

        var utf8NoBom = new UTF8Encoding(false);
        File.WriteAllLines(logFile, ["Line 1", "Line 2", "Line 3", "Line 4", "Line 5"], utf8NoBom);

        using var vm = CreateMonitor();

        // 歷史紀錄於背景載入
        await TestWait.UntilAsync(() => vm.Logs.Count >= 5, "歷史日誌載入");

        Assert.Equal(5, vm.Logs.Count);
        Assert.Equal("Line 1", vm.Logs[0].Text);
        Assert.Equal("Line 5", vm.Logs[4].Text);
    }

    [Fact]
    public async Task ServerReady_ReadsPropertiesUnderConcurrentAccess_ShowsNotification()
    {
        string propsPath = Path.Combine(_tempServerDir, "server.properties");
        File.WriteAllText(propsPath, "server-port=25577\nserver-ip=127.0.0.1\n");

        // 模擬外部行程（例如 Minecraft Java 伺服器）正以可讀可寫並行模式開啟該檔案
        using var lockingStream = new FileStream(propsPath, FileMode.Open, FileAccess.ReadWrite, FileShare.ReadWrite);

        var mockUi = new ManualUiService();
        _runtime.IsRunning = true;
        _runtime.IsReady = false;
        using var vm = CreateMonitor(mockUi);

        _runtime.RaiseReady();

        await TestWait.UntilAsync(() => mockUi.LastNotification is not null, "就緒通知");

        Assert.NotNull(mockUi.LastNotification);
        Assert.Contains("25577", mockUi.LastNotification.Value.Message);
        Assert.Contains("127.0.0.1", mockUi.LastNotification.Value.Message);
    }

    [Fact]
    public void OutputLine_Burst_TrimsDisplayedLogsToLowWatermark()
    {
        var mockUi = new ManualUiService();
        _runtime.IsRunning = true;
        using var vm = CreateMonitor(mockUi);

        for (int i = 0; i < 6000; i++)
        {
            _runtime.RaiseOutputLine($"line-{i}");
        }

        mockUi.TickRunningTimers();

        Assert.Equal(1800, vm.Logs.Count);
        Assert.Equal("line-4200", vm.Logs[0].Text);
        Assert.Equal("line-5999", vm.Logs[^1].Text);
    }

    [Theory]
    [InlineData("[系統] 伺服器已就緒", ConsoleLogLevel.System, "ConsoleSystemBrush")]
    [InlineData(">>> 正在啟動伺服器...", ConsoleLogLevel.System, "ConsoleSystemBrush")]
    [InlineData("[12:00:00] [Server thread/ERROR]: Failed to start", ConsoleLogLevel.Error, "ConsoleErrorBrush")]
    [InlineData("[12:00:00 ERROR]: Critical failure", ConsoleLogLevel.Error, "ConsoleErrorBrush")]
    [InlineData("2026-11-26 ERROR failed", ConsoleLogLevel.Error, "ConsoleErrorBrush")]
    [InlineData("java.lang.IllegalStateException: crash", ConsoleLogLevel.Error, "ConsoleErrorBrush")]
    [InlineData("[STDERR] Native crash", ConsoleLogLevel.Error, "ConsoleErrorBrush")]
    [InlineData("[12:00:00] [Server thread/WARN]: Low memory", ConsoleLogLevel.Warn, "ConsoleWarnBrush")]
    [InlineData("[12:00:00 WARN]: Deprecated flag", ConsoleLogLevel.Warn, "ConsoleWarnBrush")]
    [InlineData("2026-11-26 WARN something", ConsoleLogLevel.Warn, "ConsoleWarnBrush")]
    [InlineData("[12:00:00] [Server thread/INFO]: Done (1.2s)!", ConsoleLogLevel.Info, "ConsoleForegroundBrush")]
    public void ConsoleLogEntry_Parse_DetectsLevelAndBrushKey(string line, ConsoleLogLevel expectedLevel, string expectedBrushKey)
    {
        var entry = ConsoleLogEntry.Parse(line);

        Assert.Equal(expectedLevel, entry.Level);
        Assert.Equal(expectedBrushKey, entry.ForegroundResourceKey);
        Assert.Equal(line, entry.ToString());
    }

    [Fact]
    public void LogFiltering_SearchAndLevel_FiltersAndAvoidsUnmatchedCollectionNotifications()
    {
        var mockUi = new ManualUiService();
        _runtime.IsRunning = true;
        using var vm = CreateMonitor(mockUi);

        Assert.Equal(["全部", "資訊", "警告", "錯誤"], vm.LogLevelFilters);

        _runtime.RaiseOutputLine("[12:00:00] [Server thread/INFO]: Server started");
        _runtime.RaiseOutputLine("[12:00:01] [Server thread/WARN]: Can't keep up");
        _runtime.RaiseOutputLine("[12:00:02] [Server thread/ERROR]: Plugin crash");
        _runtime.RaiseOutputLine("[系統] 監控開始");
        mockUi.TickRunningTimers();

        Assert.Equal(4, vm.Logs.Count);

        vm.SelectedLogLevelFilter = "錯誤";
        Assert.Single(vm.Logs);
        Assert.Equal(ConsoleLogLevel.Error, vm.Logs[0].Level);

        int notificationCount = 0;
        vm.Logs.CollectionChanged += (_, _) => notificationCount++;

        // 不符合目前篩選條件的輸出不應觸發集合變更通知（避免不必要自動捲動）
        _runtime.RaiseOutputLine("[12:00:03] [Server thread/INFO]: Unrelated info");
        mockUi.TickRunningTimers();
        Assert.Equal(0, notificationCount);
        Assert.Single(vm.Logs);

        // 符合篩選條件的輸出應增量加入並觸發通知
        _runtime.RaiseOutputLine("[12:00:04] [Server thread/ERROR]: Second error");
        mockUi.TickRunningTimers();
        Assert.True(notificationCount > 0);
        Assert.Equal(2, vm.Logs.Count);

        vm.SelectedLogLevelFilter = "警告";
        Assert.Single(vm.Logs);
        Assert.Contains("Can't keep up", vm.Logs[0].Text);

        vm.SelectedLogLevelFilter = null!;
        Assert.Equal("全部", vm.SelectedLogLevelFilter);
        Assert.Equal(6, vm.Logs.Count);

        vm.LogSearchText = "crash";
        Assert.Equal(6, vm.Logs.Count);
        mockUi.TickRunningTimers();
        Assert.Single(vm.Logs);
        Assert.Contains("Plugin crash", vm.Logs[0].Text);

        vm.LogSearchText = string.Empty;
        mockUi.TickRunningTimers();
        Assert.Equal(6, vm.Logs.Count);
    }

    [Fact]
    public void LogFontSize_ZoomCommandsAndClamp_RespectsBounds()
    {
        using var vm = CreateMonitor();

        Assert.Equal(ServerMonitorViewModel.DefaultLogFontSize, vm.LogFontSize);
        Assert.True(vm.ZoomInLogsCommand.CanExecute(null));
        Assert.True(vm.ZoomOutLogsCommand.CanExecute(null));

        for (int i = 0; i < 20; i++)
        {
            vm.ZoomInLogsCommand.Execute(null);
        }

        Assert.Equal(ServerMonitorViewModel.MaxLogFontSize, vm.LogFontSize);
        Assert.False(vm.ZoomInLogsCommand.CanExecute(null));

        for (int i = 0; i < 20; i++)
        {
            vm.ZoomOutLogsCommand.Execute(null);
        }

        Assert.Equal(ServerMonitorViewModel.MinLogFontSize, vm.LogFontSize);
        Assert.False(vm.ZoomOutLogsCommand.CanExecute(null));

        vm.LogFontSize = 99;
        Assert.Equal(ServerMonitorViewModel.MaxLogFontSize, vm.LogFontSize);

        vm.LogFontSize = 1;
        Assert.Equal(ServerMonitorViewModel.MinLogFontSize, vm.LogFontSize);
    }

    [Fact]
    public async Task CrashReport_HistoryAndAbnormalExit_DetectsLatestAndOpensWithLauncher()
    {
        string crashDir = Path.Combine(_tempServerDir, ServerDefaults.CrashReportsDirectoryName);
        Directory.CreateDirectory(crashDir);
        string olderCrash = Path.Combine(crashDir, "crash-2026-01-01.txt");
        string newerCrash = Path.Combine(crashDir, "crash-2026-01-02.txt");
        await File.WriteAllTextAsync(olderCrash, "old crash", TestContext.Current.CancellationToken);
        await File.WriteAllTextAsync(newerCrash, "new crash", TestContext.Current.CancellationToken);
        File.SetLastWriteTimeUtc(olderCrash, new DateTime(2026, 1, 1, 0, 0, 0, DateTimeKind.Utc));
        File.SetLastWriteTimeUtc(newerCrash, new DateTime(2026, 1, 2, 0, 0, 0, DateTimeKind.Utc));

        var runtime = new TrackingRuntime();
        var mockUi = new ManualUiService();
        using var vm = CreateMonitor(mockUi, runtime);

        await TestWait.UntilAsync(() => vm.HasCrashReport, "歷史崩潰報告偵測");
        Assert.Equal(Path.GetFullPath(newerCrash), vm.LatestCrashReportPath);

        vm.OpenCrashReportCommand.Execute(null);
        Assert.Equal([Path.GetFullPath(newerCrash)], _launcher.OpenedFiles);

        // 再次啟動後清除舊崩潰提示；異常結束後偵測最新報告
        runtime.IsRunning = true;
        runtime.RaiseStarted(5678);
        Assert.False(vm.HasCrashReport);

        string latestCrash = Path.Combine(crashDir, "crash-2026-01-03.txt");
        await File.WriteAllTextAsync(latestCrash, "latest crash", TestContext.Current.CancellationToken);
        File.SetLastWriteTimeUtc(latestCrash, new DateTime(2026, 1, 3, 0, 0, 0, DateTimeKind.Utc));

        runtime.IsRunning = false;
        runtime.RaiseExited(1);

        await TestWait.UntilAsync(() => vm.LatestCrashReportPath == Path.GetFullPath(latestCrash), "異常結束崩潰報告偵測");
        Assert.True(vm.HasCrashReport);
    }

    [Fact]
    public async Task QuickCommandsAndPlayerActions_Running_SendsCommandsAndConfirmsDangerousActions()
    {
        var mockUi = new ManualUiService();
        _runtime.IsRunning = true;
        using var vm = CreateMonitor(mockUi);

        await vm.ExecuteQuickCommandCommand.ExecuteAsync("list");
        await vm.ExecuteQuickCommandCommand.ExecuteAsync("save-all");
        await vm.ExecuteQuickCommandCommand.ExecuteAsync("whitelist reload");
        Assert.Equal(["list", "save-all", "whitelist reload"], _runtime.SentCommands);

        vm.SelectedPlayer = "Steve";
        Assert.True(vm.CopySelectedPlayerNameCommand.CanExecute(null));
        Assert.True(vm.OpSelectedPlayerCommand.CanExecute(null));
        Assert.True(vm.KickSelectedPlayerCommand.CanExecute(null));
        Assert.True(vm.BanSelectedPlayerCommand.CanExecute(null));

        await vm.OpSelectedPlayerCommand.ExecuteAsync(null);
        await vm.DeopSelectedPlayerCommand.ExecuteAsync(null);
        Assert.Contains("op Steve", _runtime.SentCommands);
        Assert.Contains("deop Steve", _runtime.SentCommands);

        mockUi.ConfirmResult = false;
        await vm.KickSelectedPlayerCommand.ExecuteAsync(null);
        Assert.DoesNotContain("kick Steve", _runtime.SentCommands);

        mockUi.ConfirmResult = true;
        await vm.KickSelectedPlayerCommand.ExecuteAsync(null);
        await vm.BanSelectedPlayerCommand.ExecuteAsync(null);
        Assert.Contains("kick Steve", _runtime.SentCommands);
        Assert.Contains("ban Steve", _runtime.SentCommands);
    }

    [Fact]
    public async Task SetWindowActive_BackgroundThrottling_SwitchesTimersAndRefreshesOnRestore()
    {
        var ui = new TimerRecordingUiService();
        var runtime = new TrackingRuntime
        {
            IsRunning = true,
            StartedTimestamp = System.Diagnostics.Stopwatch.GetTimestamp(),
            WorkingSet64 = 256L * 1024 * 1024,
        };
        using var vm = CreateMonitor(ui, runtime);

        // 建立順序：排出 100 ms、統計 1 秒、統計 5 秒、背景排出 1 秒、搜尋防彈跳
        var activeFlush = ui.RecordedTimers[0].Timer;
        var activeTimer = ui.RecordedTimers[1].Timer;
        var inactiveTimer = ui.RecordedTimers[2].Timer;
        var inactiveFlush = ui.RecordedTimers[3].Timer;
        Assert.Equal(TimeSpan.FromMilliseconds(100), ui.RecordedTimers[0].Interval);
        Assert.Equal(TimeSpan.FromSeconds(5), ui.RecordedTimers[2].Interval);
        Assert.Equal(TimeSpan.FromSeconds(1), ui.RecordedTimers[3].Interval);

        Assert.True(vm.IsWindowActive);
        Assert.True(activeTimer.IsRunning);
        Assert.False(inactiveTimer.IsRunning);
        // 尚無待排出日誌時，日誌計時器保持停止（閒置零喚醒）
        Assert.False(activeFlush.IsRunning);
        Assert.False(inactiveFlush.IsRunning);

        // 有新日誌進入時自動啟動對應前景／背景排出計時器
        runtime.RaiseOutputLine("[12:00:00] [Server thread/INFO]: Hello");
        Assert.True(activeFlush.IsRunning);
        Assert.False(inactiveFlush.IsRunning);

        vm.SetWindowActive(false);
        Assert.False(vm.IsWindowActive);
        Assert.False(activeTimer.IsRunning);
        Assert.True(inactiveTimer.IsRunning);
        Assert.False(activeFlush.IsRunning);
        Assert.True(inactiveFlush.IsRunning);

        runtime.WorkingSet64 = 512L * 1024 * 1024;
        vm.SetWindowActive(true);
        Assert.True(vm.IsWindowActive);
        Assert.True(activeTimer.IsRunning);
        Assert.False(inactiveTimer.IsRunning);
        Assert.Single(vm.Logs);
        // 下一次空 tick 後自動停表，不再空轉
        activeFlush.Tick();
        Assert.False(activeFlush.IsRunning);
        Assert.False(inactiveFlush.IsRunning);

        // 新日誌再次進來時自動重啟並成功排出
        runtime.RaiseOutputLine("[12:00:01] [Server thread/INFO]: Wake again");
        Assert.True(activeFlush.IsRunning);
        activeFlush.Tick();
        Assert.Equal(2, vm.Logs.Count);

        // 工作集於背景取得後回 UI 更新
        var deadline = DateTime.UtcNow.AddSeconds(5);
        while (!vm.MemoryUsageText.Contains("512", StringComparison.Ordinal) && DateTime.UtcNow < deadline)
        {
            await Task.Delay(10, TestContext.Current.CancellationToken);
        }

        Assert.Contains("512", vm.MemoryUsageText);
    }

    private sealed class TimerRecordingUiService : ManualUiService
    {
        public List<(TimeSpan Interval, TrackingTimer Timer)> RecordedTimers { get; } = [];

        public override IUiTimer CreateUiTimer(TimeSpan interval, Action tick)
        {
            var timer = new TrackingTimer(tick);
            RecordedTimers.Add((interval, timer));
            return timer;
        }

        public sealed class TrackingTimer(Action tick) : IUiTimer
        {
            public bool IsRunning { get; private set; }

            public void StartTimer() => IsRunning = true;

            public void StopTimer() => IsRunning = false;

            public void Dispose() => IsRunning = false;

            public void Tick() => tick();
        }
    }

    private sealed class TrackingRuntime : IServerRuntime
    {
        public int Pid => 1234;
        public long? StartedTimestamp { get; set; }
        public int? ExitCode => null;
        public bool IsRunning { get; set; }
        public bool IsReady { get; set; }
        public long? WorkingSet64 { get; set; }

        public event Action<string>? OutputLineReceived;
        public event Action<int>? ServerExited;
        public event Action? ServerReady { add { } remove { } }
        public event Action<int>? ServerStarted;

        public void RaiseOutputLine(string line) => OutputLineReceived?.Invoke(line);
        public void RaiseStarted(int pid) => ServerStarted?.Invoke(pid);
        public void RaiseExited(int exitCode) => ServerExited?.Invoke(exitCode);

        public Task StartAsync(ServerLaunchPlan plan, CancellationToken cancellationToken = default)
        {
            _ = plan;
            _ = cancellationToken;
            return Task.CompletedTask;
        }

        public Task<bool> SendCommandAsync(string command, CancellationToken cancellationToken = default)
        {
            _ = command;
            _ = cancellationToken;
            return Task.FromResult(true);
        }

        public Task<ProcessExitResult> StopAsync(TimeSpan gracefulTimeout, CancellationToken cancellationToken = default)
        {
            _ = gracefulTimeout;
            _ = cancellationToken;
            return Task.FromResult(new ProcessExitResult(0, false));
        }

        public Task<ProcessExitResult?> WaitForExitAsync(TimeSpan timeout, CancellationToken cancellationToken = default)
        {
            _ = timeout;
            _ = cancellationToken;
            return Task.FromResult<ProcessExitResult?>(null);
        }

        public ValueTask DisposeAsync() => ValueTask.CompletedTask;

        public long? GetWorkingSet64() => WorkingSet64;
    }
}
