using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.UnitTests.Servers;

public sealed class ServerIntegrityServiceTests : IDisposable
{
    private readonly TempDirectory _testDirTemp = new("msm-integrity-tests-");
    private readonly string _testDir;
    private readonly ServerIntegrityService _integrityService;

    public ServerIntegrityServiceTests()
    {
        _testDir = _testDirTemp.FullName;
        _integrityService = new ServerIntegrityService();
    }

    public void Dispose() => _testDirTemp.Dispose();

    [Fact]
    public async Task CheckImportantFiles_NonExistentDirectory_ReturnsMissing()
    {
        string nonExistent = Path.Combine(_testDir, "DoesNotExist");
        var result = await _integrityService.CheckImportantFilesAsync(nonExistent, LoaderKind.Vanilla, TestContext.Current.CancellationToken);

        Assert.True(result.HasMissing);
        Assert.Contains(result.MissingFiles, static m => m.Contains("不存在"));
    }

    [Fact]
    public async Task CheckImportantFiles_VanillaServer_ChecksAllRequiredAndBundlerLibraries()
    {
        // 空目錄應列出缺少 server.jar 與 eula.txt
        var missingAll = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Vanilla, TestContext.Current.CancellationToken);
        Assert.True(missingAll.HasMissing);
        Assert.Contains("server.jar", missingAll.MissingFiles);
        Assert.Contains("eula.txt", missingAll.MissingFiles);

