using System.IO.Compression;
using System.Text;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Mods;

namespace MinecraftServerManager.UnitTests.Mods;

public sealed class LocalModScannerTests : IDisposable
{
    private readonly TempDirectory _testDirTemp = new("msm_test_scanner_");
    private readonly string _testDir;
    private readonly string _modsDir;

    public LocalModScannerTests()
    {
        _testDir = _testDirTemp.FullName;
        _modsDir = Path.Combine(_testDir, "mods");
        Directory.CreateDirectory(_modsDir);
    }

    public void Dispose() => _testDirTemp.Dispose();

    [Fact]
    public async Task ScanMods_FabricModJson_ExtractsMetadata()
    {
        string jarPath = Path.Combine(_modsDir, "fabric-example-1.0.0.jar");
        TestZip.Create(jarPath, ("fabric.mod.json", """
        {
            "schemaVersion": 1,
            "id": "fabric_example",
            "version": "1.0.0",
            "name": "Fabric Example Mod",
            "description": "An example mod for fabric",
            "authors": ["TestAuthor"],
            "depends": {
                "fabricloader": ">=0.15.0",
                "minecraft": "~1.20.1"
            }
        }
        """));
        var scanner = new LocalModScanner();
        var mods = await scanner.ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken);

        var mod = Assert.Single(mods);
        Assert.Equal("fabric_example", mod.Id);
        Assert.Equal("Fabric Example Mod", mod.Name);
        Assert.Equal("1.0.0", mod.Version);
        Assert.Equal(ModPlatform.Local, mod.Platform);
        Assert.Equal(LoaderKind.Fabric, mod.LoaderType);
        Assert.Equal("TestAuthor", mod.Author);
        Assert.Equal("1.20.1", mod.MinecraftVersion);
    }

    [Theory]
    [InlineData("fabric.mod.json", true)]
    [InlineData("fabric.mod.json", false)]
    [InlineData("quilt.mod.json", true)]
    [InlineData("quilt.mod.json", false)]
    public async Task ScanMods_JsonDescriptor_WithOrWithoutBom_ExtractsMetadata(string descriptor, bool withBom)
    {
        string json = descriptor == "fabric.mod.json"
            ? """{"schemaVersion":1,"id":"bom_mod","version":"2.0.0","name":"Bom Mod"}"""
            : """{"schema_version":1,"quilt_loader":{"id":"bom_mod","version":"2.0.0","metadata":{"name":"Bom Mod"}}}""";
        TestZip.Create(Path.Combine(_modsDir, "bom-mod.jar"), (descriptor, (withBom ? "\uFEFF" : "") + json));

        var mods = await new LocalModScanner().ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken);

        var mod = Assert.Single(mods);
        Assert.Equal("bom_mod", mod.Id);
        Assert.Equal("Bom Mod", mod.Name);
        Assert.Equal("2.0.0", mod.Version);
    }

    [Fact]
    public async Task ScanMods_RepeatedScan_ReusesIndexInstance()
    {
        TestZip.Create(Path.Combine(_modsDir, "reuse-mod.jar"), ("fabric.mod.json", """{"schemaVersion":1,"id":"reuse","version":"1.0","name":"Reuse"}"""));
        var scanner = new LocalModScanner();

        var first = await scanner.ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken);
        File.Delete(Path.Combine(_modsDir, "reuse-mod.jar"));
        var second = await scanner.ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken);

        Assert.Single(first);
        Assert.Empty(second);
    }

    [Fact]
    public async Task ScanMods_WithoutComputingHashes_SkipsColdHashButReusesCachedHash()
    {
        TestZip.Create(Path.Combine(_modsDir, "lazy.jar"), ("fabric.mod.json", """{"schemaVersion":1,"id":"lazy","version":"1.0","name":"Lazy"}"""));
        var scanner = new LocalModScanner();
        var ct = TestContext.Current.CancellationToken;

        var cold = Assert.Single(await scanner.ScanModsAsync(_modsDir, computeMissingHashes: false, ct));
        var full = Assert.Single(await scanner.ScanModsAsync(_modsDir, computeMissingHashes: true, ct));
        var warm = Assert.Single(await new LocalModScanner().ScanModsAsync(_modsDir, computeMissingHashes: false, ct));

        Assert.Empty(cold.CurrentHash);
        Assert.Empty(cold.HashAlgorithm);
        Assert.NotEmpty(full.CurrentHash);
        Assert.Equal(full.CurrentHash, warm.CurrentHash);
        Assert.Equal(full.HashAlgorithm, warm.HashAlgorithm);
    }

    [Fact]
    public async Task ScanMods_CacheDirectoryDeletedBetweenScans_RecreatesIndex()
    {
        TestZip.Create(Path.Combine(_modsDir, "first.jar"), ("fabric.mod.json", """{"schemaVersion":1,"id":"first","version":"1.0","name":"First"}"""));
        var scanner = new LocalModScanner();
        await scanner.ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken);

        string cacheDir = Path.Combine(_modsDir, ".modcache");
        Directory.Delete(cacheDir, recursive: true);
        TestZip.Create(Path.Combine(_modsDir, "second.jar"), ("fabric.mod.json", """{"schemaVersion":1,"id":"second","version":"1.0","name":"Second"}"""));
        var mods = await scanner.ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken);

        Assert.Equal(2, mods.Count);
        Assert.True(File.Exists(Path.Combine(cacheDir, "mod_index.json")));
    }

    [Fact]
    public async Task ScanMods_ForgeModsToml_ExtractsMetadata()
    {
        string jarPath = Path.Combine(_modsDir, "forge-mod-2.0.0.jar.disabled");
        TestZip.Create(jarPath, ("META-INF/mods.toml", """
        modLoader="javafml"
        loaderVersion="[47,)"
        [[mods]]
        modId="forge_test"
        version="2.0.0"
        displayName="Forge Test Mod"
        authors="ForgeDev"
        description="A test mod for Forge"
        """));
        var scanner = new LocalModScanner();
        var mods = await scanner.ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken);

        var mod = Assert.Single(mods);
        Assert.Equal("forge_test", mod.Id);
        Assert.Equal("Forge Test Mod", mod.Name);
        Assert.Equal("2.0.0", mod.Version);
        Assert.Equal(ModPlatform.Local, mod.Platform);
        Assert.Equal(LoaderKind.Forge, mod.LoaderType);
        Assert.Equal("ForgeDev", mod.Author);
        Assert.Equal(ModStatus.Disabled, mod.Status);
    }

    [Fact]
    public async Task ScanMods_NoMetadata_InfersFromFileName()
    {
        string jarPath = Path.Combine(_modsDir, "jei-1.20.1-forge-15.2.0.27.jar");
        TestZip.Create(jarPath, ("META-INF/MANIFEST.MF", "Manifest-Version: 1.0\r\n"));
        var scanner = new LocalModScanner();
        var mods = await scanner.ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken);

        var mod = Assert.Single(mods);
        Assert.Equal("jei", mod.Id);
        Assert.Equal("jei", mod.Name);
        Assert.Equal("1.20.1-forge-15.2.0.27", mod.Version);
        Assert.Equal(ModStatus.Enabled, mod.Status);
    }

    [Fact]
    public async Task ScanMods_ForgeTomlDependencies_ExtractsMinecraftVersion()
    {
        string jarPath = Path.Combine(_modsDir, "complex-forge-mod.jar");
        TestZip.Create(jarPath, ("META-INF/mods.toml", $"""
        modLoader="javafml"
        loaderVersion="[47,)"
        [[mods]]
        modId="complex_mod"
        version="1.5.0"
        displayName="§aComplex §eMod"
        description="A mod with \u001b[31mcolor\u001b[0m"

        [[dependencies.complex_mod]]
        modId="forge"
        mandatory=true
        versionRange="[47.1.0,)"

        [[dependencies.complex_mod]]
        modId="minecraft"
        mandatory=true
        versionRange="[1.20.1, 1.21)"
        ordering="NONE"
        side="BOTH"
        """));
        var scanner = new LocalModScanner();
        var mods = await scanner.ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken);

        var mod = Assert.Single(mods);
        Assert.Equal("complex_mod", mod.Id);
        Assert.Equal("Complex Mod", mod.Name);
        Assert.Equal("A mod with color", mod.Description);
        Assert.Equal("1.20.1", mod.MinecraftVersion);
    }

    [Fact]
    public async Task ScanMods_JarInJar_ExtractsNestedMetadata()
    {
        string jarPath = Path.Combine(_modsDir, "connector-root.jar");
        using (var fileStream = new FileStream(jarPath, FileMode.Create))
        using (var archive = new ZipArchive(fileStream, ZipArchiveMode.Create))
        {
            var manifestEntry = archive.CreateEntry("META-INF/MANIFEST.MF");
            using (var writer = new StreamWriter(manifestEntry.Open(), Encoding.UTF8))
            {
                writer.WriteLine("Manifest-Version: 1.0");
                writer.WriteLine("Jar-In-Jar: META-INF/jarjar/nested-mod.jar");
            }

            var nestedEntry = archive.CreateEntry("META-INF/jarjar/nested-mod.jar");
            using var nestedStream = nestedEntry.Open();
            using var nestedArchive = new ZipArchive(nestedStream, ZipArchiveMode.Create, leaveOpen: true);
            var fabricEntry = nestedArchive.CreateEntry("fabric.mod.json");
            using var fabricWriter = new StreamWriter(fabricEntry.Open(), Encoding.UTF8);
            fabricWriter.Write("""
                {
                    "schemaVersion": 1,
                    "id": "nested_mod",
                    "version": "1.0.0-beta.1",
                    "name": "Nested Fabric Mod",
                    "depends": {
                        "minecraft": "1.20.1"
                    }
                }
                """);
        }
        var scanner = new LocalModScanner();
        var mods = await scanner.ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken);

        var mod = Assert.Single(mods);
        Assert.Equal("nested_mod", mod.Id);
        Assert.Equal("Nested Fabric Mod", mod.Name);
        Assert.Equal("1.0.0-beta.1", mod.Version);
        Assert.Equal("1.20.1", mod.MinecraftVersion);
    }

    [Fact]
    public async Task ScanMods_LegacyModIndexFormat_ParsesAndNormalizes()
    {
        string jarPath = Path.Combine(_modsDir, "legacy-mod-1.0.jar");
        TestZip.Create(jarPath, ("fabric.mod.json", """
        {
            "schemaVersion": 1,
            "id": "legacy-mod",
            "name": "Legacy Mod",
            "version": "1.0.0"
        }
        """));

        FileInfo fileInfo = new(jarPath);
        ModIndexPersistence persistence = new(_modsDir);
        Dictionary<string, string> legacyMeta = new(StringComparer.OrdinalIgnoreCase)
        {
            ["id"] = "legacy-mod",
            ["name"] = "Legacy Mod",
            ["version"] = "未知",
            ["mc_version"] = "unknown",
            ["loader_type"] = "未知"
        };
        persistence.CacheMetadata(Path.GetFileName(jarPath), legacyMeta, fileInfo.Length, fileInfo.LastWriteTimeUtc.Ticks);
        persistence.Flush();

        LocalModScanner scanner = new();
        IReadOnlyList<LocalModInfo> mods = await scanner.ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken);

        LocalModInfo mod = Assert.Single(mods);
        Assert.Equal("legacy-mod", mod.Id);
        // 邊界後備依然產出一致的 "未知" 顯示，不致擲出例外且能正常運作
        Assert.Equal("未知", mod.Version);
        Assert.Equal("未知", mod.MinecraftVersion);
        Assert.Equal(LoaderKind.Unknown, mod.LoaderType);
    }

    [Fact]
    public async Task ScanMods_NeoForgeToml_SkipsCommentsAndReportsNeoForge()
    {
        TestZip.Create(Path.Combine(_modsDir, "neo-1.0.jar"), ("META-INF/neoforge.mods.toml", """"
        # modId="commented_out"
        [[mods]]
        modId="neo_mod"
        # displayName="Wrong Name"
        displayName="Neo Mod"
        version="1.0"
        description="""line\none"""
        """"));

        var mod = Assert.Single(await new LocalModScanner().ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal("neo_mod", mod.Id);
        Assert.Equal("Neo Mod", mod.Name);
        Assert.Equal(LoaderKind.NeoForge, mod.LoaderType);
        Assert.Equal("line\none", mod.Description);
    }

    [Fact]
    public async Task ScanMods_QuiltModJson_ReadsQuiltLoader()
    {
        TestZip.Create(Path.Combine(_modsDir, "quilt-mod.jar"), ("quilt.mod.json", """
        {
            "schema_version": 1,
            "quilt_loader": {
                "id": "quilt_mod",
                "version": "3.1.0",
                "metadata": { "name": "Quilt Mod", "description": "desc", "contributors": { "Alice": "Owner" } },
                "depends": [ "quilt_loader", { "id": "minecraft", "versions": ">=1.20.1" } ]
            }
        }
        """));

        var mod = Assert.Single(await new LocalModScanner().ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal("quilt_mod", mod.Id);
        Assert.Equal("Quilt Mod", mod.Name);
        Assert.Equal("3.1.0", mod.Version);
        Assert.Equal(LoaderKind.Quilt, mod.LoaderType);
        Assert.Equal("Alice", mod.Author);
        Assert.Equal("1.20.1", mod.MinecraftVersion);
    }

    [Fact]
    public async Task ScanMods_McModInfoV2WrongValueKinds_ParsesSafely()
    {
        TestZip.Create(Path.Combine(_modsDir, "legacy.jar"), ("mcmod.info", """
        {"modListVersion":2,"modList":[{"modid":"legacy_mod","name":"Legacy","version":5,"mcversion":"1.7.10","authorList":["Bob",3]}]}
        """));

        var mod = Assert.Single(await new LocalModScanner().ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal("legacy_mod", mod.Id);
        Assert.Equal("Legacy", mod.Name);
        Assert.Equal(LoaderKind.Forge, mod.LoaderType);
        Assert.Equal("Bob", mod.Author);
        Assert.Equal("1.7.10", mod.MinecraftVersion);
    }

    [Fact]
    public async Task ScanMods_PaperPluginYaml_ExtractsMetadataAndIgnoresNestedDescriptions()
    {
        string pluginsDir = Path.Combine(_testDir, "plugins");
        Directory.CreateDirectory(pluginsDir);
        string jarPath = Path.Combine(pluginsDir, "essentials-paper-2.20.1.jar");
        TestZip.Create(jarPath, ("paper-plugin.yml", """
        name: EssentialsX
        version: '2.20.1'
        description: "Core server utilities # keep hash"
        authors: [Alice, "Bob, Jr."]
        api-version: '1.21'
        dependencies:
          server:
            Vault:
              load: BEFORE
        commands:
          spawn:
            description: Nested command description should be ignored
        """));

        var scanner = new LocalModScanner();
        var plugins = await scanner.ScanModsAsync(pluginsDir, cancellationToken: TestContext.Current.CancellationToken);

        var plugin = Assert.Single(plugins);
        Assert.Equal("EssentialsX", plugin.Id);
        Assert.Equal("EssentialsX", plugin.Name);
        Assert.Equal("2.20.1", plugin.Version);
        Assert.Equal(LoaderKind.Paper, plugin.LoaderType);
        Assert.Equal("Core server utilities # keep hash", plugin.Description);
        Assert.Equal("Alice, Bob, Jr.", plugin.Author);
        Assert.Equal("1.21", plugin.MinecraftVersion);
        Assert.Equal(ModStatus.Enabled, plugin.Status);
    }

    [Fact]
    public async Task ScanMods_PluginYaml_ExtractsMultilineAuthorsAndEscapedQuotes()
    {
        string jarPath = Path.Combine(_modsDir, "my-bukkit-plugin.jar.disabled");
        TestZip.Create(jarPath, ("plugin.yml", """
        # Spigot/Bukkit plugin descriptor
        name: MyPlugin # inline comment
        version: 1.4.0
        description: 'It''s a great plugin'
        author: MainDev
        authors:
          - DevOne # first contributor
          - 'DevTwo'
        api-version: 1.20.4
        """));

        var plugin = Assert.Single(await new LocalModScanner().ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal("MyPlugin", plugin.Id);
        Assert.Equal("MyPlugin", plugin.Name);
        Assert.Equal("1.4.0", plugin.Version);
        Assert.Equal(LoaderKind.Paper, plugin.LoaderType);
        Assert.Equal("It's a great plugin", plugin.Description);
        Assert.Equal("MainDev, DevOne, DevTwo", plugin.Author);
        Assert.Equal("1.20.4", plugin.MinecraftVersion);
        Assert.Equal(ModStatus.Disabled, plugin.Status);
    }

    [Fact]
    public async Task ScanMods_BothPaperAndBukkitYaml_PrefersPaperPluginYaml()
    {
        string jarPath = Path.Combine(_modsDir, "dual-plugin.jar");
        TestZip.Create(
            jarPath,
            ("plugin.yml", "name: LegacyName\nversion: 1.0.0\n"),
            ("paper-plugin.yml", """
            name: PaperName
            version: 2.0.0
            description: |
              First line
              Second line
            authors:
            - ZeroIndentAuthor
            api-version: 1.21.4
            """));

        var plugin = Assert.Single(await new LocalModScanner().ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal("PaperName", plugin.Id);
        Assert.Equal("PaperName", plugin.Name);
        Assert.Equal("2.0.0", plugin.Version);
        Assert.Equal("First line Second line", plugin.Description);
        Assert.Equal("ZeroIndentAuthor", plugin.Author);
        Assert.Equal("1.21.4", plugin.MinecraftVersion);
        Assert.Equal(LoaderKind.Paper, plugin.LoaderType);
    }

    [Fact]
    public async Task ScanMods_PaperFilenameWithoutDescriptor_DetectsPaperLoader()
    {
        string jarPath = Path.Combine(_modsDir, "custom-paper-1.2.3.jar");
        TestZip.Create(jarPath, ("META-INF/MANIFEST.MF", "Manifest-Version: 1.0\r\n"));

        var plugin = Assert.Single(await new LocalModScanner().ScanModsAsync(_modsDir, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Equal(LoaderKind.Paper, plugin.LoaderType);
    }
}
