using System.Net.Http.Headers;
using MinecraftServerManager.Infrastructure.Http;

namespace MinecraftServerManager.UnitTests.Http;

public sealed class HostRateLimitPacerTests
{
    private const string Host = "api.modrinth.com";

    private readonly ManualTimerProvider _time = new();

    private static HttpResponseHeaders Headers(string? remaining, string? reset = null)
    {
        using var response = new HttpResponseMessage();
        if (remaining is not null)
        {
            response.Headers.TryAddWithoutValidation("X-Ratelimit-Remaining", remaining);
        }

        if (reset is not null)
        {
            response.Headers.TryAddWithoutValidation("X-Ratelimit-Reset", reset);
        }

        return response.Headers;
    }

    private static async Task CompleteAsync(Task task) =>
        await task.WaitAsync(TimeSpan.FromSeconds(10), TestContext.Current.CancellationToken);

    [Fact]
    public void WaitIfNeededAsync_NoObservation_CompletesImmediately()
    {
        var pacer = new HostRateLimitPacer(_time);

        Assert.True(pacer.WaitIfNeededAsync(Host, TestContext.Current.CancellationToken).IsCompletedSuccessfully);
    }

    [Fact]
    public void ObserveResponse_MissingRemainingHeader_DoesNotDelay()
    {
        var pacer = new HostRateLimitPacer(_time);

        pacer.ObserveResponse(Host, Headers(null, "3"));

        Assert.True(pacer.WaitIfNeededAsync(Host, TestContext.Current.CancellationToken).IsCompletedSuccessfully);
    }

    [Fact]
    public async Task ObserveResponse_LowRemaining_DelaysUntilReset()
    {
        var pacer = new HostRateLimitPacer(_time);
        pacer.ObserveResponse(Host, Headers("2", "3"));

        Task wait = pacer.WaitIfNeededAsync(Host, TestContext.Current.CancellationToken);
        _time.Advance(TimeSpan.FromSeconds(2.9));
        Assert.False(wait.IsCompleted);

        _time.Advance(TimeSpan.FromSeconds(0.2));
        await CompleteAsync(wait);
    }

    [Theory]
    [InlineData(null)]
    [InlineData("abc")]
    [InlineData("0")]
    [InlineData("-4")]
    public async Task ObserveResponse_InvalidOrMissingReset_FallsBackToDefaultBackoff(string? reset)
    {
        var pacer = new HostRateLimitPacer(_time);
        pacer.ObserveResponse(Host, Headers("0", reset));

        Task wait = pacer.WaitIfNeededAsync(Host, TestContext.Current.CancellationToken);
        _time.Advance(HostRateLimitPacer.DefaultBackoff - TimeSpan.FromMilliseconds(100));
        Assert.False(wait.IsCompleted);

        _time.Advance(TimeSpan.FromMilliseconds(200));
        await CompleteAsync(wait);
    }

    [Fact]
    public async Task ObserveResponse_LongReset_IsCappedAtMaxBackoff()
    {
        var pacer = new HostRateLimitPacer(_time);
        pacer.ObserveResponse(Host, Headers("1", "60"));

        Task wait = pacer.WaitIfNeededAsync(Host, TestContext.Current.CancellationToken);
        _time.Advance(HostRateLimitPacer.MaxBackoff - TimeSpan.FromMilliseconds(100));
        Assert.False(wait.IsCompleted);

        _time.Advance(TimeSpan.FromMilliseconds(200));
        await CompleteAsync(wait);
    }

    [Fact]
    public void ObserveResponse_RemainingAtThreshold_ClearsBackoff()
    {
        var pacer = new HostRateLimitPacer(_time);
        pacer.ObserveResponse(Host, Headers("0", "5"));

        pacer.ObserveResponse(Host, Headers(HostRateLimitPacer.LowRemainingThreshold.ToString(System.Globalization.CultureInfo.InvariantCulture)));

        Assert.True(pacer.WaitIfNeededAsync(Host, TestContext.Current.CancellationToken).IsCompletedSuccessfully);
    }

    [Fact]
    public void ObserveResponse_HostsAreCaseInsensitiveAndIsolated()
    {
        var pacer = new HostRateLimitPacer(_time);
        pacer.ObserveResponse("API.Modrinth.com", Headers("0", "3"));

        Assert.False(pacer.WaitIfNeededAsync(Host, TestContext.Current.CancellationToken).IsCompleted);
        Assert.True(pacer.WaitIfNeededAsync("cdn.modrinth.com", TestContext.Current.CancellationToken).IsCompletedSuccessfully);
    }

    [Fact]
    public async Task ObserveResponse_ShorterReset_DoesNotShortenExistingDelay()
    {
        var pacer = new HostRateLimitPacer(_time);
        pacer.ObserveResponse(Host, Headers("0", "4"));
        pacer.ObserveResponse(Host, Headers("0", "1"));

        Task wait = pacer.WaitIfNeededAsync(Host, TestContext.Current.CancellationToken);
        _time.Advance(TimeSpan.FromSeconds(1.5));
        Assert.False(wait.IsCompleted);

        _time.Advance(TimeSpan.FromSeconds(3));
        await CompleteAsync(wait);
    }

    [Fact]
    public async Task WaitIfNeededAsync_CancelledWhileWaiting_ThrowsOperationCanceled()
    {
        var pacer = new HostRateLimitPacer(_time);
        pacer.ObserveResponse(Host, Headers("0", "5"));
        using var cts = CancellationTokenSource.CreateLinkedTokenSource(TestContext.Current.CancellationToken);

        Task wait = pacer.WaitIfNeededAsync(Host, cts.Token);
        await cts.CancelAsync();

        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => CompleteAsync(wait));
    }
}
