using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Servers;
using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.UnitTests.Servers;

public sealed class ServerRuntimeHostTests : IDisposable
{
    private readonly TempDirectory _temp = new("msm-runtime-host-");

    public void Dispose() => _temp.Dispose();

    private sealed class RecordingRegistry : IRunningServerRegistry
    {
        private readonly Lock _gate = new();
        private readonly List<(string Name, int Pid)> _recorded = [];
        private readonly List<string> _removed = [];

        public IReadOnlyList<(string Name, int Pid)> Recorded { get { lock (_gate) { return [.. _recorded]; } } }
        public IReadOnlyList<string> Removed { get { lock (_gate) { return [.. _removed]; } } }

        public void Record(string serverName, int pid) { lock (_gate) { _recorded.Add((serverName, pid)); } }

        public void Remove(string serverName) { lock (_gate) { _removed.Add(serverName); } }

        public Task SetLiveBackupActiveAsync(string serverName, bool active) => Task.CompletedTask;

        public Task<IReadOnlyList<TrackedServerProcess>> FindOrphansAsync(CancellationToken cancellationToken = default) =>
            Task.FromResult<IReadOnlyList<TrackedServerProcess>>([]);

        public Task<bool> TerminateAsync(TrackedServerProcess process, CancellationToken cancellationToken = default) =>
            Task.FromResult(true);

        public Task FlushAsync() => Task.CompletedTask;
    }

    private ServerLaunchPlan CreatePlan(string name)
    {
        string dir = Path.Combine(_temp.FullName, name);
        Directory.CreateDirectory(dir);
        File.WriteAllText(Path.Combine(dir, "server.jar"), "dummy jar");
        return TestServerConfigs.CreatePlan(name, dir);
    }

    [Fact]
    public async Task GetRuntime_SameNameIgnoringCase_ReturnsSameInstance()
    {
        await using var host = new ServerRuntimeHost(new StubProcessRunner(interactive: true), new RecordingRegistry());

        var a = host.GetRuntime("Alpha");
        var b = host.GetRuntime("alpha");
        var c = host.GetRuntime("Beta");

        Assert.Same(a, b);
        Assert.NotSame(a, c);
    }

    [Fact]
    public async Task GetRuntime_TwoServers_RunSimultaneously()
    {
        await using var host = new ServerRuntimeHost(new StubProcessRunner(interactive: true), new RecordingRegistry());

        await host.GetRuntime("Alpha").StartAsync(CreatePlan("Alpha"), TestContext.Current.CancellationToken);
        await host.GetRuntime("Beta").StartAsync(CreatePlan("Beta"), TestContext.Current.CancellationToken);

        Assert.True(host.IsRunning("Alpha"));
        Assert.True(host.IsRunning("beta"));
        Assert.True(host.IsAnyRunning);
        Assert.Equal(["Alpha", "Beta"], host.GetRunningServerNames().Order().ToArray());
    }

    [Fact]
    public async Task ServerStateChanged_ReportsServerName_AndRegistryFollowsLifecycle()
    {
        var registry = new RecordingRegistry();
        await using var host = new ServerRuntimeHost(new StubProcessRunner(interactive: true), registry);
        var changed = new List<string>();
        host.ServerStateChanged += changed.Add;
        var exited = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        host.ServerStateChanged += _ =>
        {
            if (registry.Removed.Count > 0)
            {
                exited.TrySetResult();
            }
        };

        var runtime = host.GetRuntime("Alpha");
        await runtime.StartAsync(CreatePlan("Alpha"), TestContext.Current.CancellationToken);

        Assert.Equal([("Alpha", 1234)], registry.Recorded);
        Assert.Contains("Alpha", changed);

        await runtime.StopAsync(TimeSpan.FromSeconds(5), TestContext.Current.CancellationToken);
        await exited.Task.WaitAsync(TimeSpan.FromSeconds(5), TestContext.Current.CancellationToken);

        Assert.Equal(["Alpha"], registry.Removed);
        Assert.False(host.IsRunning("Alpha"));
        Assert.False(host.IsAnyRunning);
    }

    [Fact]
    public async Task DisposeAsync_ProcessSurvivesForceKill_KeepsRegistryEntry()
    {
        var registry = new RecordingRegistry();
        var host = new ServerRuntimeHost(
            new StubProcessRunner(_ => new StubManagedProcess(interactive: true) { SurvivesDispose = true }),
            registry);
        await host.GetRuntime("Alpha").StartAsync(CreatePlan("Alpha"), TestContext.Current.CancellationToken);

        await host.DisposeAsync();

        Assert.Empty(registry.Removed);
    }

    [Fact]
    public async Task DisposeAsync_ProcessExits_RemovesRegistryEntry()
    {
        var registry = new RecordingRegistry();
        var host = new ServerRuntimeHost(new StubProcessRunner(interactive: true), registry);
        await host.GetRuntime("Alpha").StartAsync(CreatePlan("Alpha"), TestContext.Current.CancellationToken);

        await host.DisposeAsync();

        Assert.Contains("Alpha", registry.Removed);
    }

