using System.Collections.Concurrent;
using System.Globalization;
using System.Net.Http.Headers;

namespace MinecraftServerManager.Infrastructure.Http;

/// <summary>每主機速率限制節流器：讀取 X-Ratelimit-Remaining，低於門檻時延後同主機的下一個請求</summary>
internal sealed class HostRateLimitPacer(TimeProvider timeProvider)
{
    internal const int LowRemainingThreshold = 5;
    internal static readonly TimeSpan DefaultBackoff = TimeSpan.FromSeconds(1);
    internal static readonly TimeSpan MaxBackoff = TimeSpan.FromSeconds(5);

    private readonly ConcurrentDictionary<string, DateTimeOffset> _nextAllowedUtc = new(StringComparer.OrdinalIgnoreCase);

    /// <summary>若該主機先前回應接近速率上限，等待至允許時間再發出下一個請求</summary>
    public async Task WaitIfNeededAsync(string host, CancellationToken cancellationToken)
    {
        if (!_nextAllowedUtc.TryGetValue(host, out var until))
        {
            return;
        }

        TimeSpan remaining = until - timeProvider.GetUtcNow();
        if (remaining > TimeSpan.Zero)
        {
            await Task.Delay(remaining, timeProvider, cancellationToken).ConfigureAwait(false);
        }
    }

    /// <summary>檢查回應的 X-Ratelimit-Remaining／X-Ratelimit-Reset 標頭並更新該主機的延後時間</summary>
    public void ObserveResponse(string host, HttpResponseHeaders headers)
    {
        if (!TryReadIntHeader(headers, "X-Ratelimit-Remaining", out int remaining))
        {
            return;
        }

        if (remaining >= LowRemainingThreshold)
        {
            _nextAllowedUtc.TryRemove(host, out _);
            return;
        }

        TimeSpan delay = DefaultBackoff;
        if (TryReadIntHeader(headers, "X-Ratelimit-Reset", out int resetSeconds) && resetSeconds > 0)
        {
            delay = TimeSpan.FromSeconds(Math.Min(resetSeconds, MaxBackoff.TotalSeconds));
        }

        DateTimeOffset until = timeProvider.GetUtcNow() + delay;
        _nextAllowedUtc.AddOrUpdate(host, until, (_, existing) => until > existing ? until : existing);
    }

    private static bool TryReadIntHeader(HttpResponseHeaders headers, string name, out int value)
    {
        value = 0;
        if (!headers.TryGetValues(name, out var values))
        {
            return false;
        }

        foreach (string raw in values)
        {
            if (int.TryParse(raw.AsSpan().Trim(), NumberStyles.Integer, CultureInfo.InvariantCulture, out value))
            {
                return true;
            }
        }

        return false;
    }
}
