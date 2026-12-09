using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Mods;

namespace MinecraftServerManager.UnitTests.Mods;

public sealed class ModDependencyPlannerTests
{
    [Fact]
    public void EvaluateCompatibility_AllMatch_IsCompatible()
    {
        var planner = new ModDependencyPlanner(new StubModrinthClient());
        var targetVersion = new OnlineModVersion(
            versionId: "v1",
            versionNumber: "1.0",
            displayName: "Mod 1.0",
            gameVersions: ["1.20.1"],
            loaders: ["fabric"],
            versionType: "release",
            datePublished: "",
            files: [new ModFile("mod.jar", "https://example.com/mod.jar", true, 100, new Dictionary<string, string>())],
            dependencies: [new OnlineModDependency("fabric-api", ModDependencyType.Required)]);

        var installedMods = new List<LocalModInfo>
        {
            new() { Id = "fabric-api", Name = "Fabric API", FileName = "fabric-api.jar", Version = "0.92.0", MinecraftVersion = "1.20.1", LoaderType = LoaderKind.Fabric, Platform = ModPlatform.Local, Status = ModStatus.Enabled }
        };

        var report = planner.EvaluateCompatibility(targetVersion, "1.20.1", LoaderKind.Fabric, CreateSnapshot(installedMods));

        Assert.Empty(report.HardErrors);
        Assert.Empty(report.MissingRequiredDependencies);
    }

    [Fact]
    public async Task CreateInstalledSnapshot_IsImmutableAndSafeForConcurrentEvaluation()
    {
        var planner = new ModDependencyPlanner(new StubModrinthClient());
        var installedMods = new List<LocalModInfo>
        {
            new() { Id = "fabric-api", Name = "Fabric API", FileName = "fabric-api.jar", Version = "0.92.0", MinecraftVersion = "1.20.1", LoaderType = LoaderKind.Fabric }
        };
        InstalledModSnapshot snapshot = planner.CreateInstalledSnapshot(installedMods);
        installedMods.Clear();
        var targetVersion = new OnlineModVersion(
            versionId: "v1",
            versionNumber: "1.0",
            displayName: "Mod 1.0",
            gameVersions: ["1.20.1"],
            loaders: ["fabric"],
            versionType: "release",
            dependencies: [new OnlineModDependency("fabric-api", ModDependencyType.Required)]);

        OnlineModCompatibilityReport[] reports = await Task.WhenAll(Enumerable.Range(0, 4).Select(_ => Task.Run(
            () => planner.EvaluateCompatibility(targetVersion, "1.20.1", LoaderKind.Fabric, snapshot))));

        Assert.All(reports, report => Assert.Empty(report.HardErrors));
    }

    [Theory]
    [InlineData("forge", LoaderKind.Fabric, "1.20.1", "", false, "載入器")]
    [InlineData("fabric", LoaderKind.Fabric, "1.20.1", "unsupported", false, "僅支援用戶端")]
    [InlineData("fabric", LoaderKind.Quilt, "1.20.1", "", true, null)]
    [InlineData("forge", LoaderKind.NeoForge, "1.20.1", "", true, null)]
    [InlineData("forge", LoaderKind.Paper, "1.20.1", "", false, "不支援")]
    [InlineData("paper", LoaderKind.Paper, "1.21.4", "", true, null)]
    [InlineData("spigot", LoaderKind.Paper, "1.21.4", "", true, null)]
    [InlineData("bukkit", LoaderKind.Paper, "1.21.4", "", true, null)]
    public void EvaluateCompatibility_LoaderAndEnvironmentMatrix_MatchesExpectation(
        string modLoader,
        LoaderKind serverLoader,
        string mcVersion,
        string serverSide,
        bool expectCompatible,
        string? expectedErrorSubstring)
    {
        var planner = new ModDependencyPlanner(new StubModrinthClient());
        var targetVersion = new OnlineModVersion(
            versionId: "v1",
            versionNumber: "1.0",
            displayName: "Test Mod",
            gameVersions: [mcVersion],
            loaders: [modLoader],
            versionType: "release");

        var report = planner.EvaluateCompatibility(targetVersion, mcVersion, serverLoader, CreateSnapshot([]), serverSide: serverSide);
        var environmentErrors = planner.EvaluateEnvironment(targetVersion, mcVersion, serverLoader, serverSide);

        Assert.Equal(report.EnvironmentErrors, environmentErrors);

        if (expectCompatible)
        {
            Assert.Empty(report.HardErrors);
        }
        else
        {
            Assert.NotEmpty(report.HardErrors);
            if (expectedErrorSubstring is not null)
            {
                Assert.Contains(report.HardErrors, e => e.Contains(expectedErrorSubstring, StringComparison.Ordinal));
            }
        }
    }

