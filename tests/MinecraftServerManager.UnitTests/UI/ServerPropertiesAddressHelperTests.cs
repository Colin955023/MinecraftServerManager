using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Servers;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class ServerPropertiesAddressHelperTests
{
    [Fact]
    public async Task ReadAddressAsync_ValidProperties_ParsesIpAndPort()
    {
        var store = new StubPropertiesStore(new ServerPropertiesSnapshot(
            "Srv",
            ServerPropertiesReadStatus.Ok,
            "r1",
            new Dictionary<string, string>
            {
                ["server-ip"] = "  192.168.1.10  ",
                ["server-port"] = " 25570 ",
            }));

        var (ip, port) = await ServerPropertiesAddressHelper.ReadAddressAsync(store, "Srv", TestContext.Current.CancellationToken);

        Assert.Equal("192.168.1.10", ip);
        Assert.Equal("25570", port);
    }

    [Fact]
    public async Task ReadAddressAsync_UnreadableOrInvalidPort_FallsBackToDefaultPort()
    {
        var unreadableStore = new StubPropertiesStore(new ServerPropertiesSnapshot(
            "Srv",
            ServerPropertiesReadStatus.Missing,
            "r0",
            new Dictionary<string, string>()));
        var (ip1, port1) = await ServerPropertiesAddressHelper.ReadAddressAsync(unreadableStore, "Srv", TestContext.Current.CancellationToken);
        Assert.Equal(string.Empty, ip1);
        Assert.Equal(ServerDefaults.DefaultPort, port1);

        var badPortStore = new StubPropertiesStore(new ServerPropertiesSnapshot(
            "Srv",
            ServerPropertiesReadStatus.Ok,
            "r1",
            new Dictionary<string, string>
            {
                ["server-port"] = "not-a-number",
            }));
        var (ip2, port2) = await ServerPropertiesAddressHelper.ReadAddressAsync(badPortStore, "Srv", TestContext.Current.CancellationToken);
        Assert.Equal(string.Empty, ip2);
        Assert.Equal(ServerDefaults.DefaultPort, port2);
    }

    [Fact]
    public async Task ReadAddressAsync_StoreThrowsIoException_FallsBackSafely()
    {
        var store = new StubPropertiesStore(exception: new IOException("locked"));

        var (ip, port) = await ServerPropertiesAddressHelper.ReadAddressAsync(store, "Srv", TestContext.Current.CancellationToken);

        Assert.Equal(string.Empty, ip);
        Assert.Equal(ServerDefaults.DefaultPort, port);
    }

    private sealed class StubPropertiesStore(ServerPropertiesSnapshot? snapshot = null, Exception? exception = null) : IServerPropertiesStore
    {
        public Task<ServerPropertiesSnapshot> ReadAsync(string serverName, CancellationToken cancellationToken = default) =>
            exception is not null
                ? Task.FromException<ServerPropertiesSnapshot>(exception)
                : Task.FromResult(snapshot!);

        public Task<ServerPropertiesUpdateResult> UpdateAsync(string serverName, IReadOnlyDictionary<string, string> patches, string expectedRevision, CancellationToken cancellationToken = default) =>
            throw new NotSupportedException();
    }
}