        // 僅有 server.jar 仍缺 eula.txt
        File.WriteAllText(Path.Combine(_testDir, "server.jar"), "dummy");
        var missingEula = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Vanilla, TestContext.Current.CancellationToken);
        Assert.True(missingEula.HasMissing);
        Assert.Equal(["eula.txt"], missingEula.MissingFiles);

        // 初次啟動前（尚未解包 versions/ 與 libraries/）具備 server.jar + eula.txt 即正常
        File.WriteAllText(Path.Combine(_testDir, "eula.txt"), "eula=true");
        var preBootValid = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Vanilla, TestContext.Current.CancellationToken);
        Assert.False(preBootValid.HasMissing);
        Assert.Empty(preBootValid.MissingFiles);

        // 已解包 versions/ 但缺少 libraries/*.jar 時應回報缺少 libraries
        Directory.CreateDirectory(Path.Combine(_testDir, "versions", "26.3"));
        var missingLibs = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Vanilla, TestContext.Current.CancellationToken);
        Assert.True(missingLibs.HasMissing);
        Assert.Contains("libraries", missingLibs.MissingFiles);

        string libDir = Path.Combine(_testDir, "libraries", "com", "mojang");
        Directory.CreateDirectory(libDir);
        File.WriteAllText(Path.Combine(libDir, "authlib.jar"), "dummy lib");
        var postBootValid = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Vanilla, TestContext.Current.CancellationToken);
        Assert.False(postBootValid.HasMissing);
    }

    [Fact]
    public async Task CheckImportantFiles_PaperServer_ChecksPaperJarEulaAndLibraries()
    {
        var missingResult = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Paper, TestContext.Current.CancellationToken);
        Assert.True(missingResult.HasMissing);
        Assert.Contains("paper.jar", missingResult.MissingFiles);
        Assert.Contains("eula.txt", missingResult.MissingFiles);

        File.WriteAllText(Path.Combine(_testDir, "paper-1.21.4-200.jar"), "dummy paper");
        File.WriteAllText(Path.Combine(_testDir, "eula.txt"), "eula=true");
        var validResult = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Paper, TestContext.Current.CancellationToken);
        Assert.False(validResult.HasMissing);

        // 存在空白 libraries/ 資料夾時仍必須包含有效 JAR
        Directory.CreateDirectory(Path.Combine(_testDir, "libraries"));
        var emptyLibsResult = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Paper, TestContext.Current.CancellationToken);
        Assert.True(emptyLibsResult.HasMissing);
        Assert.Contains("libraries", emptyLibsResult.MissingFiles);
    }

    [Fact]
    public async Task CheckImportantFiles_FabricServer_RequiresLaunchJarServerJarLibrariesAndEula()
    {
        var missingAll = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Fabric, TestContext.Current.CancellationToken);
        Assert.True(missingAll.HasMissing);
        Assert.Contains("fabric-server-launch.jar", missingAll.MissingFiles);
        Assert.Contains("server.jar", missingAll.MissingFiles);
        Assert.Contains("libraries", missingAll.MissingFiles);
        Assert.Contains("eula.txt", missingAll.MissingFiles);

        File.WriteAllText(Path.Combine(_testDir, "fabric-server-launch.jar"), "dummy fabric");
        File.WriteAllText(Path.Combine(_testDir, "server.jar"), "dummy server");
        File.WriteAllText(Path.Combine(_testDir, "eula.txt"), "eula=true");
        // libraries 有其他 jar 但缺少 net/fabricmc/fabric-loader
        string otherLib = Path.Combine(_testDir, "libraries", "org", "ow2", "asm");
        Directory.CreateDirectory(otherLib);
        File.WriteAllText(Path.Combine(otherLib, "asm.jar"), "dummy asm");

        var missingLoaderLib = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Fabric, TestContext.Current.CancellationToken);
        Assert.True(missingLoaderLib.HasMissing);
        Assert.Equal(["libraries/net/fabricmc/fabric-loader"], missingLoaderLib.MissingFiles);

        string fabricLoaderDir = Path.Combine(_testDir, "libraries", "net", "fabricmc", "fabric-loader", "0.16.10");
        Directory.CreateDirectory(fabricLoaderDir);
        File.WriteAllText(Path.Combine(fabricLoaderDir, "fabric-loader-0.16.10.jar"), "dummy loader");

        var validResult = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Fabric, TestContext.Current.CancellationToken);
        Assert.False(validResult.HasMissing);
        Assert.Empty(validResult.MissingFiles);
    }

    [Fact]
    public async Task CheckImportantFiles_QuiltServer_RequiresLaunchJarServerJarLibrariesAndEula()
    {
        File.WriteAllText(Path.Combine(_testDir, "quilt-server-launch.jar"), "dummy quilt");
        File.WriteAllText(Path.Combine(_testDir, "eula.txt"), "eula=true");

        var partialResult = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Quilt, TestContext.Current.CancellationToken);
        Assert.True(partialResult.HasMissing);
        Assert.Contains("server.jar", partialResult.MissingFiles);
        Assert.Contains("libraries", partialResult.MissingFiles);

        File.WriteAllText(Path.Combine(_testDir, "server.jar"), "dummy server");
        string quiltLoaderDir = Path.Combine(_testDir, "libraries", "org", "quiltmc", "quilt-loader", "0.29.2");
        Directory.CreateDirectory(quiltLoaderDir);
        File.WriteAllText(Path.Combine(quiltLoaderDir, "quilt-loader-0.29.2.jar"), "dummy quilt loader");

        var validResult = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Quilt, TestContext.Current.CancellationToken);
        Assert.False(validResult.HasMissing);
        Assert.Empty(validResult.MissingFiles);
    }

    [Fact]
    public async Task CheckImportantFiles_ForgeServer_ChecksAllLegacyAndModernShimStructures()
    {
        // 1. 安裝器不算伺服器 JAR
        File.WriteAllText(Path.Combine(_testDir, "forge-1.12.2-installer.jar"), "dummy installer");
        Assert.True((await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Forge, TestContext.Current.CancellationToken)).HasMissing);

        // 2. 舊版 Forge 僅有 forge*.jar 仍不足：須同時具備原版 server.jar、libraries/*.jar 與 eula.txt
        File.WriteAllText(Path.Combine(_testDir, "forge-1.12.2.jar"), "dummy forge jar");
        var incompleteLegacy = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Forge, TestContext.Current.CancellationToken);
        Assert.True(incompleteLegacy.HasMissing);
        Assert.Contains("server.jar", incompleteLegacy.MissingFiles);
        Assert.Contains("libraries", incompleteLegacy.MissingFiles);
        Assert.Contains("eula.txt", incompleteLegacy.MissingFiles);

        File.WriteAllText(Path.Combine(_testDir, "minecraft_server.1.12.2.jar"), "dummy vanilla");
        File.WriteAllText(Path.Combine(_testDir, "eula.txt"), "eula=true");
        string legacyLibDir = Path.Combine(_testDir, "libraries", "net", "minecraft");
        Directory.CreateDirectory(legacyLibDir);
        File.WriteAllText(Path.Combine(legacyLibDir, "launchwrapper.jar"), "dummy lib");

        var validLegacy = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Forge, TestContext.Current.CancellationToken);
        Assert.False(validLegacy.HasMissing);

        // 3. 現代 Forge（含 1.20.3+／26.x 的 -shim.jar 配置）：有 -shim.jar 不可跳過腳本、user_jvm_args.txt、libraries 與 win_args.txt 檢查
        File.Delete(Path.Combine(_testDir, "forge-1.12.2.jar"));
        File.Delete(Path.Combine(_testDir, "minecraft_server.1.12.2.jar"));
        File.WriteAllText(Path.Combine(_testDir, "forge-26.2-65.1.3-shim.jar"), "dummy shim");

        var incompleteShim = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Forge, TestContext.Current.CancellationToken);
        Assert.True(incompleteShim.HasMissing);
        Assert.Contains("start_server.bat / run.bat", incompleteShim.MissingFiles);
        Assert.Contains("user_jvm_args.txt", incompleteShim.MissingFiles);
        Assert.Contains("libraries/net/minecraftforge/forge", incompleteShim.MissingFiles);
        Assert.Contains("win_args.txt", incompleteShim.MissingFiles);

        File.WriteAllText(Path.Combine(_testDir, "start_server.bat"), "@echo off");
        File.WriteAllText(Path.Combine(_testDir, "user_jvm_args.txt"), "-Xmx2G");
        string forgeLibDir = Path.Combine(_testDir, "libraries", "net", "minecraftforge", "forge", "26.2-65.1.3");
        Directory.CreateDirectory(forgeLibDir);
        File.WriteAllText(Path.Combine(forgeLibDir, "win_args.txt"), "dummy args");
        File.WriteAllText(Path.Combine(forgeLibDir, "forge-26.2-65.1.3-universal.jar"), "dummy forge");

        var validModern = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.Forge, TestContext.Current.CancellationToken);
        Assert.False(validModern.HasMissing);
        Assert.Empty(validModern.MissingFiles);
    }

    [Fact]
    public async Task CheckImportantFiles_NeoForgeServer_RequiresScriptUserJvmArgsLibrariesAndWinArgs()
    {
        var missingResult = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.NeoForge, TestContext.Current.CancellationToken);
        Assert.True(missingResult.HasMissing);
        Assert.Contains("start_server.bat / run.bat", missingResult.MissingFiles);
        Assert.Contains("user_jvm_args.txt", missingResult.MissingFiles);
        Assert.Contains("libraries", missingResult.MissingFiles);
        Assert.Contains("win_args.txt", missingResult.MissingFiles);
        Assert.Contains("eula.txt", missingResult.MissingFiles);

        File.WriteAllText(Path.Combine(_testDir, "start_server.bat"), "dummy script");
        File.WriteAllText(Path.Combine(_testDir, "user_jvm_args.txt"), "-Xmx2048M");
        File.WriteAllText(Path.Combine(_testDir, "eula.txt"), "eula=true");
        string neoForgeLibDir = Path.Combine(_testDir, "libraries", "net", "neoforged", "neoforge", "21.1.77");
        Directory.CreateDirectory(neoForgeLibDir);
        File.WriteAllText(Path.Combine(neoForgeLibDir, "win_args.txt"), "dummy neoforge args");

        // 有 win_args.txt 但沒有任何函式庫 JAR 仍不算正常
        var missingJars = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.NeoForge, TestContext.Current.CancellationToken);
        Assert.True(missingJars.HasMissing);
        Assert.Contains("libraries", missingJars.MissingFiles);

        File.WriteAllText(Path.Combine(neoForgeLibDir, "neoforge-21.1.77-universal.jar"), "dummy neoforge jar");
        var validResult = await _integrityService.CheckImportantFilesAsync(_testDir, LoaderKind.NeoForge, TestContext.Current.CancellationToken);
        Assert.False(validResult.HasMissing);
        Assert.Empty(validResult.MissingFiles);
    }

    [Fact]
    public async Task CheckImportantFiles_UnknownLoader_RejectsScriptOnlyAndZeroByteJar()
    {
        // 僅有 run.bat 或 0 位元組 jar 不可視為正常
        File.WriteAllText(Path.Combine(_testDir, "run.bat"), "@echo off");
        File.WriteAllText(Path.Combine(_testDir, "custom-core.jar"), string.Empty);
        var invalidResult = await _integrityService.CheckImportantFilesAsync(_testDir, (LoaderKind)999, TestContext.Current.CancellationToken);
        Assert.True(invalidResult.HasMissing);
        Assert.Contains("server.jar", invalidResult.MissingFiles);
        Assert.Contains("eula.txt", invalidResult.MissingFiles);

        File.WriteAllText(Path.Combine(_testDir, "custom-core.jar"), "dummy jar");
        File.WriteAllText(Path.Combine(_testDir, "eula.txt"), "eula=true");
        var validResult = await _integrityService.CheckImportantFilesAsync(_testDir, (LoaderKind)999, TestContext.Current.CancellationToken);
        Assert.False(validResult.HasMissing);
        Assert.Empty(validResult.MissingFiles);
    }

    [Fact]
    public async Task CheckArchiveImportantFiles_DetectsMissingAndValidStructures()
    {
        string incompleteZip = Path.Combine(_testDir, "incomplete.zip");
        TestZip.Create(
            incompleteZip,
            ("quilt-server-launch.jar", "launch"),
            ("server.jar", "vanilla"),
            ("eula.txt", "eula=true"));

        var missing = await _integrityService.CheckArchiveImportantFilesAsync(incompleteZip, LoaderKind.Quilt, TestContext.Current.CancellationToken);
        Assert.True(missing.HasMissing);
        Assert.Contains("libraries", missing.MissingFiles);

        string completeZip = Path.Combine(_testDir, "complete.zip");
        TestZip.Create(
            completeZip,
            ("quilt-server-launch.jar", "launch"),
            ("server.jar", "vanilla"),
            ("eula.txt", "eula=true"),
            ("libraries/org/quiltmc/quilt-loader/0.29.2/quilt-loader-0.29.2.jar", "loader"));

        var valid = await _integrityService.CheckArchiveImportantFilesAsync(completeZip, LoaderKind.Quilt, TestContext.Current.CancellationToken);
        Assert.False(valid.HasMissing);
        Assert.Empty(valid.MissingFiles);
    }
}