    [Fact]
    public void EvaluateCompatibility_MissingRequiredDependency_ReportsMissing()
    {
        var planner = new ModDependencyPlanner(new StubModrinthClient());
        var targetVersion = new OnlineModVersion(
            versionId: "v1",
            versionNumber: "1.0",
            displayName: "Mod 1.0",
            gameVersions: ["1.20.1"],
            loaders: ["fabric"],
            versionType: "release",
            dependencies: [new OnlineModDependency("cloth-config", ModDependencyType.Required)]);

        var report = planner.EvaluateCompatibility(targetVersion, "1.20.1", LoaderKind.Fabric, CreateSnapshot([]));

        Assert.NotEmpty(report.HardErrors);
        Assert.Contains("cloth-config", report.MissingRequiredDependencies);
    }

    [Fact]
    public void EvaluateCompatibility_IncompatibleModInstalled_ReportsError()
    {
        var planner = new ModDependencyPlanner(new StubModrinthClient());
        var targetVersion = new OnlineModVersion(
            versionId: "v1",
            versionNumber: "1.0",
            displayName: "Mod 1.0",
            gameVersions: ["1.20.1"],
            loaders: ["fabric"],
            versionType: "release",
            dependencies: [new OnlineModDependency("optifine", ModDependencyType.Incompatible)]);

        var installedMods = new List<LocalModInfo>
        {
            new() { Id = "optifine", Name = "OptiFine", FileName = "optifine.jar", Version = "1.20.1", MinecraftVersion = "1.20.1", LoaderType = LoaderKind.Fabric, Platform = ModPlatform.Local, Status = ModStatus.Enabled }
        };

        var report = planner.EvaluateCompatibility(targetVersion, "1.20.1", LoaderKind.Fabric, CreateSnapshot(installedMods));

        Assert.NotEmpty(report.HardErrors);
        Assert.Contains("optifine", report.IncompatibleInstalled);
    }

    [Fact]
    public async Task ResolveDependenciesRecursivelyAsync_WideLevels_KeepsBreadthFirstOrderAndDedupesWithinLevel()
    {
        var stubClient = new StubModrinthClient();
        static OnlineModVersion Version(string id, params string[] deps) => new(
            $"ver-{id}", "1.0", id,
            gameVersions: ["1.20.1"],
            loaders: ["fabric"],
            versionType: "release",
            dependencies: [.. deps.Select(static d => new OnlineModDependency(d, ModDependencyType.Required))],
            files: [new ModFile($"{id}.jar", $"https://example.com/{id}.jar", true, 100, new Dictionary<string, string>())]);

        // 第一層 a～f；a 與 b 都相依 shared，第二層只應查一次
        string[] firstLevel = ["a", "b", "c", "d", "e", "f"];
        foreach (string id in firstLevel)
        {
            stubClient.Versions[id] = [id is "a" or "b" ? Version(id, "shared") : Version(id)];
        }

        stubClient.Versions["shared"] = [Version("shared")];

        var result = await new ModDependencyPlanner(stubClient).ResolveDependenciesRecursivelyAsync(
            [.. firstLevel.Select(static id => new OnlineModDependency(id, ModDependencyType.Required)), new OnlineModDependency("a", ModDependencyType.Required)],
            serverMinecraftVersion: "1.20.1",
            serverLoader: LoaderKind.Fabric,
            installedSnapshot: CreateSnapshot([]),
            cancellationToken: TestContext.Current.CancellationToken);

        Assert.Equal(["ver-a", "ver-b", "ver-c", "ver-d", "ver-e", "ver-f", "ver-shared"], result.Select(static r => r.TargetVersion.VersionId));
        Assert.Equal(1, stubClient.RequestedProjects.Count(static p => p == "shared"));
        Assert.Equal(1, stubClient.RequestedProjects.Count(static p => p == "a"));
    }

