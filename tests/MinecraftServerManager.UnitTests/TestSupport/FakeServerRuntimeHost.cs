using MinecraftServerManager.Core.Ports;

namespace MinecraftServerManager.UnitTests.TestSupport;

internal sealed class FakeServerRuntimeHost : IServerRuntimeHost
{
    private readonly Dictionary<string, IServerRuntime> _runtimes = new(StringComparer.OrdinalIgnoreCase);

    public int SubscriberCount => ServerStateChanged?.GetInvocationList().Length ?? 0;

    public bool IsAnyRunning => _runtimes.Values.Any(static r => r.IsRunning);

    /// <summary>登錄指定名稱使用的自訂執行階段替身</summary>
    public void Add(string name, IServerRuntime runtime) => _runtimes[name] = runtime;

    public event Action<string>? ServerStateChanged;

    /// <summary>手動觸發伺服器狀態變更事件，供測試模擬就緒與結束</summary>
    public void RaiseStateChanged(string serverName) => ServerStateChanged?.Invoke(serverName);

    public FakeServerRuntime GetFake(string name)
    {
        if (!_runtimes.TryGetValue(name, out var runtime))
        {
            runtime = new FakeServerRuntime();
            _runtimes[name] = runtime;
        }

        return (FakeServerRuntime)runtime;
    }

    public IServerRuntime GetRuntime(string serverName) =>
        _runtimes.TryGetValue(serverName, out var runtime) ? runtime : GetFake(serverName);

    public bool IsRunning(string serverName) => _runtimes.TryGetValue(serverName, out var r) && r.IsRunning;

    public IReadOnlyList<string> GetRunningServerNames() => [.. _runtimes.Where(static p => p.Value.IsRunning).Select(static p => p.Key)];

    public ValueTask<bool> ReleaseIdleRuntimeAsync(string serverName) =>
        ValueTask.FromResult(!IsRunning(serverName) && _runtimes.Remove(serverName));

    public ValueTask DisposeAsync() => ValueTask.CompletedTask;
}
