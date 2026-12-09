using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Servers;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.UnitTests.Servers;

public sealed class ServerManagerTests : IDisposable
{
    private readonly TempDirectory _testRootTemp = new("msm-servermgr-tests-");
    private readonly string _testRoot;
    private readonly ServerManager _manager;

    public ServerManagerTests()
    {
        _testRoot = _testRootTemp.FullName;
        _manager = TestServerManagers.Create(_testRoot);
    }

    public void Dispose() => _testRootTemp.Dispose();

    [Fact]
    public async Task CreateServerAsync_ValidPlan_WritesDefaultFilesAndRegistry()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("Survival-1"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 4096,
            memoryMinMb: 2048);

        var result = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(result.Completed);
        Assert.NotNull(result.Config);
        Assert.Equal("Survival-1", result.Config.Name.Value);

        string serverDir = Path.Combine(_testRoot, "Survival-1");
        Assert.True(Directory.Exists(serverDir));
        Assert.True(File.Exists(Path.Combine(serverDir, "eula.txt")));
        Assert.True(File.Exists(Path.Combine(serverDir, "server.properties")));

        var all = await _manager.GetAllServersAsync(TestContext.Current.CancellationToken);
        Assert.Contains(all, static s => s.Name.Value == "Survival-1");
    }

    [Fact]
    public async Task CreateServerAsync_VanillaLoader_ReturnsFriendlyFailure()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("VanillaBlocked"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Vanilla,
            memoryMaxMb: 2048);

        var result = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Completed);
        Assert.Contains("僅支援 Paper、Fabric、Quilt、Forge、NeoForge", result.Message, StringComparison.Ordinal);
        Assert.False(Directory.Exists(Path.Combine(_testRoot, "VanillaBlocked")));
    }

    [Fact]
    public async Task CreateServerAsync_JavaMajor21_ScriptUsesZgcFromResolvedJava()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("ZgcScript"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048);

        var creation = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(creation.Completed);
        string script = await File.ReadAllTextAsync(Path.Combine(creation.Config!.Path, "start_server.bat"), TestContext.Current.CancellationToken);
        Assert.Contains("-XX:+UseZGC", script);
        Assert.DoesNotContain("-XX:+UseG1GC", script);
    }

    [Fact]
    public async Task CreateServerAsync_DuplicateName_Rejects()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("DuplicateServer"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048);

        var first = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(first.Completed);

        var second = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.False(second.Completed);
        Assert.Contains("已存在同名的伺服器", second.Message);
    }

    [Fact]
    public async Task UpdateServerAsync_ChangedConfig_Persists()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("UpdateTarget"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048);

        var creation = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(creation.Completed);

        var updatedConfig = new ServerConfig(
            name: creation.Config!.Name,
            minecraftVersion: creation.Config.MinecraftVersion,
            loaderType: creation.Config.LoaderType,
            loaderVersion: "new-loader-ver",
            memoryMaxMb: 8192,
            memoryMinMb: 4096,
            path: creation.Config.Path,
            jvmArgs: ["-XX:+UseG1GC"]);

        var updateResult = await _manager.UpdateServerAsync(updatedConfig, TestContext.Current.CancellationToken);
        Assert.True(updateResult.Success);

        var fetched = await _manager.GetServerAsync("UpdateTarget", TestContext.Current.CancellationToken);
        Assert.NotNull(fetched);
        Assert.Equal(8192, fetched.MemoryMaxMb);
        Assert.Equal(4096, fetched.MemoryMinMb);
        Assert.Contains("-XX:+UseG1GC", fetched.JvmArgs);

        string scriptPath = Path.Combine(creation.Config.Path, "start_server.bat");
        Assert.True(File.Exists(scriptPath));
        string script = await File.ReadAllTextAsync(scriptPath, TestContext.Current.CancellationToken);
        Assert.Contains("-Xms4096M", script);
        Assert.Contains("-Xmx8192M", script);
    }

    [Fact]
    public async Task ImportServerAsync_CanceledDuringCopy_ThrowsAndLeavesNoServer()
    {
        string source = Path.Combine(_testRoot, "..", Path.GetFileName(_testRoot) + "-import-src");
        Directory.CreateDirectory(source);
        try
        {
            File.WriteAllText(Path.Combine(source, "server.jar"), "dummy jar");
            using var cts = CancellationTokenSource.CreateLinkedTokenSource(TestContext.Current.CancellationToken);
            var progress = new SynchronousProgress<ServerImportProgressReport>(_ => cts.Cancel());

            await Assert.ThrowsAnyAsync<OperationCanceledException>(() =>
                _manager.ImportServerAsync(source, "Imported", ImportTransferMode.Copy, progress, cts.Token));

            Assert.False(Directory.Exists(Path.Combine(_testRoot, "Imported")));
            Assert.True(File.Exists(Path.Combine(source, "server.jar")));
        }
        finally
        {
            Directory.Delete(source, recursive: true);
        }
    }

    [Fact]
    public async Task UpdateServerAsync_ScriptWriteFails_KeepsPreviousRegistryConfig()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("LockedScript"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048);
        var creation = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(creation.Completed);
        string scriptPath = Path.Combine(creation.Config!.Path, "start_server.bat");

        var updated = new ServerConfig(creation.Config.Name, creation.Config.MinecraftVersion, creation.Config.LoaderType, string.Empty, 4096, null, path: creation.Config.Path);
        using (new FileStream(scriptPath, FileMode.Open, FileAccess.Read, FileShare.None))
        {
            // 寫入失敗以例外或失敗結果回報皆可；重點是清單不得先被改寫
            ServerOperationResult? result = null;
            Exception? error = await Record.ExceptionAsync(async () => result = await _manager.UpdateServerAsync(updated, TestContext.Current.CancellationToken));
            Assert.True(error is IOException || result is { Success: false });
        }

        var fetched = await _manager.GetServerAsync("LockedScript", TestContext.Current.CancellationToken);
        Assert.Equal(2048, fetched!.MemoryMaxMb);
    }

    [Fact]
    public async Task UpdateServerJavaPathAsync_ScriptWriteFails_KeepsPreviousRegistryConfig()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("LockedJava"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048);
        var creation = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(creation.Completed);
        string scriptPath = Path.Combine(creation.Config!.Path, "start_server.bat");
        string javaPath = Path.Combine(_testRoot, "jdk", "bin", "java.exe");
        Directory.CreateDirectory(Path.GetDirectoryName(javaPath)!);
        await File.WriteAllBytesAsync(javaPath, [], TestContext.Current.CancellationToken);

        using (new FileStream(scriptPath, FileMode.Open, FileAccess.Read, FileShare.None))
        {
            // 腳本寫入失敗以例外或失敗結果回報皆可；重點是清單不得先被改寫
            ServerOperationResult? result = null;
            Exception? error = await Record.ExceptionAsync(async () => result = await _manager.UpdateServerJavaPathAsync("LockedJava", javaPath, TestContext.Current.CancellationToken));
            Assert.True(error is IOException || result is { Success: false });
        }

        var fetched = await _manager.GetServerAsync("LockedJava", TestContext.Current.CancellationToken);
        Assert.Equal(string.Empty, fetched!.JavaPath);
    }

    [Fact]
    public async Task UpdateServerAsync_CustomJvmArgs_SyncsManagedScript()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("ArgsSync"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048,
            jvmArgs: ["-Dold.flag=1"]);
        var creation = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(creation.Completed);
        string scriptPath = Path.Combine(creation.Config!.Path, "start_server.bat");
        Assert.Contains("-Dold.flag=1", await File.ReadAllTextAsync(scriptPath, TestContext.Current.CancellationToken));

        var updated = new ServerConfig(creation.Config.Name, creation.Config.MinecraftVersion, creation.Config.LoaderType, string.Empty, 2048, null, path: creation.Config.Path, jvmArgs: ["-Dnew.flag=2", "-Dpath=C:\\a b"]);
        var result = await _manager.UpdateServerAsync(updated, TestContext.Current.CancellationToken);

        Assert.True(result.Success);
        string script = await File.ReadAllTextAsync(scriptPath, TestContext.Current.CancellationToken);
        Assert.DoesNotContain("-Dold.flag=1", script);
        Assert.Contains("-Dstdout.encoding=UTF-8", script);
        Assert.Contains("-Dstderr.encoding=UTF-8", script);
        Assert.Contains("-XX:+UseZGC", script);
        Assert.Contains("-Dnew.flag=2 \"-Dpath=C:\\a b\" -jar", script);
    }

    [Theory]
    [InlineData("-Dx=a&calc")]
    [InlineData("-Dx=%PATH%")]
    [InlineData("-Dx=a\nb")]
    [InlineData("-XX:OnError=calc")]
    public async Task UpdateServerAsync_UnsafeJvmArgs_RejectsWithoutSaving(string argument)
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("ArgsReject"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048);
        var creation = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(creation.Completed);

        var updated = new ServerConfig(creation.Config!.Name, creation.Config.MinecraftVersion, creation.Config.LoaderType, string.Empty, 4096, null, path: creation.Config.Path, jvmArgs: [argument]);
        var result = await _manager.UpdateServerAsync(updated, TestContext.Current.CancellationToken);

        Assert.False(result.Success);
        var fetched = await _manager.GetServerAsync("ArgsReject", TestContext.Current.CancellationToken);
        Assert.NotNull(fetched);
        Assert.Equal(2048, fetched.MemoryMaxMb);
        Assert.DoesNotContain(argument, fetched.JvmArgs);
    }

    [Theory]
    [InlineData("ScriptTest", "-Xms1024M -Xmx2048M", 16384, 8192, new[] { "-Xms8192M", "-Xmx16384M" })]
    [InlineData("ScriptTestNoXms", "-Xmx2G", 8192, 4096, new[] { "-Xms4096M -Xmx8192M" })]
    public void UpdateMemory_ExistingScript_RewritesMemoryFlags(string name, string memoryFlags, int memoryMaxMb, int memoryMinMb, string[] expectedFragments)
    {
        string dir = Path.Combine(_testRoot, name);
        Directory.CreateDirectory(dir);
        string batPath = Path.Combine(dir, "start_server.bat");
        File.WriteAllText(batPath, $"@echo off\r\n\"java.exe\" {memoryFlags} -jar server.jar nogui %*");

        var config = new ServerConfig(
            name: ServerName.Parse(name),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Vanilla,
            loaderVersion: "",
            memoryMaxMb: memoryMaxMb,
            memoryMinMb: memoryMinMb,
            path: dir);

        StartScriptWriter.UpdateMemory(dir, config);

        string updated = File.ReadAllText(batPath);
        foreach (string fragment in expectedFragments)
        {
            Assert.Contains(fragment, updated);
        }
    }

    [Fact]
    public async Task DeleteServerAsync_ExistingServer_Deletes()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("ToDelete"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048);

        var creation = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(creation.Completed);

        var deleteResult = await _manager.DeleteServerAsync("ToDelete", TestContext.Current.CancellationToken);
        Assert.True(deleteResult.Success);

        var fetched = await _manager.GetServerAsync("ToDelete", TestContext.Current.CancellationToken);
        Assert.Null(fetched);

        string toDeleteDir = Path.Combine(_testRoot, "ToDelete");
        Assert.False(Directory.Exists(toDeleteDir));
    }

    [Fact]
    public async Task DeleteServerAsync_RegistryWriteFails_RestoresServerDirectory()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("KeepMe"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048);
        var creation = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(creation.Completed);
        Assert.NotNull(await _manager.GetServerAsync("KeepMe", TestContext.Current.CancellationToken));
        string serverDir = creation.Config!.Path;

        ServerOperationResult deleteResult;
        using (new FileStream(Path.Combine(_testRoot, ServerDefaults.RegistryFileName), FileMode.Open, FileAccess.Read, FileShare.None))
        {
            deleteResult = await _manager.DeleteServerAsync("KeepMe", TestContext.Current.CancellationToken);
        }

        Assert.False(deleteResult.Success);
        Assert.True(File.Exists(Path.Combine(serverDir, "start_server.bat")));
        Assert.Empty(Directory.GetDirectories(_testRoot, ".msm-delete-*"));
        Assert.NotNull(await _manager.GetServerAsync("KeepMe", TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task ImportServerAsync_ExistingDirectory_Imports()
    {
        using var externalDirTemp = new TempDirectory("msm-external-server-");
        string externalDir = SeedExternalServer(externalDirTemp);

        var importResult = await _manager.ImportServerAsync(
            externalDir,
            "ImportedServer",
            ImportTransferMode.Copy,
            cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(importResult.Completed);
        Assert.NotNull(importResult.Config);
        Assert.Equal("ImportedServer", importResult.Config.Name.Value);

        string importedDir = Path.Combine(_testRoot, "ImportedServer");
        Assert.True(Directory.Exists(importedDir));
        Assert.True(File.Exists(Path.Combine(importedDir, "server.jar")));
        Assert.True(Directory.Exists(externalDir));
    }

    [Fact]
    public async Task ImportServerAsync_MoveMode_RemovesSource()
    {
        using var externalDirTemp = new TempDirectory("msm-external-move-");
        string externalDir = SeedExternalServer(externalDirTemp);

        var importResult = await _manager.ImportServerAsync(
            externalDir,
            "MovedServer",
            ImportTransferMode.Move,
            cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(importResult.Completed);
        string importedDir = Path.Combine(_testRoot, "MovedServer");
        Assert.True(Directory.Exists(importedDir));
        Assert.True(File.Exists(Path.Combine(importedDir, "server.jar")));
        Assert.False(Directory.Exists(externalDir));
    }

    [Theory]
    [InlineData(ImportTransferMode.Move, false)]
    [InlineData(ImportTransferMode.Move, true)]
    [InlineData(ImportTransferMode.Copy, true)]
    public async Task ImportServerAsync_ServersRootOrAncestorSource_Rejects(ImportTransferMode mode, bool useAncestor)
    {
        string parent = Path.Combine(_testRoot, "parent");
        string serversRoot = Path.Combine(parent, "servers");
        Directory.CreateDirectory(Path.Combine(serversRoot, "Existing"));
        File.WriteAllText(Path.Combine(serversRoot, "Existing", "world.dat"), "data");
        string source = useAncestor ? parent : serversRoot;
        File.WriteAllText(Path.Combine(source, "server.jar"), "dummy jar");
        var manager = TestServerManagers.Create(serversRoot);

        var result = await manager.ImportServerAsync(source + Path.DirectorySeparatorChar, "Imported", mode, cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Completed);
        Assert.Contains("根目錄", result.Message);
        Assert.True(File.Exists(Path.Combine(source, "server.jar")));
        Assert.True(File.Exists(Path.Combine(serversRoot, "Existing", "world.dat")));
        Assert.False(Directory.Exists(Path.Combine(serversRoot, "Imported")));
    }

    [Fact]
    public async Task ImportServerAsync_DriveRootSource_Rejects()
    {
        string driveRoot = Path.GetPathRoot(_testRoot)!;

        var result = await _manager.ImportServerAsync(driveRoot, "FromDriveRoot", ImportTransferMode.Move, cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Completed);
        Assert.Contains("磁碟根目錄", result.Message);
    }

    [Fact]
    public async Task ServersRootRelocator_ExistingServers_RelocatesAllContent()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("RelocateSrv"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048);
        var created = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(created.Completed);

        string subDir = Path.Combine(_testRoot, "sub");
        string serversRoot = Path.Combine(_testRoot, "servers");
        Assert.Equal(RelocationPathCheckResult.SameAsCurrent, ServersRootRelocator.ValidateTargetRoot(serversRoot, _testRoot, out _, out _));
        Assert.Equal(RelocationPathCheckResult.SubdirectoryOfCurrent, ServersRootRelocator.ValidateTargetRoot(_testRoot, _testRoot, out _, out string forcedNew));
        Assert.Equal(serversRoot, forcedNew);
        Assert.Equal(RelocationPathCheckResult.SubdirectoryOfCurrent, ServersRootRelocator.ValidateTargetRoot(_testRoot, subDir, out _, out _));

        using var newRootTemp = new TempDirectory("msm-relocated-root-");
        string newRoot = Path.Combine(newRootTemp.FullName, "root");
        Assert.True(ServersRootRelocator.HasStoredContent(_testRoot));
        Assert.True(ServersRootRelocator.IsTargetDirectoryEmpty(newRoot));

        ServersRootRelocator.RelocateAllContent(_testRoot, newRoot, cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(Directory.Exists(Path.Combine(newRoot, "servers", "RelocateSrv")));
        Assert.True(File.Exists(Path.Combine(newRoot, "servers", "servers.json")));
        string registryJson = await File.ReadAllTextAsync(Path.Combine(newRoot, "servers", "servers.json"), TestContext.Current.CancellationToken);
        Assert.Contains(newRoot.Replace("\\", "\\\\", StringComparison.Ordinal), registryJson);
    }

    [Fact]
    public async Task UpdateServerAsync_ForgeServer_UpdatesUserJvmArgs()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("ForgeTest"),
            minecraftVersion: MinecraftVersion.Parse("1.20.1"),
            loaderType: LoaderKind.Forge,
            memoryMaxMb: 4096,
            memoryMinMb: 2048,
            jvmArgs: ["-Dcustom.flag=true"]);

        var creation = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(creation.Completed);

        string serverDir = Path.Combine(_testRoot, "ForgeTest");
        string jvmArgsFile = Path.Combine(serverDir, "user_jvm_args.txt");
        Assert.True(File.Exists(jvmArgsFile));

        string content = await File.ReadAllTextAsync(jvmArgsFile, TestContext.Current.CancellationToken);
        Assert.Contains("-Xms2048M", content);
        Assert.Contains("-Xmx4096M", content);
        Assert.Contains("-Dcustom.flag=true", content);
        // 建立時即依解析到的 Java 主版本推薦 GC，與啟動腳本一致（不再退回未知版本的 G1）
        Assert.Contains("-XX:+UseZGC", content);

        // user_jvm_args.txt 以空白分隔引數，含空白者須加引號，且仍應依實際 Java 21 維持 ZGC
        var updated = new ServerConfig(creation.Config!.Name, creation.Config.MinecraftVersion, creation.Config.LoaderType, creation.Config.LoaderVersion, 4096, 2048, path: serverDir, jvmArgs: ["-Dpath=C:\\a b"]);
        Assert.True((await _manager.UpdateServerAsync(updated, TestContext.Current.CancellationToken)).Success);
        string updatedJvmArgs = await File.ReadAllTextAsync(jvmArgsFile, TestContext.Current.CancellationToken);
        Assert.Contains("\"-Dpath=C:\\a b\"", updatedJvmArgs);
        Assert.Contains("-XX:+UseZGC", updatedJvmArgs);
    }

    [Fact]
    public async Task GetAllServersAsync_InterruptedDeletion_RecoversFirst()
    {
        using var tempDir = new TempDirectory("msm-tombstone-manager-");
        string serverPath = tempDir.CreateSubdirectory("Survival2");
        File.WriteAllText(Path.Combine(serverPath, "world.txt"), "data");
        new ServerRegistryStore(tempDir.FullName).Set("Survival2", new ServerConfig(
            ServerName.Parse("Survival2"),
            MinecraftVersion.Parse("1.21.4"),
            LoaderKind.Vanilla,
            string.Empty,
            2048,
            null,
            path: serverPath));
        var registered = new ServerRegistryStore(tempDir.FullName).Find("Survival2");
        Assert.NotNull(registered);

        // 模擬刪除進行到一半：伺服器目錄已被搬入墓碑，但伺服器清單檔仍保留
        ServerTombstoneManager.PrepareDeleteTombstone(tempDir.FullName, "Survival2", registered.Path);
        Assert.False(Directory.Exists(registered.Path));

        var manager = TestServerManagers.Create(tempDir.FullName);
        var servers = await manager.GetAllServersAsync(TestContext.Current.CancellationToken);

        Assert.Contains(servers, static s => s.Name.Value == "Survival2");
        Assert.True(Directory.Exists(registered.Path));
    }

    [Fact]
    public async Task CreateServerAsync_ExplicitAndEmptyJavaPath_PreservesConfiguredSemantics()
    {
        string customJava = CreateDummyJavaExecutable("create-jdk");
        var explicitPlan = ServerCreationPlan.Create(
            name: ServerName.Parse("ExplicitJava"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048,
            userJavaPath: customJava,
            javaPath: customJava);

        var explicitResult = await _manager.CreateServerAsync(explicitPlan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(explicitResult.Completed);
        Assert.Equal(customJava, explicitResult.Config!.JavaPath);
        Assert.Equal(customJava, (await _manager.GetServerAsync("ExplicitJava", TestContext.Current.CancellationToken))!.JavaPath);

        var autoPlan = ServerCreationPlan.Create(
            name: ServerName.Parse("AutoJava"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048);

        var autoResult = await _manager.CreateServerAsync(autoPlan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(autoResult.Completed);
        Assert.Equal(string.Empty, autoResult.Config!.JavaPath);
    }

    [Fact]
    public async Task UpdateServerJavaPathAsync_ValidFullPath_UpdatesRegistryAndManagedScript()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("JavaPathTarget"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048);
        var created = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(created.Completed);

        string customJava = CreateDummyJavaExecutable("jdk-custom");
        var updateResult = await _manager.UpdateServerJavaPathAsync("JavaPathTarget", $" {customJava} ", TestContext.Current.CancellationToken);

        Assert.True(updateResult.Success);
        var fetched = await _manager.GetServerAsync("JavaPathTarget", TestContext.Current.CancellationToken);
        Assert.NotNull(fetched);
        Assert.Equal(Path.GetFullPath(customJava), fetched.JavaPath);

        string script = await File.ReadAllTextAsync(
            Path.Combine(created.Config!.Path, ServerDefaults.StartServerBatFileName),
            TestContext.Current.CancellationToken);
        Assert.Contains($"\"{Path.GetFullPath(customJava)}\"", script);
    }

    [Fact]
    public async Task UpdateServerJavaPathAsync_NullOrEmpty_RestoresAutoDetectAndRefreshesManagedScript()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("RestoreJavaTarget"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048);
        var created = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(created.Completed);

        string autoJava = CreateDummyJavaExecutable("jdk-auto");
        string customJava = CreateDummyJavaExecutable("jdk-custom-restore");
        var managerWithAutoJava = new ServerManager(
            _testRoot,
            new ServerInspector(),
            NoOp.Create<ILoaderInstallerService>(),
            new FixedJavaRuntimeDetector(21, autoJava),
            new FixedJavaRequirementService(21),
            new StubHttpPort());

        var setResult = await managerWithAutoJava.UpdateServerJavaPathAsync("RestoreJavaTarget", customJava, TestContext.Current.CancellationToken);
        Assert.True(setResult.Success);

        var restoreResult = await managerWithAutoJava.UpdateServerJavaPathAsync("RestoreJavaTarget", null, TestContext.Current.CancellationToken);
        Assert.True(restoreResult.Success);

        var fetched = await managerWithAutoJava.GetServerAsync("RestoreJavaTarget", TestContext.Current.CancellationToken);
        Assert.NotNull(fetched);
        Assert.Equal(string.Empty, fetched.JavaPath);

        string script = await File.ReadAllTextAsync(
            Path.Combine(created.Config!.Path, ServerDefaults.StartServerBatFileName),
            TestContext.Current.CancellationToken);
        Assert.Contains($"\"{Path.GetFullPath(autoJava)}\"", script);
        Assert.DoesNotContain(customJava, script, StringComparison.OrdinalIgnoreCase);

        // 空字串亦應保持自動偵測語意
        Assert.True((await managerWithAutoJava.UpdateServerJavaPathAsync("RestoreJavaTarget", "   ", TestContext.Current.CancellationToken)).Success);
        Assert.Equal(string.Empty, (await managerWithAutoJava.GetServerAsync("RestoreJavaTarget", TestContext.Current.CancellationToken))!.JavaPath);
    }

    [Fact]
    public async Task UpdateServerJavaPathAsync_InvalidOrMissingTarget_FailsWithoutModifyingRegistry()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("JavaRejectTarget"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048);
        var created = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(created.Completed);

        string notJavaExe = Path.Combine(_testRoot, "not-java", "notepad.exe");
        Directory.CreateDirectory(Path.GetDirectoryName(notJavaExe)!);
        await File.WriteAllTextAsync(notJavaExe, "dummy", TestContext.Current.CancellationToken);
        string missingJava = Path.Combine(_testRoot, "missing-jdk", "bin", "java.exe");

        Assert.False((await _manager.UpdateServerJavaPathAsync("JavaRejectTarget", "java.exe", TestContext.Current.CancellationToken)).Success);
        Assert.False((await _manager.UpdateServerJavaPathAsync("JavaRejectTarget", missingJava, TestContext.Current.CancellationToken)).Success);
        Assert.False((await _manager.UpdateServerJavaPathAsync("JavaRejectTarget", notJavaExe, TestContext.Current.CancellationToken)).Success);
        Assert.False((await _manager.UpdateServerJavaPathAsync("MissingServer", CreateDummyJavaExecutable("unused"), TestContext.Current.CancellationToken)).Success);

        var fetched = await _manager.GetServerAsync("JavaRejectTarget", TestContext.Current.CancellationToken);
        Assert.NotNull(fetched);
        Assert.Equal(string.Empty, fetched.JavaPath);
    }

    [Fact]
    public async Task UpdateServerJavaPathAsync_UnmanagedScript_UpdatesRegistryWithoutOverwritingScript()
    {
        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("UnmanagedScriptTarget"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048);
        var created = await _manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(created.Completed);

        string scriptPath = Path.Combine(created.Config!.Path, ServerDefaults.StartServerBatFileName);
        const string customScript = "@echo off\r\necho custom launch\r\n";
        await File.WriteAllTextAsync(scriptPath, customScript, TestContext.Current.CancellationToken);

        string customJava = CreateDummyJavaExecutable("jdk-unmanaged");
        var result = await _manager.UpdateServerJavaPathAsync("UnmanagedScriptTarget", customJava, TestContext.Current.CancellationToken);

        Assert.True(result.Success);
        Assert.Equal(customJava, (await _manager.GetServerAsync("UnmanagedScriptTarget", TestContext.Current.CancellationToken))!.JavaPath);
        Assert.Equal(customScript, await File.ReadAllTextAsync(scriptPath, TestContext.Current.CancellationToken));
    }

    private string CreateDummyJavaExecutable(string folderName)
    {
        string javaPath = Path.Combine(_testRoot, folderName, "bin", "java.exe");
        Directory.CreateDirectory(Path.GetDirectoryName(javaPath)!);
        File.WriteAllText(javaPath, "dummy java");
        return Path.GetFullPath(javaPath);
    }

    /// <summary>於外部暫存目錄建立可匯入的原版伺服器檔案</summary>
    private static string SeedExternalServer(TempDirectory temp)
    {
        string externalDir = temp.CreateSubdirectory("root");
        File.WriteAllText(Path.Combine(externalDir, "server.jar"), "dummy jar");
        File.WriteAllText(Path.Combine(externalDir, "eula.txt"), "eula=true\n");
        File.WriteAllText(Path.Combine(externalDir, "server.properties"), "server-port=25565\n");
        File.WriteAllText(Path.Combine(externalDir, "version.json"), "{\"id\":\"1.20.4\"}");
        return externalDir;
    }
}