    [Fact]
    public async Task ResolveDependenciesRecursivelyAsync_MaxItems_StopsInQueueOrder()
    {
        var stubClient = new StubModrinthClient();
        foreach (string id in new[] { "a", "b", "c" })
        {
            stubClient.Versions[id] = [new OnlineModVersion($"ver-{id}", "1.0", id, gameVersions: ["1.20.1"], loaders: ["fabric"], versionType: "release",
                files: [new ModFile($"{id}.jar", $"https://example.com/{id}.jar", true, 100, new Dictionary<string, string>())])];
        }

        var result = await new ModDependencyPlanner(stubClient).ResolveDependenciesRecursivelyAsync(
            [new("a", ModDependencyType.Required), new("b", ModDependencyType.Required), new("c", ModDependencyType.Required)],
            serverMinecraftVersion: "1.20.1",
            serverLoader: LoaderKind.Fabric,
            installedSnapshot: CreateSnapshot([]),
            maxItems: 2,
            cancellationToken: TestContext.Current.CancellationToken);

        Assert.Equal(["ver-a", "ver-b"], result.Select(static r => r.TargetVersion.VersionId));
    }

    [Fact]
    public async Task ResolveDependenciesRecursivelyAsync_CyclicTree_ResolvesOnce()
    {
        var stubClient = new StubModrinthClient();
        var planner = new ModDependencyPlanner(stubClient);

        // 模擬專案相依結構：
        // mod-a 相依於 mod-b (Required)
        // mod-b 相依於 mod-c (Required) 與 已安裝的 mod-installed (Required)
        // mod-c 相依於 mod-a (循環相依，應被防禦略過)
        var versionB = new OnlineModVersion(
            "ver-b", "1.0", "Mod B",
            dependencies: [
                new OnlineModDependency("mod-c", ModDependencyType.Required),
                new OnlineModDependency("mod-installed", ModDependencyType.Required)
            ],
            files: [new ModFile("mod-b.jar", "https://example.com/mod-b.jar", true, 100, new Dictionary<string, string>())]);

        var versionC = new OnlineModVersion(
            "ver-c", "1.0", "Mod C",
            dependencies: [
                new OnlineModDependency("mod-a", ModDependencyType.Required) // 循環指向起點
            ],
            files: [new ModFile("mod-c.jar", "https://example.com/mod-c.jar", true, 100, new Dictionary<string, string>())]);

        stubClient.Versions["mod-b"] = [versionB];
        stubClient.Versions["mod-c"] = [versionC];

        var installedMods = new List<LocalModInfo>
        {
            new() { Id = "mod-installed", Name = "Mod Installed", FileName = "mod-installed.jar", Version = "1.0", MinecraftVersion = "1.20.1", LoaderType = LoaderKind.Fabric, Platform = ModPlatform.Local, Status = ModStatus.Enabled }
        };

        var initialDeps = new List<OnlineModDependency>
        {
            new("mod-b", ModDependencyType.Required)
        };

        var result = await planner.ResolveDependenciesRecursivelyAsync(
            initialDeps,
            serverMinecraftVersion: "1.20.1",
            serverLoader: LoaderKind.Fabric,
            installedSnapshot: CreateSnapshot(installedMods),
            cancellationToken: TestContext.Current.CancellationToken);

        // 應成功解析出 mod-b 與 mod-c，且略過已安裝相容的 mod-installed 與循環的 mod-a
        Assert.Equal(2, result.Count);
        Assert.Contains(result, static v => v.TargetVersion.VersionId == "ver-b" && v.Action == ModInstallAction.Install);
        Assert.Contains(result, static v => v.TargetVersion.VersionId == "ver-c" && v.Action == ModInstallAction.Install);
    }

