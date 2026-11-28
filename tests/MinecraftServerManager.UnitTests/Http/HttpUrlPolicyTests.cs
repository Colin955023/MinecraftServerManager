using System.Net;
using System.Net.Sockets;
using MinecraftServerManager.Infrastructure.Http;

namespace MinecraftServerManager.UnitTests.Http;

public sealed class HttpUrlPolicyTests
{
    [Theory]
    [InlineData("8.8.8.8")]
    [InlineData("1.1.1.1")]
    [InlineData("2606:4700:4700::1111")]
    [InlineData("2002:0808:0808::1")]
    [InlineData("64:ff9b::808:808")]
    public void IsPublicAddress_PublicAddresses_ReturnsTrue(string text) =>
        Assert.True(HttpUrlPolicy.IsPublicAddress(IPAddress.Parse(text)));

    [Theory]
    [InlineData("127.0.0.1")]
    [InlineData("10.0.0.1")]
    [InlineData("192.168.1.1")]
    [InlineData("169.254.169.254")]
    [InlineData("::1")]
    [InlineData("fc00::1")]
    [InlineData("fe80::1")]
    [InlineData("2002:0a00:0001::1")]
    [InlineData("64:ff9b::a00:1")]
    [InlineData("::ffff:127.0.0.1")]
    [InlineData("240.0.0.1")]
    [InlineData("255.255.255.255")]
    [InlineData("192.88.99.1")]
    [InlineData("64:ff9b:1::a00:1")]
    [InlineData("2001:10::1")]
    [InlineData("2001:20::1")]
    public void IsPublicAddress_NonPublicAddresses_ReturnsFalse(string text) =>
        Assert.False(HttpUrlPolicy.IsPublicAddress(IPAddress.Parse(text)));

    [Fact]
    public void InterleaveAddressFamilies_AlternatesStartingWithFirstFamily()
    {
        IPAddress[] input = [IPAddress.Parse("2606:4700::1"), IPAddress.Parse("2606:4700::2"), IPAddress.Parse("8.8.8.8"), IPAddress.Parse("8.8.4.4"), IPAddress.Parse("2606:4700::3")];

        var ordered = HttpUrlPolicy.InterleaveAddressFamilies(input);

        Assert.Equal(["2606:4700::1", "8.8.8.8", "2606:4700::2", "8.8.4.4", "2606:4700::3"], ordered.Select(static a => a.ToString()));
    }

    [Fact]
    public async Task ConnectAsync_FirstAddressHangs_StaggeredSecondAttemptWinsAndLoserIsDisposed()
    {
        var hanging = new TaskCompletionSource<Stream>(TaskCreationOptions.RunContinuationsAsynchronously);
        var lateStream = new TrackingStream();
        var winner = new TrackingStream();
        var attempted = new List<string>();

        var stream = await HttpUrlPolicy.ConnectAsync(
            new DnsEndPoint("dual.example", 443),
            static (_, _) => Task.FromResult(new[] { IPAddress.Parse("2606:4700::1"), IPAddress.Parse("8.8.8.8") }),
            (target, ct) =>
            {
                lock (attempted)
                {
                    attempted.Add(target.Address.ToString());
                }

                return target.AddressFamily == AddressFamily.InterNetworkV6
                    ? new ValueTask<Stream>(hanging.Task)
                    : new ValueTask<Stream>(winner);
            },
            TimeSpan.FromMilliseconds(20),
            TestContext.Current.CancellationToken);

        Assert.Same(winner, stream);
        Assert.Equal(["2606:4700::1", "8.8.8.8"], attempted);

        // 落敗嘗試稍後才連上，仍須被釋放
        hanging.SetResult(lateStream);
        await lateStream.Disposed.WaitAsync(TimeSpan.FromSeconds(5), TestContext.Current.CancellationToken);
    }

    [Fact]
    public async Task ConnectAsync_AllAttemptsFail_AggregatesEveryFailure()
    {
        var exception = await Assert.ThrowsAsync<HttpRequestException>(async () =>
            await HttpUrlPolicy.ConnectAsync(
                new DnsEndPoint("down.example", 443),
                static (_, _) => Task.FromResult(new[] { IPAddress.Parse("8.8.8.8"), IPAddress.Parse("1.1.1.1") }),
                static (_, _) => ValueTask.FromException<Stream>(new SocketException((int)SocketError.ConnectionRefused)),
                TimeSpan.FromSeconds(10),
                TestContext.Current.CancellationToken));

        var aggregate = Assert.IsType<AggregateException>(exception.InnerException);
        Assert.Equal(2, aggregate.InnerExceptions.Count);
        Assert.All(aggregate.InnerExceptions, static e => Assert.IsType<SocketException>(e));
    }

    private sealed class TrackingStream : MemoryStream
    {
        private readonly TaskCompletionSource _disposed = new(TaskCreationOptions.RunContinuationsAsynchronously);

        public Task Disposed => _disposed.Task;

        protected override void Dispose(bool disposing)
        {
            _disposed.TrySetResult();
            base.Dispose(disposing);
        }
    }

    [Fact]
    public async Task ConnectAsync_MixedPublicAndPrivateAddresses_RejectsEntireBatch()
    {
        var exception = await Assert.ThrowsAsync<HttpSecurityException>(async () =>
            await HttpUrlPolicy.ConnectAsync(
                new DnsEndPoint("mixed.example", 443),
                (_, _) => Task.FromResult(new[]
                {
                    IPAddress.Parse("8.8.8.8"),
                    IPAddress.Parse("10.0.0.1"),
                }),
                TestContext.Current.CancellationToken));

        Assert.Contains("非公開", exception.Message);
    }

    [Fact]
    public async Task ConnectAsync_DnsResolutionFailure_ThrowsRetryableHttpRequestException()
    {
        int attempts = 0;

        var exception = await Assert.ThrowsAsync<HttpRequestException>(async () =>
            await HttpUrlPolicy.ConnectAsync(
                new DnsEndPoint("transient-dns.example", 443),
                (_, _) =>
                {
                    attempts++;
                    throw new SocketException((int)SocketError.TryAgain);
                },
                TestContext.Current.CancellationToken));

        Assert.Equal(1, attempts);
        Assert.IsType<SocketException>(exception.InnerException);
    }
}
