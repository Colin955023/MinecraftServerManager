using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.UnitTests.Servers;

public sealed class RunningServerRegistryTests : IDisposable
{
    private readonly TempDirectory _temp = new("msm-running-registry-");

    public void Dispose() => _temp.Dispose();

    private sealed class FakeInspector : IProcessInspector
    {
        public Dictionary<int, DateTimeOffset> Alive { get; } = [];
        public HashSet<int> Denied { get; } = [];
        public List<int> Killed { get; } = [];

        public ProcessStartTime QueryStartTime(int pid) =>
            Denied.Contains(pid) ? ProcessStartTime.AccessDenied
            : Alive.TryGetValue(pid, out var t) ? ProcessStartTime.Found(t)
            : ProcessStartTime.NotFound;

        public bool KillProcessTree(int pid, DateTimeOffset expectedStartUtc, TimeSpan tolerance)
        {
            if (Alive.TryGetValue(pid, out var actual) && (actual - expectedStartUtc).Duration() > tolerance)
            {
                return true;
            }

            Killed.Add(pid);
            if (Denied.Contains(pid))
            {
                return false;
            }

            Alive.Remove(pid);
            return true;
        }
    }

    private string FilePath => Path.Combine(_temp.FullName, "running_servers.json");

    [Fact]
    public async Task Record_WritesEntry_AndRemoveDeletesIt()
    {
        var inspector = new FakeInspector();
        inspector.Alive[100] = DateTimeOffset.UtcNow;
        inspector.Alive[200] = DateTimeOffset.UtcNow;
        var registry = new RunningServerRegistry(_temp.FullName, inspector);

        registry.Record("Alpha", 100);
        registry.Record("Beta", 200);
        registry.Remove("Alpha");
        await registry.FlushAsync();

        string written = File.ReadAllText(FilePath);
        Assert.DoesNotContain("Alpha", written, StringComparison.Ordinal);
        Assert.Contains("Beta", written, StringComparison.Ordinal);
    }

    [Fact]
    public async Task FlushAsync_QueuedWrites_WaitsForCompletion()
    {
        var inspector = new FakeInspector();
        inspector.Alive[100] = DateTimeOffset.UtcNow;
        var registry = new RunningServerRegistry(_temp.FullName, inspector);

        registry.Record("Alpha", 100);
        await registry.FlushAsync();
        Assert.Contains("Alpha", File.ReadAllText(FilePath), StringComparison.Ordinal);

        registry.Remove("Alpha");
        await registry.FlushAsync();
        Assert.DoesNotContain("Alpha", File.ReadAllText(FilePath), StringComparison.Ordinal);
    }

    [Fact]
    public async Task Record_WhenStartTimeUnavailable_DoesNotWrite()
    {
        var registry = new RunningServerRegistry(_temp.FullName, new FakeInspector());

        registry.Record("Ghost", 999);
        await registry.FlushAsync();

        Assert.False(File.Exists(FilePath));
    }

    [Fact]
    public async Task FindOrphans_MixedEntries_ReturnsAliveAndPurgesDead()
    {
        var inspector = new FakeInspector();
        var start = DateTimeOffset.UtcNow;
        inspector.Alive[100] = start;
        inspector.Alive[200] = start;
        var previous = new RunningServerRegistry(_temp.FullName, inspector);
        previous.Record("Alive", 100);
        previous.Record("Dead", 200);
        await previous.FlushAsync();
        inspector.Alive.Remove(200);

        var current = new RunningServerRegistry(_temp.FullName, inspector);
        var orphans = await current.FindOrphansAsync(TestContext.Current.CancellationToken);

        var orphan = Assert.Single(orphans);
        Assert.Equal("Alive", orphan.ServerName);
        Assert.DoesNotContain("Dead", File.ReadAllText(FilePath), StringComparison.Ordinal);
    }