    [Fact]
    public async Task ResolveDependenciesRecursivelyAsync_WhenInstalledModOutdated_PlansUpdate()
    {
        var stubClient = new StubModrinthClient();
        var planner = new ModDependencyPlanner(stubClient);

        var versionDepNew = new OnlineModVersion(
            "ver-dep-new", "2.0.0", "Dep Mod",
            gameVersions: ["1.20.1"],
            loaders: ["fabric"],
            files: [new ModFile("dep-2.0.0.jar", "https://example.com/dep-2.0.0.jar", true, 100, new Dictionary<string, string>())]);

        stubClient.Versions["dep-mod"] = [versionDepNew];

        var installedMods = new List<LocalModInfo>
        {
            new() { Id = "dep-mod", Name = "Dep Mod", FileName = "dep-1.0.0.jar", Version = "1.0.0", MinecraftVersion = "1.20.1", LoaderType = LoaderKind.Fabric, Platform = ModPlatform.Local, Status = ModStatus.Enabled }
        };

        var result = await planner.ResolveDependenciesRecursivelyAsync(
            [new OnlineModDependency("dep-mod", ModDependencyType.Required)],
            serverMinecraftVersion: "1.20.1",
            serverLoader: LoaderKind.Fabric,
            installedSnapshot: CreateSnapshot(installedMods),
            cancellationToken: TestContext.Current.CancellationToken);

        // 應標記為 Update，且關聯既有本地模組
        var plan = Assert.Single(result);
        Assert.Equal(ModInstallAction.Update, plan.Action);
        Assert.Equal("ver-dep-new", plan.TargetVersion.VersionId);
        Assert.NotNull(plan.ExistingLocalMod);
        Assert.Equal("1.0.0", plan.ExistingLocalMod.Version);
    }

    [Fact]
    public void EvaluateCompatibility_WellKnownModAlias_RecognizesInstalled()
    {
        var planner = new ModDependencyPlanner(new StubModrinthClient());
        // 相依項為 Modrinth Project ID: P7dR8mAc (Fabric API)
        var targetVersion = new OnlineModVersion(
            versionId: "v1",
            versionNumber: "1.0",
            displayName: "Some Mod",
            gameVersions: ["1.20.1"],
            loaders: ["fabric"],
            versionType: "release",
            dependencies: [new OnlineModDependency("P7dR8mAc", ModDependencyType.Required)]);

        // 本地安裝的模組 ID 為 fabric-api
        var installedMods = new List<LocalModInfo>
        {
            new() { Id = "fabric-api", Name = "Fabric API", FileName = "fabric-api.jar", Version = "0.92.0", MinecraftVersion = "1.20.1", LoaderType = LoaderKind.Fabric, Platform = ModPlatform.Local, Status = ModStatus.Enabled }
        };

        var report = planner.EvaluateCompatibility(targetVersion, "1.20.1", LoaderKind.Fabric, CreateSnapshot(installedMods));

        Assert.Empty(report.HardErrors);
        Assert.Empty(report.MissingRequiredDependencies);
    }

    [Fact]
    public async Task ResolveDependenciesRecursivelyAsync_ReleaseAndBeta_PrefersRelease()
    {
        var stubClient = new StubModrinthClient();
        var planner = new ModDependencyPlanner(stubClient);

        var betaVersion = new OnlineModVersion(
            "ver-beta", "2.0-beta", "Mod Beta",
            gameVersions: ["1.20.1"],
            loaders: ["fabric"],
            versionType: "beta",
            files: [new ModFile("beta.jar", "https://example.com/beta.jar", true, 100, new Dictionary<string, string>())]);

        var releaseVersion = new OnlineModVersion(
            "ver-release", "1.9.0", "Mod Release",
            gameVersions: ["1.20.1"],
            loaders: ["fabric"],
            versionType: "release",
            files: [new ModFile("release.jar", "https://example.com/release.jar", true, 100, new Dictionary<string, string>())]);

        stubClient.Versions["target-dep"] = [betaVersion, releaseVersion];

        var result = await planner.ResolveDependenciesRecursivelyAsync(
            [new OnlineModDependency("target-dep", ModDependencyType.Required)],
            serverMinecraftVersion: "1.20.1",
            serverLoader: LoaderKind.Fabric,
            installedSnapshot: CreateSnapshot([]),
            cancellationToken: TestContext.Current.CancellationToken);

        var plan = Assert.Single(result);
        Assert.Equal("ver-release", plan.TargetVersion.VersionId);
    }

    private static InstalledModSnapshot CreateSnapshot(IReadOnlyList<LocalModInfo> installedMods) =>
        new ModDependencyPlanner(new StubModrinthClient()).CreateInstalledSnapshot(installedMods);

