using System.Collections.Concurrent;

namespace MinecraftServerManager.Infrastructure.Http;

/// <summary>每主機熔斷：連續傳輸失敗達門檻後暫停該主機的請求一段時間，由上層退回快取</summary>
internal sealed class HostCircuitBreaker(TimeProvider timeProvider)
{
    internal const int FailureThreshold = 3;
    internal static readonly TimeSpan OpenDuration = TimeSpan.FromSeconds(30);

    private readonly ConcurrentDictionary<string, HostState> _states = new(StringComparer.OrdinalIgnoreCase);

    private sealed class HostState
    {
        public readonly Lock Gate = new();
        public int ConsecutiveFailures;
        public DateTimeOffset OpenUntil;
    }

    /// <summary>主機是否處於熔斷期間</summary>
    public bool IsOpen(string host)
    {
        if (!_states.TryGetValue(host, out var state))
        {
            return false;
        }

        lock (state.Gate)
        {
            return state.OpenUntil > timeProvider.GetUtcNow();
        }
    }

    /// <summary>取得回應即視為主機可連線，清除失敗紀錄</summary>
    public void RecordSuccess(string host) => _states.TryRemove(host, out _);

    /// <summary>記錄一次邏輯請求的傳輸失敗；達門檻即熔斷並重新計數</summary>
    public void RecordFailure(string host)
    {
        var state = _states.GetOrAdd(host, static _ => new HostState());
        lock (state.Gate)
        {
            if (++state.ConsecutiveFailures >= FailureThreshold)
            {
                state.ConsecutiveFailures = 0;
                state.OpenUntil = timeProvider.GetUtcNow() + OpenDuration;
            }
        }
    }
}
