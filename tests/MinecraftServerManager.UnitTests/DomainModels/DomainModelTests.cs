using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;

namespace MinecraftServerManager.UnitTests.DomainModels;

public sealed class DomainModelTests
{
    [Theory]
    [InlineData("COM1")]
    [InlineData("COM1 .txt")]
    [InlineData("demo.")]
    [InlineData("servers.json")]
    [InlineData("servers_config.json")]
    [InlineData(".msm-delete-test")]
    public void ServerNameParse_WindowsReservedName_Throws(string invalidName) =>
        Assert.Throws<ArgumentException>(() => ServerName.Parse(invalidName));

    [Theory]
    [InlineData("paper", LoaderKind.Paper)]
    [InlineData(" NeoForge ", LoaderKind.NeoForge)]
    [InlineData("VANILLA", LoaderKind.Vanilla)]
    public void LoaderKindsTryParse_DefinedName_ReturnsKind(string value, LoaderKind expected)
    {
        Assert.True(LoaderKinds.TryParse(value, out var kind));
        Assert.Equal(expected, kind);
    }

    [Theory]
    [InlineData("2")]
    [InlineData("-1")]
    [InlineData("spigot")]
    [InlineData("Forge,Fabric")]
    [InlineData("")]
    [InlineData(null)]
    public void LoaderKindsTryParse_NumericOrUnknown_ReturnsUnknown(string? value)
    {
        Assert.False(LoaderKinds.TryParse(value, out var kind));
        Assert.Equal(LoaderKind.Unknown, kind);
        Assert.Equal(LoaderKind.Vanilla, LoaderKinds.ParseOrDefault(value, LoaderKind.Vanilla));
    }

    [Theory]
    [InlineData(LoaderKind.Paper, "paper")]
    [InlineData(LoaderKind.NeoForge, "neoforge")]
    [InlineData(LoaderKind.Quilt, "quilt")]
    public void LoaderKindsModrinthId_KnownKinds_RoundTrips(LoaderKind kind, string id)
    {
        Assert.Equal(id, LoaderKinds.ToModrinthId(kind));
        Assert.True(LoaderKinds.TryParseModrinthId(id.ToUpperInvariant(), out var parsed));
        Assert.Equal(kind, parsed);
    }

    [Theory]
    [InlineData("unknown")]
    [InlineData("datapack")]
    [InlineData("")]
    public void LoaderKindsTryParseModrinthId_NoMapping_ReturnsFalse(string id)
    {
        Assert.False(LoaderKinds.TryParseModrinthId(id, out var kind));
        Assert.Equal(LoaderKind.Unknown, kind);
    }

    [Fact]
    public void OnlineModVersionPrimaryFile_MultipleFiles_PrefersPrimaryJar()
    {
        var version = new OnlineModVersion(
            "id",
            "1.0",
            "範例",
            files: [
                new ModFile("metadata.txt"),
                new ModFile("primary.jar", IsPrimary: true),
                new ModFile("fallback.jar"),
            ]);

        Assert.Equal("primary.jar", version.PrimaryFile?.FileName);
    }

    [Fact]
    public void ServerConfig_SourceListMutated_KeepsCopiedJvmArgs()
    {
        var arguments = new List<string> { "-Xmx2G" };
        var config = new ServerConfig(
            ServerName.Parse("生存伺服器"),
            MinecraftVersion.Parse("1.21.1"),
            LoaderKind.Vanilla,
            "",
            2048,
            jvmArgs: arguments);

        arguments.Add("-Dexample=true");

        Assert.Single(config.JvmArgs);
    }

    [Fact]
    public void ServerCreationPlanCreate_ValidInput_BuildsConfig()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("測試計畫伺服器"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Fabric,
            loaderVersion: "0.15.7",
            memoryMaxMb: 4096,
            memoryMinMb: 2048,
            jvmArgs: ["-XX:+UseG1GC"]);

