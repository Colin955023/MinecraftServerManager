using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.UnitTests.Servers;

public sealed class ServerPlayerConfigStoreTests : IDisposable
{
    private readonly TempDirectory _testDirTemp = new("msm_player_store_tests_");
    private readonly string _testDir;
    private readonly ServerPlayerConfigStore _store;

    public ServerPlayerConfigStoreTests()
    {
        _testDir = _testDirTemp.FullName;
        _store = new ServerPlayerConfigStore();
    }

    public void Dispose() => _testDirTemp.Dispose();

    [Fact]
    public async Task LoadBundleAsync_WhenDirectoryHasNoJsonFiles_ReturnsEmptyCollections()
    {
        var bundle = await _store.LoadBundleAsync(_testDir, TestContext.Current.CancellationToken);

        Assert.NotNull(bundle);
        Assert.Empty(bundle.UserCache);
        Assert.Empty(bundle.Operators);
        Assert.Empty(bundle.Whitelist);
        Assert.Empty(bundle.BannedPlayers);
        Assert.Empty(bundle.BannedIps);
    }

    [Fact]
    public async Task LoadBundleAsync_ExistingUserCache_ReadsEntries()
    {
        await File.WriteAllTextAsync(
            Path.Combine(_testDir, "usercache.json"),
            """[{"name":"PlayerA","uuid":"11111111-2222-3333-4444-555555555555","expiresOn":"2026-12-01 00:00:00 +0800"}]""",
            TestContext.Current.CancellationToken);

        var bundle = await _store.LoadBundleAsync(_testDir, TestContext.Current.CancellationToken);

        Assert.Equal(
            new ServerUserCacheEntry("PlayerA", "11111111-2222-3333-4444-555555555555", "2026-12-01 00:00:00 +0800"),
            Assert.Single(bundle.UserCache));
    }

    [Fact]
    public async Task SaveBundleAsync_AndLoadBundleAsync_ShouldRoundTripCorrectly()
    {
        var originalBundle = new ServerPlayerConfigBundle(
            UserCache:
            [
                new ServerUserCacheEntry("PlayerA", "11111111-2222-3333-4444-555555555555", "2026-10-18 20:00:00 +0800")
            ],
            Operators:
            [
                new ServerOperatorEntry("11111111-2222-3333-4444-555555555555", "PlayerA", 4, false)
            ],
            Whitelist:
            [
                new ServerWhitelistEntry("11111111-2222-3333-4444-555555555555", "PlayerA")
            ],
            BannedPlayers:
            [
                new ServerBannedPlayerEntry("22222222-3333-4444-5555-666666666666", "GrieferB", "2026-10-18 20:30:00 +0800", "Server", "forever", "Cheat")
            ],
            BannedIps:
            [
                new ServerBannedIpEntry("192.168.1.100", "2026-10-18 20:30:00 +0800", "Server", "forever", "Spam")
            ]);

        await _store.SaveBundleAsync(_testDir, originalBundle, TestContext.Current.CancellationToken);

        var loaded = await _store.LoadBundleAsync(_testDir, TestContext.Current.CancellationToken);

        var item = Assert.Single(loaded.Operators);
        Assert.Equal("PlayerA", item.Name);
        Assert.Equal("11111111-2222-3333-4444-555555555555", loaded.Operators[0].Uuid);
        Assert.Equal(4, loaded.Operators[0].Level);
        Assert.False(loaded.Operators[0].BypassesPlayerLimit);

        var item_2 = Assert.Single(loaded.Whitelist);
        Assert.Equal("PlayerA", item_2.Name);

        var item_3 = Assert.Single(loaded.BannedPlayers);
        Assert.Equal("GrieferB", item_3.Name);
        Assert.Equal("Cheat", loaded.BannedPlayers[0].Reason);

        var item_4 = Assert.Single(loaded.BannedIps);
        Assert.Equal("192.168.1.100", item_4.Ip);
        Assert.Equal("Spam", loaded.BannedIps[0].Reason);

        // usercache.json 由伺服器維護，儲存時不得覆寫
        Assert.Empty(loaded.UserCache);
        Assert.False(File.Exists(Path.Combine(_testDir, "usercache.json")));

        // 驗證 ops.json 檔案存在且為合法 JSON 陣列
        string opsPath = Path.Combine(_testDir, "ops.json");
        Assert.True(File.Exists(opsPath));
        string opsJson = await File.ReadAllTextAsync(opsPath, TestContext.Current.CancellationToken);
        Assert.StartsWith("[", opsJson.Trim(), StringComparison.Ordinal);
        Assert.Contains("\"bypassesPlayerLimit\": false", opsJson, StringComparison.Ordinal);
    }

    [Theory]
    [InlineData("ops.json")]
    [InlineData("whitelist.json")]
    [InlineData("banned-players.json")]
    [InlineData("banned-ips.json")]
    public async Task LoadBundleAsync_CorruptRequiredJson_BacksUpBadAndThrowsInvalidDataException(string fileName)
    {
        string path = Path.Combine(_testDir, fileName);
        await File.WriteAllTextAsync(path, "{ broken json", TestContext.Current.CancellationToken);

        await Assert.ThrowsAsync<InvalidDataException>(() =>
            _store.LoadBundleAsync(_testDir, TestContext.Current.CancellationToken));

        Assert.True(File.Exists(path + ".bad"));
    }

    [Theory]
    [InlineData("ops.json")]
    [InlineData("whitelist.json")]
    [InlineData("banned-players.json")]
    [InlineData("banned-ips.json")]
    public async Task LoadBundleAsync_LockedRequiredJson_ThrowsIOException(string fileName)
    {
        string path = Path.Combine(_testDir, fileName);
        await File.WriteAllTextAsync(path, "[]", TestContext.Current.CancellationToken);

        using (new FileStream(path, FileMode.Open, FileAccess.ReadWrite, FileShare.None))
        {
            await Assert.ThrowsAsync<IOException>(() =>
                _store.LoadBundleAsync(_testDir, TestContext.Current.CancellationToken));
        }
    }

    [Fact]
    public async Task LoadBundleAsync_ZeroByteRequiredAndCorruptUserCache_ReturnsEmpty()
    {
        await File.WriteAllTextAsync(Path.Combine(_testDir, "ops.json"), string.Empty, TestContext.Current.CancellationToken);
        await File.WriteAllTextAsync(Path.Combine(_testDir, "usercache.json"), "{ invalid", TestContext.Current.CancellationToken);

        var bundle = await _store.LoadBundleAsync(_testDir, TestContext.Current.CancellationToken);

        Assert.Empty(bundle.Operators);
        Assert.Empty(bundle.UserCache);
        Assert.Single(Directory.GetFiles(_testDir, "usercache.json*.bad*"));
    }
}