    [Fact]
    public async Task SetLiveBackupActive_Persists_AndOrphanReportsInterruptedBackup()
    {
        var inspector = new FakeInspector();
        inspector.Alive[100] = DateTimeOffset.UtcNow;
        var previous = new RunningServerRegistry(_temp.FullName, inspector);
        previous.Record("Live", 100);
        await previous.SetLiveBackupActiveAsync("Live", true);
        await previous.SetLiveBackupActiveAsync("Missing", true);

        var orphan = Assert.Single(await new RunningServerRegistry(_temp.FullName, inspector).FindOrphansAsync(TestContext.Current.CancellationToken));

        Assert.True(orphan.LiveBackupActive);
        Assert.DoesNotContain("Missing", File.ReadAllText(FilePath), StringComparison.Ordinal);
    }

    [Fact]
    public async Task FindOrphans_LegacyEntryWithoutLiveBackupFlag_DefaultsToFalse()
    {
        var inspector = new FakeInspector();
        var start = DateTimeOffset.UtcNow;
        inspector.Alive[100] = start;
        File.WriteAllText(FilePath, $$"""[{"ServerName":"Old","Pid":100,"StartTimeUtcTicks":{{start.UtcTicks}}}]""");

        var orphan = Assert.Single(await new RunningServerRegistry(_temp.FullName, inspector).FindOrphansAsync(TestContext.Current.CancellationToken));

        Assert.False(orphan.LiveBackupActive);
    }

    [Fact]
    public async Task FindOrphans_SamePidDifferentStartTime_IsNotOrphan()
    {
        var inspector = new FakeInspector();
        inspector.Alive[100] = DateTimeOffset.UtcNow;
        var previous = new RunningServerRegistry(_temp.FullName, inspector);
        previous.Record("Reused", 100);
        await previous.FlushAsync();
        inspector.Alive[100] = DateTimeOffset.UtcNow.AddHours(1);

        var orphans = await new RunningServerRegistry(_temp.FullName, inspector).FindOrphansAsync(TestContext.Current.CancellationToken);

        Assert.Empty(orphans);
    }

    [Fact]
    public async Task FindOrphans_CurrentSessionEntry_Excludes()
    {
        var inspector = new FakeInspector();
        inspector.Alive[100] = DateTimeOffset.UtcNow;
        var registry = new RunningServerRegistry(_temp.FullName, inspector);
        registry.Record("Mine", 100);
        await registry.FlushAsync();

        Assert.Empty(await registry.FindOrphansAsync(TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task Terminate_RegisteredEntry_KillsTreeAndRemoves()
    {
        var inspector = new FakeInspector();
        inspector.Alive[100] = DateTimeOffset.UtcNow;
        var previous = new RunningServerRegistry(_temp.FullName, inspector);
        previous.Record("Alpha", 100);
        await previous.FlushAsync();
        var current = new RunningServerRegistry(_temp.FullName, inspector);
        var orphan = Assert.Single(await current.FindOrphansAsync(TestContext.Current.CancellationToken));

        bool ok = await current.TerminateAsync(orphan, TestContext.Current.CancellationToken);

        Assert.True(ok);
        Assert.Equal([100], inspector.Killed);
        Assert.DoesNotContain("Alpha", File.ReadAllText(FilePath), StringComparison.Ordinal);
    }

    [Fact]
    public async Task FindOrphans_AccessDenied_KeepsEntryAndTerminateReportsFailure()
    {
        var inspector = new FakeInspector();
        inspector.Alive[100] = DateTimeOffset.UtcNow;
        var previous = new RunningServerRegistry(_temp.FullName, inspector);
        previous.Record("Locked", 100);
        await previous.FlushAsync();
        inspector.Denied.Add(100);

        var current = new RunningServerRegistry(_temp.FullName, inspector);
        var orphan = Assert.Single(await current.FindOrphansAsync(TestContext.Current.CancellationToken));
        bool ok = await current.TerminateAsync(orphan, TestContext.Current.CancellationToken);
        await current.FlushAsync();

        Assert.Equal("Locked", orphan.ServerName);
        Assert.False(ok);
        Assert.Equal([100], inspector.Killed);
        Assert.Contains("Locked", File.ReadAllText(FilePath), StringComparison.Ordinal);
    }
}
