using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.UnitTests.Utilities;

public sealed class KeyedAsyncLockTests
{
    [Fact]
    public async Task AcquireAsync_SameKeyIgnoringCase_SerializesAndRemovesKeyAfterRelease()
    {
        var gates = new KeyedAsyncLock();
        var first = await gates.AcquireAsync("Server", TestContext.Current.CancellationToken);
        Task<KeyedAsyncLock.Releaser> second = gates.AcquireAsync("SERVER", TestContext.Current.CancellationToken);

        Assert.False(second.IsCompleted);
        Assert.Equal(1, gates.Count);

        first.Dispose();
        using (await second)
        {
            Assert.Equal(1, gates.Count);
        }

        Assert.Equal(0, gates.Count);
    }

    [Fact]
    public async Task AcquireAsync_CanceledWhileWaiting_ReleasesReference()
    {
        var gates = new KeyedAsyncLock();
        var held = await gates.AcquireAsync("a", TestContext.Current.CancellationToken);
        using var cts = new CancellationTokenSource();
        Task<KeyedAsyncLock.Releaser> waiting = gates.AcquireAsync("a", cts.Token);

        await cts.CancelAsync();
        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => waiting);

        held.Dispose();
        Assert.Equal(0, gates.Count);
    }

    [Fact]
    public async Task AcquireAsync_DifferentKeys_DoNotBlock()
    {
        var gates = new KeyedAsyncLock();
        using var a = await gates.AcquireAsync("a", TestContext.Current.CancellationToken);
        using var b = await gates.AcquireAsync("b", TestContext.Current.CancellationToken);

        Assert.Equal(2, gates.Count);
    }
}