    private static ModFile JarFile(string name, string sha1 = "") =>
        new(name, $"https://example.com/{name}", true, 100, sha1.Length == 0 ? new Dictionary<string, string>() : new Dictionary<string, string> { ["sha1"] = sha1 });

    [Fact]
    public async Task ResolveDependenciesRecursivelyAsync_InstalledModWithWhitespaceInName_MatchesAndUpgradesCorrectly()
    {
        var stubClient = new StubModrinthClient();
        stubClient.Versions["fabric-api"] =
        [
            new OnlineModVersion("ver-new", "0.95.0", "Fabric API", gameVersions: ["1.20.1"], loaders: ["fabric"], files: [JarFile("fabric-api-0.95.0.jar")])
        ];

        var installed = new List<LocalModInfo>
        {
            new() { Id = "fabric-api", Name = "Fabric API", FileName = "fabric-api-0.90.0.jar", Version = "0.90.0", MinecraftVersion = "1.20.1", LoaderType = LoaderKind.Fabric, Status = ModStatus.Enabled }
        };

        var result = await new ModDependencyPlanner(stubClient).ResolveDependenciesRecursivelyAsync(
            [new OnlineModDependency("fabric-api", ModDependencyType.Required)],
            "1.20.1",
            LoaderKind.Fabric,
            CreateSnapshot(installed),
            cancellationToken: TestContext.Current.CancellationToken);

        var plan = Assert.Single(result);
        Assert.Equal(ModInstallAction.Update, plan.Action);
        Assert.Equal("ver-new", plan.TargetVersion.VersionId);
        Assert.NotNull(plan.ExistingLocalMod);
        Assert.Equal("Fabric API", plan.ExistingLocalMod.Name);
    }

    [Fact]
    public async Task ResolveDependenciesRecursivelyAsync_NewerInstalled_DoesNotDowngrade()
    {
        var stubClient = new StubModrinthClient();
        stubClient.Versions["dep-mod"] = [new OnlineModVersion("ver-old", "1.0.0", "Dep", gameVersions: ["1.20.1"], loaders: ["fabric"], files: [JarFile("dep-1.0.0.jar")])];
        var installed = new List<LocalModInfo> { new() { Id = "dep-mod", Name = "Dep", FileName = "dep-2.0.0.jar", Version = "2.0.0", MinecraftVersion = "1.20.1", LoaderType = LoaderKind.Fabric, Status = ModStatus.Enabled } };

        var result = await new ModDependencyPlanner(stubClient).ResolveDependenciesRecursivelyAsync(
            [new OnlineModDependency("dep-mod", ModDependencyType.Required)], "1.20.1", LoaderKind.Fabric, CreateSnapshot(installed),
            cancellationToken: TestContext.Current.CancellationToken);

        Assert.Empty(result);
    }

    [Fact]
    public async Task ResolveDependenciesRecursivelyAsync_SameVersionInstalled_ExpandsChildren()
    {
        var stubClient = new StubModrinthClient();
        stubClient.Versions["lib-a"] = [new OnlineModVersion("ver-a", "1.0", "Lib A", gameVersions: ["1.20.1"], loaders: ["fabric"],
            dependencies: [new OnlineModDependency("lib-b", ModDependencyType.Required)], files: [JarFile("lib-a.jar", "abc")])];
        stubClient.Versions["lib-b"] = [new OnlineModVersion("ver-b", "1.0", "Lib B", gameVersions: ["1.20.1"], loaders: ["fabric"], files: [JarFile("lib-b.jar")])];
        var installed = new List<LocalModInfo> { new() { Id = "lib-a", Name = "Lib A", FileName = "lib-a.jar", Version = "1.0", MinecraftVersion = "1.20.1", LoaderType = LoaderKind.Fabric, Status = ModStatus.Enabled, CurrentHash = "abc", HashAlgorithm = "sha1" } };

        var result = await new ModDependencyPlanner(stubClient).ResolveDependenciesRecursivelyAsync(
            [new OnlineModDependency("lib-a", ModDependencyType.Required)], "1.20.1", LoaderKind.Fabric, CreateSnapshot(installed),
            cancellationToken: TestContext.Current.CancellationToken);

        var plan = Assert.Single(result);
        Assert.Equal("ver-b", plan.TargetVersion.VersionId);
    }