    [Fact]
    public async Task ReleaseIdleRuntimeAsync_RunningAndStopped_ReleasesOnlyStopped()
    {
        await using var host = new ServerRuntimeHost(new StubProcessRunner(interactive: true), new RecordingRegistry());
        var idle = host.GetRuntime("Idle");
        var running = host.GetRuntime("Running");
        await running.StartAsync(CreatePlan("Running"), TestContext.Current.CancellationToken);

        Assert.True(await host.ReleaseIdleRuntimeAsync("idle"));
        Assert.False(await host.ReleaseIdleRuntimeAsync("Running"));
        Assert.False(await host.ReleaseIdleRuntimeAsync("Missing"));

        Assert.NotSame(idle, host.GetRuntime("Idle"));
        Assert.Same(running, host.GetRuntime("Running"));
    }

    [Fact]
    public async Task DisposeAsync_MultipleServers_DisposesAllAndUpdatesRegistryAccordingly()
    {
        var registry = new RecordingRegistry();
        int index = 0;
        var host = new ServerRuntimeHost(
            new StubProcessRunner(_ => new StubManagedProcess(interactive: true)
            {
                SurvivesDispose = Interlocked.Increment(ref index) == 2
            }),
            registry);

        await host.GetRuntime("Alpha").StartAsync(CreatePlan("Alpha"), TestContext.Current.CancellationToken);
        await host.GetRuntime("Beta").StartAsync(CreatePlan("Beta"), TestContext.Current.CancellationToken);
        await host.GetRuntime("Gamma").StartAsync(CreatePlan("Gamma"), TestContext.Current.CancellationToken);

        await host.DisposeAsync();

        Assert.Contains("Alpha", registry.Removed);
        Assert.DoesNotContain("Beta", registry.Removed);
        Assert.Contains("Gamma", registry.Removed);
    }

    private sealed class CoordinatedDisposeProcess(
        TaskCompletionSource enteredDispose,
        Task allowFinish) : IManagedProcess
    {
        private volatile bool _exited;
        private readonly TaskCompletionSource<ProcessExitResult> _exitTcs = new(TaskCreationOptions.RunContinuationsAsynchronously);

        public int Pid => 9999;
        public bool HasExited => _exited;
        public int? ExitCode => _exited ? 0 : null;
        public long DroppedOutputLines => 0;
        public long? GetWorkingSet64() => null;

        public event Action<ProcessOutput>? OutputReceived { add { } remove { } }
        public event Action<ProcessOutput>? OutputLineObserved { add { } remove { } }

        public Task WriteLineAsync(string line, CancellationToken cancellationToken = default) => Task.CompletedTask;
        public Task<ProcessExitResult> WaitForExitAsync(CancellationToken cancellationToken = default) => _exitTcs.Task.WaitAsync(cancellationToken);
        public Task<ProcessExitResult> StopAsync(TimeSpan gracefulTimeout, CancellationToken cancellationToken = default) => WaitForExitAsync(cancellationToken);

        public async ValueTask DisposeAsync()
        {
            enteredDispose.TrySetResult();
            await allowFinish.ConfigureAwait(false);
            _exited = true;
            _exitTcs.TrySetResult(new ProcessExitResult(0, true));
        }
    }

    private sealed class CoordinatedProcessRunner(Func<IManagedProcess> factory) : IProcessRunner
    {
        public Task<IManagedProcess> StartAsync(
            ProcessStartSpec specification,
            Action<ProcessOutput>? outputLineObserved = null,
            CancellationToken cancellationToken = default) =>
            Task.FromResult(factory());

        public void StartDetached(ProcessStartSpec specification) => throw new NotSupportedException();
    }

    [Fact]
    public async Task DisposeAsync_MultipleServers_DisposesInParallel()
    {
        var enteredA = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var enteredB = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var allowFinish = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        int created = 0;

        var registry = new RecordingRegistry();
        var host = new ServerRuntimeHost(
            new CoordinatedProcessRunner(() => Interlocked.Increment(ref created) == 1
                ? new CoordinatedDisposeProcess(enteredA, allowFinish.Task)
                : new CoordinatedDisposeProcess(enteredB, allowFinish.Task)),
            registry);

        await host.GetRuntime("Alpha").StartAsync(CreatePlan("Alpha"), TestContext.Current.CancellationToken);
        await host.GetRuntime("Beta").StartAsync(CreatePlan("Beta"), TestContext.Current.CancellationToken);

        Task disposeTask = host.DisposeAsync().AsTask();

        // 若為序列處置，Beta 永遠不會在 Alpha 完成前進入 DisposeAsync，此處必逾時
        await Task.WhenAll(enteredA.Task, enteredB.Task).WaitAsync(TimeSpan.FromSeconds(5), TestContext.Current.CancellationToken);
        allowFinish.TrySetResult();
        await disposeTask.WaitAsync(TimeSpan.FromSeconds(5), TestContext.Current.CancellationToken);

        Assert.Contains("Alpha", registry.Removed);
        Assert.Contains("Beta", registry.Removed);
    }
}
