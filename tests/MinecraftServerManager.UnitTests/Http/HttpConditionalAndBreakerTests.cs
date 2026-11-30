using System.Net;
using MinecraftServerManager.Infrastructure.Http;

namespace MinecraftServerManager.UnitTests.Http;

public sealed class HttpConditionalAndBreakerTests
{
    private static readonly Uri JsonUri = new("https://example.com/data.json");

    [Fact]
    public async Task GetJsonDocumentIfChangedAsync_NotModified_ReturnsStatusWithoutPayloadAndSendsETag()
    {
        var notModified = new HttpResponseMessage(HttpStatusCode.NotModified);
        notModified.Headers.ETag = new System.Net.Http.Headers.EntityTagHeaderValue("\"v1\"");
        using var fixture = new DownloadFixture(notModified);
        var (handler, client) = fixture;

        using var response = await client.GetJsonDocumentIfChangedAsync(JsonUri, "\"v1\"", TestContext.Current.CancellationToken);

        Assert.Equal(304, response.StatusCode);
        Assert.Null(response.Payload);
        Assert.Equal("not_modified", response.ErrorKind);
        Assert.Equal("\"v1\"", Assert.Single(handler.LastRequest!.Headers.IfNoneMatch).Tag);
    }

    [Fact]
    public async Task GetJsonDocumentIfChangedAsync_Ok_ReturnsPayloadAndETag()
    {
        var ok = HttpResponses.Ok("""{"a":1}""");
        ok.Headers.ETag = new System.Net.Http.Headers.EntityTagHeaderValue("\"v2\"");
        using var fixture = new DownloadFixture(ok);
        var (handler, client) = fixture;

        using var response = await client.GetJsonDocumentIfChangedAsync(JsonUri, etag: null, TestContext.Current.CancellationToken);

        Assert.True(response.IsSuccess);
        Assert.Equal("\"v2\"", response.ETag);
        Assert.Empty(handler.LastRequest!.Headers.IfNoneMatch);
    }

    [Fact]
    public async Task Requests_ThreeConsecutiveTransportFailures_OpenBreakerUntilDurationElapses()
    {
        var time = new MutableTimeProvider(DateTimeOffset.UtcNow);
        var handler = new QueueHandler { SendException = new HttpRequestException("連線失敗") };
        using var httpClient = new HttpClient(handler);
        var client = new HttpDownloadClient(httpClient, time);

        for (int i = 0; i < HostCircuitBreaker.FailureThreshold; i++)
        {
            using var failed = await client.GetJsonDocumentAsync(JsonUri, TestContext.Current.CancellationToken);
            Assert.False(failed.IsSuccess);
        }

        int sentBeforeOpen = handler.RequestCount;
        using (var blocked = await client.GetJsonDocumentAsync(JsonUri, TestContext.Current.CancellationToken))
        {
            Assert.Equal("transient", blocked.ErrorKind);
        }

        Assert.Equal(sentBeforeOpen, handler.RequestCount);

        time.Advance(HostCircuitBreaker.OpenDuration + TimeSpan.FromSeconds(1));
        using (await client.GetJsonDocumentAsync(JsonUri, TestContext.Current.CancellationToken))
        {
            Assert.True(handler.RequestCount > sentBeforeOpen);
        }
    }

    [Fact]
    public async Task Requests_ServerErrorsAfterAllRetries_OpenBreaker()
    {
        // 佇列為空時 QueueHandler 一律回 500
        var handler = new QueueHandler();
        using var httpClient = new HttpClient(handler);
        var client = new HttpDownloadClient(httpClient, TimeProvider.System);

        for (int i = 0; i < HostCircuitBreaker.FailureThreshold; i++)
        {
            using var failed = await client.GetJsonDocumentAsync(JsonUri, TestContext.Current.CancellationToken);
            Assert.Equal("transient", failed.ErrorKind);
        }

        int sentBeforeOpen = handler.RequestCount;
        using (await client.GetJsonDocumentAsync(JsonUri, TestContext.Current.CancellationToken))
        {
            Assert.Equal(sentBeforeOpen, handler.RequestCount);
        }
    }

    [Fact]
    public void HostCircuitBreaker_SuccessResetsCountAndHostsAreIndependent()
    {
        var time = new MutableTimeProvider(DateTimeOffset.UtcNow);
        var breaker = new HostCircuitBreaker(time);

        breaker.RecordFailure("a.example");
        breaker.RecordFailure("a.example");
        breaker.RecordSuccess("a.example");
        breaker.RecordFailure("a.example");
        Assert.False(breaker.IsOpen("a.example"));

        for (int i = 0; i < HostCircuitBreaker.FailureThreshold; i++)
        {
            breaker.RecordFailure("b.example");
        }

        Assert.True(breaker.IsOpen("B.EXAMPLE"));
        Assert.False(breaker.IsOpen("a.example"));
    }
}