    [Fact]
    public async Task ResolveDependenciesRecursivelyAsync_DisabledModsAndRoot_IgnoresThem()
    {
        var stubClient = new StubModrinthClient();
        stubClient.Versions["dep-mod"] = [new OnlineModVersion("ver-dep", "1.0", "Dep", gameVersions: ["1.20.1"], loaders: ["fabric"],
            dependencies: [new OnlineModDependency("root-mod", ModDependencyType.Required)], files: [JarFile("dep.jar")])];
        stubClient.Versions["root-mod"] = [new OnlineModVersion("ver-root", "1.0", "Root", gameVersions: ["1.20.1"], loaders: ["fabric"], files: [JarFile("root.jar")])];
        var installed = new List<LocalModInfo> { new() { Id = "dep-mod", Name = "Dep", FileName = "dep.jar.disabled", Version = "1.0", MinecraftVersion = "1.20.1", LoaderType = LoaderKind.Fabric, Status = ModStatus.Disabled } };

        var result = await new ModDependencyPlanner(stubClient).ResolveDependenciesRecursivelyAsync(
            [new OnlineModDependency("dep-mod", ModDependencyType.Required)], "1.20.1", LoaderKind.Fabric, CreateSnapshot(installed), rootProjectId: "root-mod",
            cancellationToken: TestContext.Current.CancellationToken);

        var plan = Assert.Single(result);
        Assert.Equal(ModInstallAction.Install, plan.Action);
        Assert.Equal("ver-dep", plan.TargetVersion.VersionId);
    }

    [Theory]
    [InlineData("1.20.1", true)]
    [InlineData("1.20.10", false)]
    public async Task ResolveDependenciesRecursivelyAsync_NeoForge_FallsBackToForgeOnlyOn1201(string mcVersion, bool expectResolved)
    {
        var stubClient = new StubModrinthClient();
        stubClient.LoaderVersions["forge-lib|forge"] = [new OnlineModVersion("ver-forge", "1.0", "Forge Lib", gameVersions: [mcVersion], loaders: ["forge"], files: [JarFile("forge-lib.jar")])];

        var result = await new ModDependencyPlanner(stubClient).ResolveDependenciesRecursivelyAsync(
            [new OnlineModDependency("forge-lib", ModDependencyType.Required)], mcVersion, LoaderKind.NeoForge, CreateSnapshot([]),
            cancellationToken: TestContext.Current.CancellationToken);

        Assert.Equal(expectResolved, result.Count == 1);
        Assert.Equal(expectResolved, stubClient.RequestedLoaders.Contains(LoaderKind.Forge));
    }

    [Fact]
    public async Task ResolveDependenciesRecursivelyAsync_NoMatchingVersion_ReturnsNothing()
    {
        var stubClient = new StubModrinthClient();
        stubClient.Versions["dep-mod"] = [new OnlineModVersion("ver-forge", "1.0", "Dep", gameVersions: ["1.20.1"], loaders: ["forge"], files: [JarFile("dep.jar")])];

        var result = await new ModDependencyPlanner(stubClient).ResolveDependenciesRecursivelyAsync(
            [new OnlineModDependency("dep-mod", ModDependencyType.Required)], "1.20.1", LoaderKind.Fabric, CreateSnapshot([]),
            cancellationToken: TestContext.Current.CancellationToken);

        Assert.Empty(result);
    }

    [Fact]
    public async Task ResolveDependenciesRecursivelyAsync_PaperWithSpigotDependency_ResolvesSuccessfully()
    {
        var stubClient = new StubModrinthClient();
        stubClient.LoaderVersions["vault|paper"] =
        [
            new OnlineModVersion("ver-vault", "1.7.3", "Vault", gameVersions: ["1.21.4"], loaders: ["spigot", "bukkit"], files: [JarFile("Vault.jar")])
        ];

        var result = await new ModDependencyPlanner(stubClient).ResolveDependenciesRecursivelyAsync(
            [new OnlineModDependency("vault", ModDependencyType.Required)],
            "1.21.4",
            LoaderKind.Paper,
            CreateSnapshot([]),
            cancellationToken: TestContext.Current.CancellationToken);

        var plan = Assert.Single(result);
        Assert.Equal("ver-vault", plan.TargetVersion.VersionId);
        Assert.Equal(ModInstallAction.Install, plan.Action);
    }
}
