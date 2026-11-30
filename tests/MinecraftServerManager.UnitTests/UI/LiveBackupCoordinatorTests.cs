using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class LiveBackupCoordinatorTests : IAsyncDisposable
{
    private const string Server = "Live";
    private const string Destination = @"C:\backups\backup.zip";

    private readonly FakeServerRuntimeHost _host = new();
    private readonly ManualUiService _ui = new();
    private readonly RecordingBackupService _backups = new();
    private readonly FlagRegistry _registry = new();
    private readonly ManualTimerProvider _time = new();

    public ValueTask DisposeAsync() => _host.DisposeAsync();

    private LiveBackupCoordinator CreateCoordinator() => new(_ui, _backups, _host, _registry, _time);

    private FakeServerRuntime RunningRuntime(Action<FakeServerRuntime, string>? respond = null)
    {
        var runtime = _host.GetFake(Server);
        runtime.IsRunning = true;
        runtime.IsReady = true;
        var handler = respond ?? (static (r, command) =>
        {
            if (command == "save-all flush")
            {
                r.RaiseOutputLine("[Server thread/INFO]: Saved the game");
            }
        });
        runtime.CommandReceived = command => handler(runtime, command);
        return runtime;
    }

    [Fact]
    public async Task CreateBackup_WhileStopping_RejectsUntilScopeReleased()
    {
        _host.GetFake(Server);
        var coordinator = CreateCoordinator();

        using (coordinator.BeginStopping(Server))
        {
            Assert.True(coordinator.IsStopping(Server));
            await Assert.ThrowsAsync<InvalidOperationException>(() =>
                coordinator.CreateBackupAsync(Server, Destination, cancellationToken: TestContext.Current.CancellationToken));
            Assert.False(coordinator.IsBackingUp(Server));
        }

        Assert.False(coordinator.IsStopping(Server));
        await coordinator.CreateBackupAsync(Server, Destination, cancellationToken: TestContext.Current.CancellationToken);
        Assert.Equal([BackupMode.Offline], _backups.Modes);
    }

    [Fact]
    public async Task CreateBackup_NotRunning_UsesOfflineModeWithoutCommands()
    {
        var runtime = _host.GetFake(Server);

        await CreateCoordinator().CreateBackupAsync(Server, Destination, cancellationToken: TestContext.Current.CancellationToken);

        Assert.Equal([BackupMode.Offline], _backups.Modes);
        Assert.Empty(runtime.SentCommands);
        Assert.Empty(_registry.Changes);
    }

    [Fact]
    public async Task CreateBackup_Running_PausesSavesThenResumesAndTracksFlag()
    {
        var runtime = RunningRuntime();

        await CreateCoordinator().CreateBackupAsync(Server, Destination, cancellationToken: TestContext.Current.CancellationToken);

        Assert.Equal([BackupMode.Live], _backups.Modes);
        Assert.Equal(["save-off", "save-all flush", "save-on"], runtime.SentCommands);
        Assert.Equal([true, false], _registry.Changes);
        Assert.Equal(0, runtime.SubscriberCount);
    }

    [Fact]
    public async Task CreateBackup_RunningNotReady_Rejects()
    {
        var runtime = RunningRuntime();
        runtime.IsReady = false;

        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            CreateCoordinator().CreateBackupAsync(Server, Destination, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Empty(runtime.SentCommands);
        Assert.Empty(_backups.Modes);
    }

    [Theory]
    [InlineData("Unknown or incomplete command, see below for error")]
    [InlineData("Unknown command. Try /help for a list of commands")]
    public async Task CreateBackup_FlushUnsupported_FallsBackToSaveAll(string unknownLine)
    {
        var runtime = RunningRuntime((r, command) =>
        {
            if (command == "save-all flush")
            {
                r.RaiseOutputLine(unknownLine);
            }
            else if (command == "save-all")
            {
                r.RaiseOutputLine("[Server thread/INFO]: Saved the world");
            }
        });

        await CreateCoordinator().CreateBackupAsync(Server, Destination, cancellationToken: TestContext.Current.CancellationToken);

        Assert.Equal(["save-off", "save-all flush", "save-all", "save-on"], runtime.SentCommands);
        Assert.Equal([BackupMode.Live], _backups.Modes);
    }

    [Fact]
    public async Task CreateBackup_SaveTimesOut_AbortsAndResumesAutoSave()
    {
        var runtime = RunningRuntime(static (_, _) => { });
        var coordinator = CreateCoordinator();

        var backup = coordinator.CreateBackupAsync(Server, Destination, cancellationToken: TestContext.Current.CancellationToken);
        await TestWait.UntilAsync(() => _time.ScheduledTimerCount > 0, "存檔逾時計時器");
        _time.Advance(LiveBackupCoordinator.SaveTimeout);

        await Assert.ThrowsAsync<TimeoutException>(() => backup);
        Assert.Empty(_backups.Modes);
        Assert.Equal("save-on", runtime.SentCommands[^1]);
        Assert.Equal([true, false], _registry.Changes);
        Assert.False(coordinator.IsBackingUp(Server));
    }

    [Fact]
    public async Task CreateBackup_BackupFails_StillResumesAutoSave()
    {
        var runtime = RunningRuntime();
        _backups.Failure = new IOException("磁碟已滿");

        await Assert.ThrowsAsync<IOException>(() =>
            CreateCoordinator().CreateBackupAsync(Server, Destination, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal("save-on", runtime.SentCommands[^1]);
        Assert.Equal([true, false], _registry.Changes);
    }

    [Fact]
    public async Task CreateBackup_SaveOnRejected_KeepsLiveBackupFlag()
    {
        var runtime = RunningRuntime();
        runtime.RejectedCommands.Add("save-on");

        await CreateCoordinator().CreateBackupAsync(Server, Destination, cancellationToken: TestContext.Current.CancellationToken);

        Assert.Equal("save-on", runtime.SentCommands[^1]);
        Assert.Equal([true], _registry.Changes);
    }

    [Fact]
    public async Task CreateBackup_PlayerChatMentionsSaved_DoesNotCountAsSaved()
    {
        var runtime = RunningRuntime(static (r, command) =>
        {
            if (command == "save-all flush")
            {
                r.RaiseOutputLine("[Server thread/INFO]: <Steve> Saved the game");
            }
        });
        var coordinator = CreateCoordinator();

        var backup = coordinator.CreateBackupAsync(Server, Destination, cancellationToken: TestContext.Current.CancellationToken);
        await TestWait.UntilAsync(() => _time.ScheduledTimerCount > 0, "存檔逾時計時器");
        _time.Advance(LiveBackupCoordinator.SaveTimeout);

        await Assert.ThrowsAsync<TimeoutException>(() => backup);
        Assert.Empty(_backups.Modes);
    }

    [Fact]
    public async Task CreateBackup_ServerExitsWhileSaving_AbortsWithoutSaveOn()
    {
        var runtime = RunningRuntime((r, command) =>
        {
            if (command == "save-all flush")
            {
                r.IsRunning = false;
                r.RaiseExited(1);
            }
        });

        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            CreateCoordinator().CreateBackupAsync(Server, Destination, cancellationToken: TestContext.Current.CancellationToken));

        Assert.DoesNotContain("save-on", runtime.SentCommands);
        Assert.Empty(_backups.Modes);
    }

    [Fact]
    public async Task CreateBackup_SecondConcurrentBackup_Rejects()
    {
        RunningRuntime();
        _backups.Gate = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var coordinator = CreateCoordinator();

        var first = coordinator.CreateBackupAsync(Server, Destination, cancellationToken: TestContext.Current.CancellationToken);
        await TestWait.UntilAsync(() => _backups.Modes.Count == 1, "第一個備份開始");

        await Assert.ThrowsAsync<InvalidOperationException>(() =>
            coordinator.CreateBackupAsync(Server, Destination, cancellationToken: TestContext.Current.CancellationToken));
        _backups.Gate.SetResult();
        await first;
    }

    [Fact]
    public async Task Stop_DuringBackup_WaitsForSaveOnBeforeStop()
    {
        var runtime = RunningRuntime();
        _backups.Gate = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var coordinator = CreateCoordinator();
        var stopCoordinator = TestStopCoordinators.Create(_ui, _host, coordinator);

        var backup = coordinator.CreateBackupAsync(Server, Destination, cancellationToken: TestContext.Current.CancellationToken);
        await TestWait.UntilAsync(() => _backups.Modes.Count == 1, "備份開始");
        runtime.WaitResults.Enqueue(new ProcessExitResult(0, false));
        var stop = stopCoordinator.StopAsync(Server);

        Assert.False(stop.IsCompleted);
        Assert.DoesNotContain("stop", runtime.SentCommands);
        Assert.Contains(_ui.Notifications, static n => n.Message.Contains("等待備份完成後停止", StringComparison.Ordinal));

        _backups.Gate.SetResult();
        await backup;
        Assert.True(await stop);
        Assert.Equal(["save-off", "save-all flush", "save-on", "stop"], runtime.SentCommands);
    }

    private sealed class FlagRegistry : IRunningServerRegistry
    {
        public List<bool> Changes { get; } = [];

        public Task SetLiveBackupActiveAsync(string serverName, bool active)
        {
            Changes.Add(active);
            return Task.CompletedTask;
        }

        public void Record(string serverName, int pid) { }

        public void Remove(string serverName) { }

        public Task<IReadOnlyList<TrackedServerProcess>> FindOrphansAsync(CancellationToken cancellationToken = default) =>
            Task.FromResult<IReadOnlyList<TrackedServerProcess>>([]);

        public Task<bool> TerminateAsync(TrackedServerProcess process, CancellationToken cancellationToken = default) => Task.FromResult(true);

        public Task FlushAsync() => Task.CompletedTask;
    }

    private sealed class RecordingBackupService : IServerBackupService
    {
        public List<BackupMode> Modes { get; } = [];
        public TaskCompletionSource? Gate { get; set; }
        public Exception? Failure { get; set; }

        public async Task<ServerBackupResult> CreateBackupAsync(
            string serverName,
            BackupMode mode,
            string? destinationPath = null,
            string? comment = null,
            IProgress<ServerBackupProgressReport>? progress = null,
            CancellationToken cancellationToken = default)
        {
            Modes.Add(mode);
            if (Gate is not null)
            {
                await Gate.Task;
            }

            if (Failure is not null)
            {
                throw Failure;
            }

            return new ServerBackupResult(new ServerBackupInfo("backup.zip", destinationPath ?? string.Empty, 1, DateTimeOffset.UnixEpoch), []);
        }

        public Task<IReadOnlyList<ServerBackupInfo>> ListBackupsAsync(string serverName, string? backupDirectory = null, CancellationToken cancellationToken = default) =>
            Task.FromResult<IReadOnlyList<ServerBackupInfo>>([]);

        public Task<bool> RestoreBackupAsync(string serverName, string backupFileName, string? backupDirectory = null, IProgress<ServerBackupProgressReport>? progress = null, CancellationToken cancellationToken = default) =>
            Task.FromResult(false);

        public Task<bool> DeleteBackupAsync(string serverName, string backupFileName, string? backupDirectory = null, CancellationToken cancellationToken = default) =>
            Task.FromResult(false);

        public Task<ServerBackupSummary> GetBackupSummaryAsync(string serverName, string? backupDirectory, CancellationToken cancellationToken = default) =>
            Task.FromResult(new ServerBackupSummary(ServerBackupSummaryStatus.NotConfigured));

        public Task<string?> ValidateBackupDestinationAsync(string destinationPath, CancellationToken cancellationToken = default) =>
            Task.FromResult<string?>(null);

        public Task<string> PrepareBackupFilePathAsync(string serverName, string destinationDirectory, CancellationToken cancellationToken = default) =>
            Task.FromResult(destinationDirectory);
    }
}
