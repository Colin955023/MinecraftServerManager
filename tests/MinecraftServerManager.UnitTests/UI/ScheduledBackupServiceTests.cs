using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;
using MinecraftServerManager.Infrastructure.Servers;
using MinecraftServerManager.Presentation.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class ScheduledBackupServiceTests : IAsyncDisposable
{
    private readonly TempDirectory _rootTemp = new("msm-sched-root-");
    private readonly TempDirectory _backupTemp = new("msm-sched-bak-");
    private readonly ManualTimerProvider _time = new();
    private readonly FakeServerRuntimeHost _host = new();
    private readonly ManualUiService _ui = new();

    public async ValueTask DisposeAsync()
    {
        await _host.DisposeAsync();
        _backupTemp.Dispose();
        _rootTemp.Dispose();
    }

    private (ScheduledBackupService Service, ServerManager Manager, ServerBackupService Backups) CreateService(int retentionCount = 10)
    {
        var manager = TestServerManagers.Create(_rootTemp.FullName);
        var backups = new ServerBackupService(_rootTemp.FullName, () => retentionCount, _time);
        var live = new LiveBackupCoordinator(_ui, backups, _host, NoOp.Create<IRunningServerRegistry>(), _time);
        var service = new ScheduledBackupService(_time, _host, live, manager, backups, _ui);
        return (service, manager, backups);
    }

    private static async Task<ServerConfig> CreateServerAsync(ServerManager manager, string name, string backupPath, int intervalHours)
    {
        var created = await manager.CreateServerAsync(ServerCreationPlan.Create(
            name: ServerName.Parse(name),
            minecraftVersion: MinecraftVersion.Parse("1.21.4"),
            loaderType: LoaderKind.Vanilla,
            memoryMaxMb: 1024), cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(created.Completed);
        var updated = created.Config!.WithBackupPath(backupPath).WithBackupInterval(intervalHours);
        var res = await manager.UpdateServerAsync(updated, TestContext.Current.CancellationToken);
        Assert.True(res.Success);
        return updated;
    }

    private FakeServerRuntime StartReadyServer(string name)
    {
        var runtime = _host.GetFake(name);
        runtime.IsRunning = true;
        runtime.IsReady = true;
        runtime.CommandReceived = command =>
        {
            if (command == "save-all flush")
            {
                runtime.RaiseOutputLine("[Server thread/INFO]: Saved the game");
            }
        };
        _host.RaiseStateChanged(name);
        return runtime;
    }

    [Theory]
    [InlineData(-1)]
    [InlineData(2)]
    [InlineData(5)]
    [InlineData(48)]
    public void ServerConfig_InvalidBackupInterval_Throws(int invalidHours)
    {
        Assert.Throws<ArgumentOutOfRangeException>(() => new ServerConfig(
            ServerName.Parse("Bad"),
            MinecraftVersion.Parse("1.21.4"),
            LoaderKind.Vanilla,
            "1.21.4",
            1024,
            null,
            _rootTemp.FullName,
            backupIntervalHours: invalidHours));
    }

    [Fact]
    public async Task ScheduledBackup_AdvancesClock_CreatesBackupAndPrunesByRetention()
    {
        var (service, manager, _) = CreateService(retentionCount: 1);
        await using (service)
        {
            await CreateServerAsync(manager, "Auto", _backupTemp.FullName, intervalHours: 1);
            var runtime = StartReadyServer("Auto");

            await TestWait.UntilAsync(() => service.GetNextScheduledBackupUtc("Auto") is not null, "排程已建立");

            _time.Advance(TimeSpan.FromHours(1));
            await TestWait.UntilAsync(() => runtime.SentCommands.Any(static c => c == "save-on"), "第一次排程備份完成");
            Assert.Single(Directory.EnumerateFiles(_backupTemp.FullName, "backup-Auto-*.zip"));

            // 第二次排程備份後應依保留份數 1 自動清理最舊份
            _time.Advance(TimeSpan.FromHours(1));
            await TestWait.UntilAsync(() => runtime.SentCommands.Count(static c => c == "save-on") >= 2, "第二次排程備份完成");
            Assert.Single(Directory.EnumerateFiles(_backupTemp.FullName, "backup-Auto-*.zip"));
        }
    }

    [Fact]
    public async Task ScheduledBackup_ServerStopped_CancelsAndDoesNotTrigger()
    {
        var (service, manager, _) = CreateService();
        await using (service)
        {
            await CreateServerAsync(manager, "StopMe", _backupTemp.FullName, intervalHours: 1);
            var runtime = StartReadyServer("StopMe");
            await TestWait.UntilAsync(() => service.GetNextScheduledBackupUtc("StopMe") is not null, "排程已建立");

            runtime.IsRunning = false;
            runtime.IsReady = false;
            _host.RaiseStateChanged("StopMe");
            await TestWait.UntilAsync(() => service.GetNextScheduledBackupUtc("StopMe") is null, "排程已取消");

            _time.Advance(TimeSpan.FromHours(3));
            Assert.Empty(Directory.EnumerateFiles(_backupTemp.FullName, "*.zip"));
        }
    }

    [Fact]
    public async Task ScheduledBackup_MissingBackupPath_SkipsAndWarnsOnlyOncePerRun()
    {
        var (service, manager, _) = CreateService();
        await using (service)
        {
            await CreateServerAsync(manager, "NoDir", string.Empty, intervalHours: 1);
            StartReadyServer("NoDir");
            await TestWait.UntilAsync(() => service.GetNextScheduledBackupUtc("NoDir") is not null, "排程已建立");

            _time.Advance(TimeSpan.FromHours(1));
            await TestWait.UntilAsync(() => _ui.Notifications.Count == 1, "第一次略過提示");

            // 迴圈逐次執行：第三次 tick 的排程事件必於第二次略過處理完成後才觸發
            int ticks = 0;
            service.ScheduleChanged += (name, _) =>
            {
                if (name == "NoDir")
                {
                    Interlocked.Increment(ref ticks);
                }
            };
            _time.Advance(TimeSpan.FromHours(1));
            _time.Advance(TimeSpan.FromHours(1));
            await TestWait.UntilAsync(() => Volatile.Read(ref ticks) >= 2, "第二次略過已處理完成");

            Assert.Single(_ui.Notifications);
            Assert.Equal(NotificationType.Warning, _ui.Notifications[0].Type);
            Assert.Empty(Directory.EnumerateFiles(_backupTemp.FullName, "*.zip"));
        }
    }

    [Fact]
    public async Task BackupSettingsViewModel_SavesPathAndInterval()
    {
        var manager = TestServerManagers.Create(_rootTemp.FullName);
        var backups = new ServerBackupService(_rootTemp.FullName, static () => 10, _time);
        var config = await CreateServerAsync(manager, "Cfg", string.Empty, intervalHours: 0);

        string? savedPath = null;
        int savedInterval = -1;
        var vm = new BackupSettingsViewModel(
            config,
            backups,
            new Infrastructure.FileSystem.LocalFileSystem(),
            _ui,
            (path, hours) =>
            {
                savedPath = path;
                savedInterval = hours;
                return Task.FromResult(true);
            })
        {
            BackupPath = _backupTemp.FullName,
        };
        vm.SelectedInterval = vm.IntervalOptions.Single(static o => o.Hours == 6);

        bool saved = await vm.SaveAsync();

        Assert.True(saved);
        Assert.Equal(_backupTemp.FullName, savedPath);
        Assert.Equal(6, savedInterval);
    }

    [Fact]
    public void FormatBackupStatus_WithNextSchedule_IncludesCountdown()
    {
        var now = new DateTimeOffset(2026, 1, 1, 10, 0, 0, TimeSpan.Zero);
        var summary = new ServerBackupSummary(ServerBackupSummaryStatus.HasBackups, 2, now.AddMinutes(-10));

        string formatted = ServerStatusFormatter.FormatBackupStatus(summary, now, now.AddMinutes(45));

        Assert.Equal("2 個備份（10 分鐘前） · 45 分鐘後備份", formatted);
    }

    [Fact]
    public async Task ReloadScheduleAsync_UpdatesIntervalDisablesAndHandlesInvalidDestination()
    {
        var (service, manager, _) = CreateService();
        await using (service)
        {
            Assert.Null(service.GetNextScheduledBackupUtc(""));

            // 未執行時重新載入不建立排程
            var cfg = await CreateServerAsync(manager, "RelSrv", _backupTemp.FullName, intervalHours: 1);
            await service.ReloadScheduleAsync("RelSrv", TestContext.Current.CancellationToken);
            Assert.Null(service.GetNextScheduledBackupUtc("RelSrv"));

            // 啟動後自動建立排程，再重新載入為 6 小時
            StartReadyServer("RelSrv");
            await TestWait.UntilAsync(() => service.GetNextScheduledBackupUtc("RelSrv") is not null, "初次排程建立");

            Assert.True((await manager.UpdateServerAsync(cfg.WithBackupInterval(6), TestContext.Current.CancellationToken)).Success);
            await service.ReloadScheduleAsync("RelSrv", TestContext.Current.CancellationToken);
            DateTimeOffset? sixHourNext = service.GetNextScheduledBackupUtc("RelSrv");
            Assert.NotNull(sixHourNext);

            // 將備份路徑設為伺服器目錄內部（無效路徑），到期時應通知警告而非中止排程
            Assert.True((await manager.UpdateServerAsync(cfg.WithBackupPath(cfg.Path).WithBackupInterval(1), TestContext.Current.CancellationToken)).Success);
            await service.ReloadScheduleAsync("RelSrv", TestContext.Current.CancellationToken);
            _time.Advance(TimeSpan.FromHours(1));
            await TestWait.UntilAsync(() => _ui.Notifications.Any(static n => n.Type == NotificationType.Warning), "無效備份路徑警告");

            // 設為 0 關閉排程
            Assert.True((await manager.UpdateServerAsync(cfg.WithBackupInterval(0), TestContext.Current.CancellationToken)).Success);
            await service.ReloadScheduleAsync("RelSrv", TestContext.Current.CancellationToken);
            Assert.Null(service.GetNextScheduledBackupUtc("RelSrv"));

            // 重複 DisposeAsync 冪等
            await service.DisposeAsync();
        }
    }
}
