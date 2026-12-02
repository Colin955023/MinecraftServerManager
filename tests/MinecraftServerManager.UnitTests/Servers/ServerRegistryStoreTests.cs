using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.UnitTests.Servers;

public sealed class ServerRegistryStoreTests : IDisposable
{
    private readonly TempDirectory _temp = new("msm-registry-store-");

    public void Dispose() => _temp.Dispose();

    private string RegistryPath => Path.Combine(_temp.FullName, ServerDefaults.RegistryFileName);

    private ServerConfig Create(string name) => TestServerConfigs.Create(name, path: Path.Combine(_temp.FullName, name));

    [Fact]
    public void SetFindGetAll_MixedCase_RoundTrips()
    {
        var store = new ServerRegistryStore(_temp.FullName);
        store.Set("Alpha", Create("Alpha"));

        var found = store.Find("alpha");

        Assert.NotNull(found);
        Assert.Equal("Alpha", found.Name.Value);
        Assert.Single(store.GetAll());
        Assert.Equal(Path.Combine(_temp.FullName, "Alpha"), store.FindPath("ALPHA"));

        store.Remove("alpha");
        Assert.Null(store.Find("Alpha"));
        Assert.Empty(store.GetAll());
    }

    [Fact]
    public void GetAll_UnreadableRegistry_PreservesAsBadAndStartsEmpty()
    {
        File.WriteAllText(RegistryPath, "{ not valid json");
        var store = new ServerRegistryStore(_temp.FullName);

        Assert.Empty(store.GetAll());
        Assert.True(File.Exists(RegistryPath + ".bad"));
        Assert.Equal("{ not valid json", File.ReadAllText(RegistryPath + ".bad"));
    }

    [Fact]
    public void GetAll_ExternalModification_Reloads()
    {
        var store = new ServerRegistryStore(_temp.FullName);
        store.Set("Alpha", Create("Alpha"));
        Assert.Single(store.GetAll());

        var other = new ServerRegistryStore(_temp.FullName);
        other.Set("Beta", Create("Beta"));
        // 確保最後寫入時間與快取不同
        File.SetLastWriteTimeUtc(RegistryPath, DateTime.UtcNow.AddMinutes(1));

        Assert.Equal(2, store.GetAll().Count);
    }

    [Fact]
    public void Update_SingleChange_WritesOnce()
    {
        var store = new ServerRegistryStore(_temp.FullName);
        store.Set("Seed", Create("Seed"));
        var before = new DateTime(2020, 1, 1, 0, 0, 0, DateTimeKind.Utc);
        File.SetLastWriteTimeUtc(RegistryPath, before);
        var reread = new ServerRegistryStore(_temp.FullName);

        int count = reread.Update(registry =>
        {
            registry["A"] = ServerConfigPayload.FromDomain(Create("A"));
            registry["B"] = ServerConfigPayload.FromDomain(Create("B"));
            return registry.Count;
        });

        Assert.Equal(3, count);
        Assert.Equal(3, reread.GetAll().Count);
        Assert.NotEqual(before, File.GetLastWriteTimeUtc(RegistryPath));
    }

    [Fact]
    public void SetAndFind_JavaPath_RoundTripsAndLegacyRegistryDefaultsToEmpty()
    {
        const string customJava = @"C:\Java\jdk-21\bin\java.exe";
        var store = new ServerRegistryStore(_temp.FullName);
        store.Set("CustomJava", Create("CustomJava").WithJavaPath(customJava));
        store.Set("AutoJava", Create("AutoJava"));

        var reloaded = new ServerRegistryStore(_temp.FullName);
        Assert.Equal(customJava, reloaded.Find("CustomJava")!.JavaPath);
        Assert.Equal(string.Empty, reloaded.Find("AutoJava")!.JavaPath);

        // 模擬舊版 servers.json 缺少 javaPath 欄位時應預設還原為空字串
        string legacyJson = """
            {
              "Legacy": {
                "name": "Legacy",
                "minecraftVersion": "1.21.4",
                "loaderType": "Vanilla",
                "loaderVersion": "",
                "memoryMaxMb": 2048,
                "memoryMinMb": null,
                "path": "C:\\Servers\\Legacy",
                "jvmArgs": [],
                "backupPath": ""
              }
            }
            """;
        File.WriteAllText(RegistryPath, legacyJson);
        var legacyStore = new ServerRegistryStore(_temp.FullName);
        Assert.Equal(string.Empty, legacyStore.Find("Legacy")!.JavaPath);
        Assert.Equal(0, legacyStore.Find("Legacy")!.BackupIntervalHours);
    }

    [Fact]
    public void SetAndFind_BackupInterval_RoundTripsOmitsZeroAndRejectsInvalid()
    {
        var store = new ServerRegistryStore(_temp.FullName);
        store.Set("Hourly", Create("Hourly").WithBackupInterval(3));
        store.Set("Off", Create("Off"));

        string json = File.ReadAllText(RegistryPath);
        Assert.Equal(1, json.Split("backupIntervalHours").Length - 1);
        var reloaded = new ServerRegistryStore(_temp.FullName);
        Assert.Equal(3, reloaded.Find("Hourly")!.BackupIntervalHours);
        Assert.Equal(0, reloaded.Find("Off")!.BackupIntervalHours);

        // 手動竄改為不支援的間隔時應回復為關閉，而非拋例外導致整份清單失效
        File.WriteAllText(RegistryPath, json.Replace("\"backupIntervalHours\": 3", "\"backupIntervalHours\": 5", StringComparison.Ordinal));
        File.SetLastWriteTimeUtc(RegistryPath, DateTime.UtcNow.AddMinutes(1));
        var tampered = new ServerRegistryStore(_temp.FullName);
        Assert.Equal(0, tampered.Find("Hourly")!.BackupIntervalHours);
        Assert.Equal(2, tampered.GetAll().Count);
    }
}