        var config = plan.Config.WithPath(@"C:\Servers\Test");
        Assert.Equal("測試計畫伺服器", config.Name.Value);
        Assert.Equal(4096, config.MemoryMaxMb);
        Assert.Equal(2048, config.MemoryMinMb);
        Assert.Equal(@"C:\Servers\Test", config.Path);
    }

    [Theory]
    [InlineData(2048, 2048, true)]
    [InlineData(4096, 2048, true)]
    [InlineData(1024, 2048, false)]
    public void ServerCreationPlanCreate_InvalidMemory_Throws(int maxMb, int minMb, bool shouldSucceed)
    {
        void act() => _ = ServerCreationPlan.Create(
            ServerName.Parse("MemTest"),
            MinecraftVersion.Parse("1.20.1"),
            LoaderKind.Vanilla,
            memoryMaxMb: maxMb,
            memoryMinMb: minMb);

        if (shouldSucceed)
        {
            act();
        }
        else
        {
            Assert.Throws<ArgumentException>(act);
        }
    }

    [Fact]
    public void OnlineModCompatibilityReport_Errors_DeterminesCompatibility()
    {
        var compatibleReport = new OnlineModCompatibilityReport([], [], [], []);
        Assert.Empty(compatibleReport.HardErrors);
        Assert.Empty(compatibleReport.EnvironmentErrors);

        var incompatibleReport = new OnlineModCompatibilityReport(["遊戲版本不相容", "缺少必要相依"], ["fabric-api"], [], ["遊戲版本不相容"]);
        Assert.NotEmpty(incompatibleReport.HardErrors);
        Assert.NotEmpty(incompatibleReport.EnvironmentErrors);

        var missingOnlyReport = new OnlineModCompatibilityReport(["缺少必要相依"], ["fabric-api"], [], []);
        Assert.Empty(missingOnlyReport.EnvironmentErrors);
    }

    [Fact]
    public void ServerConfig_InvalidConstructorBoundaries_ThrowsExpectedExceptions()
    {
        var validName = ServerName.Parse("邊界測試");
        var validVersion = MinecraftVersion.Parse("1.21.1");

        Assert.Throws<ArgumentException>(() => new ServerConfig(default, validVersion, LoaderKind.Vanilla, "", 2048));
        Assert.Throws<ArgumentException>(() => new ServerConfig(validName, default, LoaderKind.Vanilla, "", 2048));
        Assert.Throws<ArgumentOutOfRangeException>(() => new ServerConfig(validName, validVersion, (LoaderKind)999, "", 2048));
        Assert.Throws<ArgumentOutOfRangeException>(() => new ServerConfig(validName, validVersion, LoaderKind.Vanilla, "", 0));
        Assert.Throws<ArgumentOutOfRangeException>(() => new ServerConfig(validName, validVersion, LoaderKind.Vanilla, "", -512));
        Assert.Throws<ArgumentOutOfRangeException>(() => new ServerConfig(validName, validVersion, LoaderKind.Vanilla, "", 2048, memoryMinMb: 0));
        Assert.Throws<ArgumentOutOfRangeException>(() => new ServerConfig(validName, validVersion, LoaderKind.Vanilla, "", 2048, memoryMinMb: -128));
        Assert.Throws<ArgumentException>(() => new ServerConfig(validName, validVersion, LoaderKind.Vanilla, "", 1024, memoryMinMb: 2048));
    }

    [Fact]
    public void ServerConfig_NullStringsAndNullJvmArgs_NormalizesAndFilters()
    {
        var config = new ServerConfig(
            ServerName.Parse("正規化測試"),
            MinecraftVersion.Parse("1.21.1"),
            LoaderKind.Fabric,
            null!,
            4096,
            memoryMinMb: 1024,
            path: null!,
            jvmArgs: ["-XX:+UseG1GC", null!, "-Dfile.encoding=UTF-8"],
            backupPath: null!,
            javaPath: null!);

        Assert.Equal(string.Empty, config.LoaderVersion);
        Assert.Equal(string.Empty, config.Path);
        Assert.Equal(string.Empty, config.BackupPath);
        Assert.Equal(string.Empty, config.JavaPath);
        Assert.Equal(["-XX:+UseG1GC", "-Dfile.encoding=UTF-8"], config.JvmArgs);
    }

    [Fact]
    public void ServerConfig_WithMethods_PreservesOtherPropertiesAndValidates()
    {
        var original = new ServerConfig(
            ServerName.Parse("複製測試"),
            MinecraftVersion.Parse("1.20.4"),
            LoaderKind.Paper,
            "497",
            4096,
            memoryMinMb: 1024,
            path: @"C:\Servers\A",
            jvmArgs: ["-XX:+UseG1GC"],
            backupPath: @"C:\Backups\A",
            javaPath: @"C:\Java\jdk-21\bin\java.exe");

        ServerConfig withPath = original.WithPath(@"C:\Servers\B");
        Assert.Equal(@"C:\Servers\B", withPath.Path);
        Assert.Equal(original.BackupPath, withPath.BackupPath);
        Assert.Equal(original.JavaPath, withPath.JavaPath);
        Assert.Equal(original.JvmArgs, withPath.JvmArgs);

        ServerConfig withMemory = original.WithMemory(8192, 2048);
        Assert.Equal(8192, withMemory.MemoryMaxMb);
        Assert.Equal(2048, withMemory.MemoryMinMb);
        Assert.Equal(original.Path, withMemory.Path);
        Assert.Equal(original.JavaPath, withMemory.JavaPath);
        Assert.Throws<ArgumentException>(() => original.WithMemory(1024, 2048));

        ServerConfig withBackup = original.WithBackupPath(@"C:\Backups\B");
        Assert.Equal(@"C:\Backups\B", withBackup.BackupPath);
        Assert.Equal(original.LoaderVersion, withBackup.LoaderVersion);
        Assert.Equal(original.JavaPath, withBackup.JavaPath);

        ServerConfig withLoader = original.WithLoader(MinecraftVersion.Parse("1.21.1"), LoaderKind.NeoForge, "21.1.77");
        Assert.Equal(MinecraftVersion.Parse("1.21.1"), withLoader.MinecraftVersion);
        Assert.Equal(LoaderKind.NeoForge, withLoader.LoaderType);
        Assert.Equal("21.1.77", withLoader.LoaderVersion);
        Assert.Equal(original.MemoryMaxMb, withLoader.MemoryMaxMb);
        Assert.Equal(original.JavaPath, withLoader.JavaPath);

        ServerConfig withJava = original.WithJavaPath(@"C:\Java\jdk-17\bin\java.exe");
        Assert.Equal(@"C:\Java\jdk-17\bin\java.exe", withJava.JavaPath);
        Assert.Equal(original.Path, withJava.Path);
        Assert.Equal(original.MemoryMaxMb, withJava.MemoryMaxMb);
        Assert.Equal(string.Empty, original.WithJavaPath(string.Empty).JavaPath);

        ServerConfig sameCopy = original.WithPath(@"C:\Servers\A");
        Assert.True(original.Equals(sameCopy));
        Assert.Equal(original.GetHashCode(), sameCopy.GetHashCode());
        Assert.False(original.Equals(withPath));
        Assert.False(original.Equals(withJava));
    }

    [Fact]
    public void ServerConfig_BackupInterval_PreservedByWithMethodsAndAffectsEquality()
    {
        var original = TestServerConfigs.Create("排程測試").WithBackupInterval(6);

        Assert.Equal(6, original.BackupIntervalHours);
        Assert.All(
            new[]
            {
                original.WithPath(@"C:\Servers\Other"),
                original.WithMemory(4096, null),
                original.WithBackupPath(@"C:\Backups\Other"),
                original.WithLoader(MinecraftVersion.Parse("1.21.1"), LoaderKind.Fabric, "0.16.10"),
                original.WithMinecraftVersion(MinecraftVersion.Parse("1.21.1")),
                original.WithLoaderVersion("1.0"),
                original.WithJavaPath(@"C:\Java\java.exe"),
            },
            static copy => Assert.Equal(6, copy.BackupIntervalHours));

        var other = original.WithBackupInterval(12);
        Assert.False(original.Equals(other));
        Assert.True(original.Equals(other.WithBackupInterval(6)));
        Assert.Equal(original.GetHashCode(), other.WithBackupInterval(6).GetHashCode());
        Assert.Throws<ArgumentOutOfRangeException>(() => original.WithBackupInterval(5));
    }

    [Fact]
    public void ServerCreationPlanCreate_WithJavaPath_SetsConfigJavaPath()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("JavaPlanTest"),
            minecraftVersion: MinecraftVersion.Parse("1.21.1"),
            loaderType: LoaderKind.Paper,
            javaPath: @"C:\Java\jdk-21\bin\java.exe");

        Assert.Equal(@"C:\Java\jdk-21\bin\java.exe", plan.Config.JavaPath);
    }

    [Fact]
    public void ServerConfig_DerivedPropertiesAndWithJvmArgs_WorkCorrectly()
    {
        var config = new ServerConfig(
            ServerName.Parse("Derived"),
            MinecraftVersion.Parse("1.21.4"),
            LoaderKind.Paper,
            "100",
            memoryMaxMb: 4096,
            backupPath: @"C:\Backups",
            javaPath: @"C:\Java\bin\java.exe",
            backupIntervalHours: 6);

        Assert.Equal(ServerDefaults.DefaultMemoryMinMb, config.EffectiveMinMemoryMb);
        Assert.True(config.HasCustomJava);
        Assert.True(config.HasBackupPath);
        Assert.True(config.IsScheduledBackupEnabled);
        Assert.Equal(ServerDefaults.PluginsDirectoryName, config.ContentDirectoryName);
        Assert.True(config.SupportsCoreUpgrade);

        var updated = config.WithJvmArgs(["-XX:+UseZGC", "-Dfoo=bar"]);
        Assert.Equal(["-XX:+UseZGC", "-Dfoo=bar"], updated.JvmArgs);
        Assert.NotEqual(config, updated);
    }

    [Fact]
    public void LocalModInfo_DependenciesEqualityAndLoaderDescriptor_WorkCorrectly()
    {
        var a = new LocalModInfo { Id = "mod", LoaderType = LoaderKind.Fabric, Dependencies = ["dep-a", "dep-b"] };
        var b = new LocalModInfo { Id = "mod", LoaderType = LoaderKind.Fabric, Dependencies = ["dep-a", "dep-b"] };
        var c = new LocalModInfo { Id = "mod", LoaderType = LoaderKind.Fabric, Dependencies = ["dep-a", "dep-c"] };

        Assert.Equal(a, b);
        Assert.Equal(a.GetHashCode(), b.GetHashCode());
        Assert.NotEqual(a, c);
        Assert.Equal("Fabric", a.LoaderDisplayName);
        Assert.Equal(5, LoaderDescriptor.CreatableLoaders.Count);
        Assert.True(LoaderDescriptor.TryGetByMrpackDependencyKey("fabric-loader", out var desc));
        Assert.Equal(LoaderKind.Fabric, desc.Kind);
    }
}
