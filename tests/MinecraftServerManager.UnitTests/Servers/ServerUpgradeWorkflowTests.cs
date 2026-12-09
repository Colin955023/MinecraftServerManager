using MinecraftServerManager.Core.Loaders;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;
using MinecraftServerManager.Infrastructure.Servers;
using MinecraftServerManager.Presentation.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.Servers;

public sealed class ServerUpgradeWorkflowTests : IAsyncDisposable
{
    private readonly TempDirectory _rootTemp = new("msm-upgrade-root-");
    private readonly TempDirectory _backupTemp = new("msm-upgrade-bak-");
    private readonly FakeServerRuntimeHost _host = new();
    private readonly string _javaPath;

    public ServerUpgradeWorkflowTests()
    {
        _javaPath = Path.Combine(_rootTemp.FullName, "jdk-21", "bin", "java.exe");
        Directory.CreateDirectory(Path.GetDirectoryName(_javaPath)!);
        File.WriteAllText(_javaPath, "fake-java");
    }

    public async ValueTask DisposeAsync()
    {
        await _host.DisposeAsync();
        _backupTemp.Dispose();
        _rootTemp.Dispose();
    }

    private (ServerUpgradeWorkflow Workflow, ServerManager Manager, ServerBackupService Backups, FakeLoaderInstaller Installer) CreateWorkflow(
        bool failBackup = false,
        IServerBackupService? backupOverride = null,
        Func<ServerManager, IServerManager>? wrapManager = null,
        IEnumerable<JavaRuntimeInfo>? extraRuntimes = null)
    {
        var installer = new FakeLoaderInstaller();
        var javaDetector = new FixedJavaRuntimeDetector([new JavaRuntimeInfo(_javaPath, 21, DetailedVersion: "21.0.5"), .. extraRuntimes ?? []]);
        var javaReq = new FixedJavaRequirementService(21);
        var manager = new ServerManager(_rootTemp.FullName, new ServerInspector(), installer, javaDetector, javaReq, new StubHttpPort());
        var backups = new ServerBackupService(_rootTemp.FullName, static () => 10, TimeProvider.System);
        IServerBackupService effectiveBackup = backupOverride ?? (failBackup
            ? new StubBackupService { CreateBackupException = new IOException("模擬備份磁碟空間不足"), RestoreResult = false }
            : backups);
        var workflow = new ServerUpgradeWorkflow(wrapManager?.Invoke(manager) ?? manager, effectiveBackup, installer, javaDetector, javaReq, _host, new ServerIntegrityService());
        return (workflow, manager, backups, installer);
    }

    private static Task<bool> AlwaysPassStartupAsync(ServerConfig _, string __, CancellationToken ___) => Task.FromResult(true);

    private static Task<bool> AlwaysFailStartupAsync(ServerConfig _, string __, CancellationToken ___) => Task.FromResult(false);

    private async Task<ServerConfig> CreateFabricServerAsync(ServerManager manager, string name, string mcVersion, string loaderVersion, string backupPath)
    {
        var created = await manager.CreateServerAsync(ServerCreationPlan.Create(
            name: ServerName.Parse(name),
            minecraftVersion: MinecraftVersion.Parse(mcVersion),
            loaderType: LoaderKind.Fabric,
            loaderVersion: loaderVersion,
            memoryMaxMb: 2048,
            userJavaPath: _javaPath), cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(created.Completed, created.Message);
        var updated = created.Config!.WithBackupPath(backupPath);
        Assert.True((await manager.UpdateServerAsync(updated, TestContext.Current.CancellationToken)).Success);

        // 建立世界與模組檔案，驗證升級不觸碰它們
        Directory.CreateDirectory(Path.Combine(updated.Path, "world"));
        await File.WriteAllTextAsync(Path.Combine(updated.Path, "world", "level.dat"), "world-data", TestContext.Current.CancellationToken);
        Directory.CreateDirectory(Path.Combine(updated.Path, "mods"));
        await File.WriteAllTextAsync(Path.Combine(updated.Path, "mods", "example.jar"), "mod-data", TestContext.Current.CancellationToken);
        return updated;
    }

    [Fact]
    public async Task UpgradeServer_DowngradeMcOrLoader_RejectsWithoutTouchingFiles()
    {
        var (workflow, manager, _, installer) = CreateWorkflow();
        var config = await CreateFabricServerAsync(manager, "NoDown", "1.21.4", "0.16.10", _backupTemp.FullName);

        var mcDown = await workflow.UpgradeServerAsync("NoDown", MinecraftVersion.Parse("1.20.4"), "0.16.10", AlwaysPassStartupAsync, cancellationToken: TestContext.Current.CancellationToken);
        var loaderDown = await workflow.UpgradeServerAsync("NoDown", MinecraftVersion.Parse("1.21.4"), "0.15.0", AlwaysPassStartupAsync, cancellationToken: TestContext.Current.CancellationToken);
        var same = await workflow.UpgradeServerAsync("NoDown", MinecraftVersion.Parse("1.21.4"), "0.16.10", AlwaysPassStartupAsync, cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(mcDown.Success);
        Assert.Contains("降版", mcDown.Message, StringComparison.Ordinal);
        Assert.False(loaderDown.Success);
        Assert.Contains("降版", loaderDown.Message, StringComparison.Ordinal);
        Assert.False(same.Success);
        Assert.Equal(1, installer.InstallCount); // 僅建立時呼叫一次
        Assert.Empty(Directory.EnumerateFiles(_backupTemp.FullName, "*.zip"));
        Assert.Equal("world-data", await File.ReadAllTextAsync(Path.Combine(config.Path, "world", "level.dat"), TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task UpgradeServer_BackupFails_AbortsBeforeTouchingCore()
    {
        var (workflow, manager, _, installer) = CreateWorkflow(failBackup: true);
        var config = await CreateFabricServerAsync(manager, "BakFail", "1.21.4", "0.16.10", _backupTemp.FullName);

        var result = await workflow.UpgradeServerAsync("BakFail", MinecraftVersion.Parse("1.21.5"), "0.16.12", AlwaysPassStartupAsync, cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Success);
        Assert.Contains("備份失敗", result.Message, StringComparison.Ordinal);
        Assert.Null(result.PreUpgradeBackup);
        Assert.Equal(1, installer.InstallCount);
        Assert.Equal("1.21.4", (await manager.GetServerAsync("BakFail", TestContext.Current.CancellationToken))!.MinecraftVersion.Value);
        Assert.True(File.Exists(Path.Combine(config.Path, "fabric-server-launch.jar")));
    }

    [Fact]
    public async Task UpgradeServer_Succeeds_UpdatesConfigAndScriptAndKeepsWorldAndMods()
    {
        var (workflow, manager, _, installer) = CreateWorkflow();
        var config = await CreateFabricServerAsync(manager, "UpOk", "1.21.4", "0.16.10", _backupTemp.FullName);

        var result = await workflow.UpgradeServerAsync("UpOk", MinecraftVersion.Parse("1.21.5"), "0.16.12", AlwaysPassStartupAsync, cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(result.Success, result.Message);
        Assert.NotNull(result.PreUpgradeBackup);
        Assert.Equal("1.21.5", result.UpdatedConfig!.MinecraftVersion.Value);
        Assert.Equal("0.16.12", result.UpdatedConfig.LoaderVersion);
        Assert.Equal(2, installer.InstallCount);
        Assert.Single(Directory.EnumerateFiles(_backupTemp.FullName, "backup-UpOk-*.zip"));
        Assert.False(Directory.Exists(Path.Combine(config.Path, ".upgrade-old")));

        // 世界與模組不受影響
        Assert.Equal("world-data", await File.ReadAllTextAsync(Path.Combine(config.Path, "world", "level.dat"), TestContext.Current.CancellationToken));
        Assert.Equal("mod-data", await File.ReadAllTextAsync(Path.Combine(config.Path, "mods", "example.jar"), TestContext.Current.CancellationToken));

        // 啟動腳本已重新產生並指向新核心
        string bat = await File.ReadAllTextAsync(Path.Combine(config.Path, ServerDefaults.StartServerBatFileName), TestContext.Current.CancellationToken);
        Assert.Contains("fabric-server-launch.jar", bat, StringComparison.OrdinalIgnoreCase);
        Assert.Contains("new-1.21.5-0.16.12", await File.ReadAllTextAsync(Path.Combine(config.Path, "fabric-server-launch.jar"), TestContext.Current.CancellationToken), StringComparison.Ordinal);
    }

    [Fact]
    public async Task UpgradeServer_InstallFails_RestoresOldCoreAndReturnsBackupForFullRestore()
    {
        var (workflow, manager, _, installer) = CreateWorkflow();
        var config = await CreateFabricServerAsync(manager, "Rollback", "1.21.4", "0.16.10", _backupTemp.FullName);
        string oldContent = await File.ReadAllTextAsync(Path.Combine(config.Path, "fabric-server-launch.jar"), TestContext.Current.CancellationToken);
        installer.FailNext = true;

        var result = await workflow.UpgradeServerAsync("Rollback", MinecraftVersion.Parse("1.21.5"), "0.16.12", AlwaysPassStartupAsync, cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Success);
        Assert.NotNull(result.PreUpgradeBackup);
        Assert.False(Directory.Exists(Path.Combine(config.Path, ".upgrade-old")));
        Assert.Equal(oldContent, await File.ReadAllTextAsync(Path.Combine(config.Path, "fabric-server-launch.jar"), TestContext.Current.CancellationToken));
        Assert.Equal("1.21.4", (await manager.GetServerAsync("Rollback", TestContext.Current.CancellationToken))!.MinecraftVersion.Value);
        Assert.Equal("world-data", await File.ReadAllTextAsync(Path.Combine(config.Path, "world", "level.dat"), TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task UpgradeServer_WhenRunning_RejectsWithoutBackup()
    {
        var (workflow, manager, _, installer) = CreateWorkflow();
        await CreateFabricServerAsync(manager, "Running", "1.21.4", "0.16.10", _backupTemp.FullName);
        _host.GetFake("Running").IsRunning = true;

        var result = await workflow.UpgradeServerAsync("Running", MinecraftVersion.Parse("1.21.5"), "0.16.12", AlwaysPassStartupAsync, cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Success);
        Assert.Contains("正在執行中", result.Message, StringComparison.Ordinal);
        Assert.Equal(1, installer.InstallCount);
        Assert.Empty(Directory.EnumerateFiles(_backupTemp.FullName, "*.zip"));
    }

    [Fact]
    public async Task UpgradeServer_StartedDuringBackup_AbortsBeforeTouchingCoreAndKeepsBackup()
    {
        var (workflow, manager, _, installer) = CreateWorkflow();
        var config = await CreateFabricServerAsync(manager, "LateStart", "1.21.4", "0.16.10", _backupTemp.FullName);
        string oldContent = await File.ReadAllTextAsync(Path.Combine(config.Path, "fabric-server-launch.jar"), TestContext.Current.CancellationToken);
        var progress = new Core.Utilities.SynchronousProgress<ServerUpgradeProgressReport>(report =>
        {
            if (report.StageText.Contains("升級前備份（", StringComparison.Ordinal))
            {
                _host.GetFake("LateStart").IsRunning = true;
            }
        });

        var result = await workflow.UpgradeServerAsync("LateStart", MinecraftVersion.Parse("1.21.5"), "0.16.12", AlwaysPassStartupAsync, progress, TestContext.Current.CancellationToken);

        Assert.False(result.Success);
        Assert.Contains("備份期間已啟動", result.Message, StringComparison.Ordinal);
        Assert.NotNull(result.PreUpgradeBackup);
        Assert.Equal(1, installer.InstallCount);
        Assert.Equal(oldContent, await File.ReadAllTextAsync(Path.Combine(config.Path, "fabric-server-launch.jar"), TestContext.Current.CancellationToken));
        Assert.False(Directory.Exists(Path.Combine(config.Path, ".upgrade-old")));
    }

    [Fact]
    public async Task UpgradeServer_ConcurrentSameServer_SerializesAndSecondRejectsAsSameVersion()
    {
        var (workflow, manager, _, installer) = CreateWorkflow();
        await CreateFabricServerAsync(manager, "Twice", "1.21.4", "0.16.10", _backupTemp.FullName);

        var results = await Task.WhenAll(
            workflow.UpgradeServerAsync("Twice", MinecraftVersion.Parse("1.21.5"), "0.16.12", AlwaysPassStartupAsync, cancellationToken: TestContext.Current.CancellationToken),
            workflow.UpgradeServerAsync("Twice", MinecraftVersion.Parse("1.21.5"), "0.16.12", AlwaysPassStartupAsync, cancellationToken: TestContext.Current.CancellationToken));

        Assert.Single(results, static r => r.Success);
        Assert.Equal(2, installer.InstallCount);
        Assert.Equal("1.21.5", (await manager.GetServerAsync("Twice", TestContext.Current.CancellationToken))!.MinecraftVersion.Value);
    }

    [Fact]
    public async Task UpgradeServer_LeftoverUpgradeOld_RejectsAndKeepsIt()
    {
        var (workflow, manager, _, installer) = CreateWorkflow();
        var config = await CreateFabricServerAsync(manager, "Leftover", "1.21.4", "0.16.10", _backupTemp.FullName);
        string leftover = Path.Combine(config.Path, ".upgrade-old");
        Directory.CreateDirectory(leftover);
        await File.WriteAllTextAsync(Path.Combine(leftover, "server.jar"), "kept", TestContext.Current.CancellationToken);

        var result = await workflow.UpgradeServerAsync("Leftover", MinecraftVersion.Parse("1.21.5"), "0.16.12", AlwaysPassStartupAsync, cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Success);
        Assert.Contains(".upgrade-old", result.Message, StringComparison.Ordinal);
        Assert.Equal("kept", await File.ReadAllTextAsync(Path.Combine(leftover, "server.jar"), TestContext.Current.CancellationToken));
        Assert.Equal(1, installer.InstallCount);
    }

    [Fact]
    public async Task UpgradeServer_StagingFailsMidway_KeepsEveryOldCoreFile()
    {
        var (workflow, manager, _, installer) = CreateWorkflow();
        var config = await CreateFabricServerAsync(manager, "StageFail", "1.21.4", "0.16.10", _backupTemp.FullName);
        string launchJar = Path.Combine(config.Path, "fabric-server-launch.jar");
        string oldLaunch = await File.ReadAllTextAsync(launchJar, TestContext.Current.CancellationToken);
        string libraryJar = Path.Combine(config.Path, ServerDefaults.LibrariesDirectoryName, "lib.jar");
        Directory.CreateDirectory(Path.GetDirectoryName(libraryJar)!);
        await File.WriteAllTextAsync(libraryJar, "lib", TestContext.Current.CancellationToken);

        ServerUpgradeResult result;
        using (new FileStream(libraryJar, FileMode.Open, FileAccess.Read, FileShare.Read))
        {
            result = await workflow.UpgradeServerAsync("StageFail", MinecraftVersion.Parse("1.21.5"), "0.16.12", AlwaysPassStartupAsync, cancellationToken: TestContext.Current.CancellationToken);
        }

        Assert.False(result.Success);
        Assert.Contains("已回復舊核心", result.Message, StringComparison.Ordinal);
        Assert.Equal(1, installer.InstallCount);
        Assert.Equal(oldLaunch, await File.ReadAllTextAsync(launchJar, TestContext.Current.CancellationToken));
        Assert.True(File.Exists(Path.Combine(config.Path, ServerDefaults.ServerJarFileName)));
        Assert.Equal("lib", await File.ReadAllTextAsync(libraryJar, TestContext.Current.CancellationToken));
        Assert.False(Directory.Exists(Path.Combine(config.Path, ".upgrade-old")));
    }

    [Fact]
    public async Task UpgradeServer_ConfigWriteFails_RestoresScriptCoreAndConfig()
    {
        FailOnceUpdateManager? wrapper = null;
        var (workflow, manager, _, _) = CreateWorkflow(wrapManager: inner => wrapper = new FailOnceUpdateManager(inner));
        var config = await CreateFabricServerAsync(manager, "WriteFail", "1.21.4", "0.16.10", _backupTemp.FullName);
        string scriptPath = Path.Combine(config.Path, ServerDefaults.StartServerBatFileName);
        string oldScript = await File.ReadAllTextAsync(scriptPath, TestContext.Current.CancellationToken);
        string oldLaunch = await File.ReadAllTextAsync(Path.Combine(config.Path, "fabric-server-launch.jar"), TestContext.Current.CancellationToken);
        wrapper!.FailNextUpdate = true;

        var result = await workflow.UpgradeServerAsync("WriteFail", MinecraftVersion.Parse("1.21.5"), "0.16.12", AlwaysPassStartupAsync, cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Success);
        Assert.Contains("已回復舊核心", result.Message, StringComparison.Ordinal);
        Assert.Equal(oldScript, await File.ReadAllTextAsync(scriptPath, TestContext.Current.CancellationToken));
        Assert.Equal(oldLaunch, await File.ReadAllTextAsync(Path.Combine(config.Path, "fabric-server-launch.jar"), TestContext.Current.CancellationToken));
        Assert.Equal("1.21.4", (await manager.GetServerAsync("WriteFail", TestContext.Current.CancellationToken))!.MinecraftVersion.Value);
    }

    [Fact]
    public async Task UpgradeServer_CustomJavaMismatch_SwitchesConfigToAutoDetect()
    {
        string java17 = Path.Combine(_rootTemp.FullName, "jdk-17", "bin", "java.exe");
        Directory.CreateDirectory(Path.GetDirectoryName(java17)!);
        await File.WriteAllTextAsync(java17, "fake-java-17", TestContext.Current.CancellationToken);
        var (workflow, manager, _, _) = CreateWorkflow(extraRuntimes: [new JavaRuntimeInfo(java17, 17)]);
        var config = await CreateFabricServerAsync(manager, "JavaSwap", "1.21.4", "0.16.10", _backupTemp.FullName);
        Assert.True((await manager.UpdateServerAsync(config.WithJavaPath(java17), TestContext.Current.CancellationToken)).Success);

        var result = await workflow.UpgradeServerAsync("JavaSwap", MinecraftVersion.Parse("1.21.5"), "0.16.12", AlwaysPassStartupAsync, cancellationToken: TestContext.Current.CancellationToken);

        Assert.True(result.Success, result.Message);
        Assert.Equal(string.Empty, (await manager.GetServerAsync("JavaSwap", TestContext.Current.CancellationToken))!.JavaPath);
        string bat = await File.ReadAllTextAsync(Path.Combine(config.Path, ServerDefaults.StartServerBatFileName), TestContext.Current.CancellationToken);
        Assert.Contains(_javaPath, bat, StringComparison.OrdinalIgnoreCase);
    }

    [Fact]
    public async Task UpgradeServerViewModel_WhenCancelled_RestoresCoreWithoutOfferingRestore()
    {
        var (workflow, manager, backups, installer) = CreateWorkflow();
        var config = await CreateFabricServerAsync(manager, "VmCancel", "1.21.4", "0.16.10", _backupTemp.FullName);
        string oldLaunch = await File.ReadAllTextAsync(Path.Combine(config.Path, "fabric-server-launch.jar"), TestContext.Current.CancellationToken);
        installer.CancelNext = true;

        var ui = new ManualUiService { ConfirmResult = true };
        using var vm = new UpgradeServerViewModel(
            config, workflow, backups,
            new StubLoaderCatalog(["1.21.5", "1.21.4"], ["0.16.12", "0.16.10"]),
            new FixedJavaRequirementService(21),
            new FixedJavaRuntimeDetector([new JavaRuntimeInfo(_javaPath, 21)]),
            _host,
            static runtime => new ServerInitializationWorkflow(runtime, new ServerLaunchPlanner()),
            ui, ui, ui, ui);
        await vm.InitializeAsync();
        vm.SelectedMinecraftVersion = "1.21.5";
        vm.SelectedLoaderVersion = "0.16.12";

        await vm.StartUpgradeCommand.ExecuteAsync(null);

        Assert.False(vm.UpgradeSucceeded);
        Assert.Equal("核心升級已取消", vm.StatusMessage);
        Assert.DoesNotContain(ui.ConfirmMessages, static m => m.Contains("完整還原", StringComparison.Ordinal));
        Assert.Equal(oldLaunch, await File.ReadAllTextAsync(Path.Combine(config.Path, "fabric-server-launch.jar"), TestContext.Current.CancellationToken));
        Assert.False(Directory.Exists(Path.Combine(config.Path, ".upgrade-old")));
    }

    [Fact]
    public void UpgradePolicy_UnparsableVersion_IsRejected()
    {
        Assert.Null(Core.Servers.ServerUpgradePolicy.CompareVersions("24w14a", "1.21.4"));
        Assert.False(Core.Servers.ServerUpgradePolicy.IsAllowedMinecraftTarget("1.21.4", "24w14a"));
        Assert.Contains("僅支援正式版本", Core.Servers.ServerUpgradePolicy.ValidateUpgradeTarget(LoaderKind.Fabric, "1.21.4", "0.16.10", "24w14a", "0.16.12"), StringComparison.Ordinal);
    }

    [Fact]
    public void UpgradePolicy_VanillaLoader_IsRejected()
    {
        string? message = Core.Servers.ServerUpgradePolicy.ValidateUpgradeTarget(LoaderKind.Vanilla, "1.21.4", "1.21.4", "1.21.5", "1.21.5");
        Assert.NotNull(message);
        Assert.Contains("原版伺服器不支援", message, StringComparison.Ordinal);
    }

    [Fact]
    public async Task UpgradeServerViewModel_WhenUpgradeFailsWithBackup_OffersFullRestore()
    {
        var (workflow, manager, backups, installer) = CreateWorkflow();
        var config = await CreateFabricServerAsync(manager, "VmFail", "1.21.4", "0.16.10", _backupTemp.FullName);
        installer.FailNext = true;

        var ui = new ManualUiService { ConfirmResult = true };
        var catalog = new StubLoaderCatalog(["1.21.5", "1.21.4", "1.20.1"], ["0.16.12", "0.16.10"]);
        using var vm = new UpgradeServerViewModel(
            config,
            workflow,
            backups,
            catalog,
            new FixedJavaRequirementService(21),
            new FixedJavaRuntimeDetector([new JavaRuntimeInfo(_javaPath, 21)]),
            _host,
            static runtime => new ServerInitializationWorkflow(runtime, new ServerLaunchPlanner()),
            ui,
            ui,
            ui,
            ui);

        await vm.InitializeAsync();
        Assert.DoesNotContain("1.20.1", vm.MinecraftVersions);
        vm.SelectedMinecraftVersion = "1.21.5";
        vm.SelectedLoaderVersion = "0.16.12";

        await vm.StartUpgradeCommand.ExecuteAsync(null);

        Assert.False(vm.UpgradeSucceeded);
        Assert.Contains(ui.ConfirmMessages, static m => m.Contains("完整還原", StringComparison.Ordinal));
        Assert.Contains(ui.Notifications, static n => n.Type == NotificationType.Success && n.Message.Contains("完整還原", StringComparison.Ordinal));
    }

    [Fact]
    public async Task UpgradeServerViewModel_SuccessVanillaJavaStatesAndCancel_BehaveAsExpected()
    {
        var (workflow, manager, backups, _) = CreateWorkflow();
        var config = await CreateFabricServerAsync(manager, "VmOk", "1.21.4", "0.16.10", _backupTemp.FullName);

        var ui = new ManualUiService { ConfirmResult = true };
        var catalog = new StubLoaderCatalog(["1.21.5", "1.21.4"], ["0.16.12", "0.16.10"]);
        bool? closedResult = null;
        using (var vm = new UpgradeServerViewModel(
            config,
            workflow,
            backups,
            catalog,
            new FixedJavaRequirementService(21),
            new FixedJavaRuntimeDetector([new JavaRuntimeInfo(_javaPath, 21)]),
            _host,
            static runtime => new ServerInitializationWorkflow(runtime, new ServerLaunchPlanner()),
            ui,
            ui,
            ui,
            ui))
        {
            vm.RequestClose += r => closedResult = r;
            await vm.InitializeAsync();
            await TestWait.UntilAsync(() => vm.JavaRequirementHint.Contains("本機已就緒", StringComparison.Ordinal), "Java 就緒提示");
            Assert.False(vm.HasJavaMismatchHint);

            // 清除選取會清空相依欄位
            vm.SelectedMinecraftVersion = null;
            Assert.Empty(vm.LoaderVersions);
            Assert.Equal(string.Empty, vm.JavaRequirementHint);

            // 非升級中 Cancel 直接關閉 false
            vm.CancelCommand.Execute(null);
            Assert.False(closedResult);

            // 使用者取消確認不執行升級
            ui.ConfirmResult = false;
            vm.SelectedMinecraftVersion = "1.21.5";
            vm.SelectedLoaderVersion = "0.16.12";
            await vm.StartUpgradeCommand.ExecuteAsync(null);
            Assert.False(vm.UpgradeSucceeded);

            // 確認後完成升級並關閉 true
            ui.ConfirmResult = true;
            await vm.StartUpgradeCommand.ExecuteAsync(null);
            Assert.True(vm.UpgradeSucceeded);
            Assert.True(closedResult);
        }

        // 缺少目標 Java 與自訂 Java 版本不符提示 + Vanilla 無載入器選單
        var vanilla = TestServerConfigs.Create("VanSrv", loader: LoaderKind.Vanilla, loaderVersion: "1.21.4", path: _rootTemp.Combine("VanSrv"))
            .WithJavaPath(@"C:\missing\java.exe");
        using var noJavaVm = new UpgradeServerViewModel(
            vanilla, workflow, backups, catalog,
            new FixedJavaRequirementService(21),
            new FixedJavaRuntimeDetector([]),
            _host,
            static runtime => new ServerInitializationWorkflow(runtime, new ServerLaunchPlanner()),
            ui, ui, ui, ui);
        Assert.False(noJavaVm.HasLoaderVersionSelector);
        await noJavaVm.InitializeAsync();
        await TestWait.UntilAsync(() => noJavaVm.HasJavaMismatchHint && noJavaVm.JavaRequirementHint.Contains("尚未安裝", StringComparison.Ordinal), "缺少 Java 提示");

        using var customMismatchVm = new UpgradeServerViewModel(
            vanilla, workflow, backups, catalog,
            new FixedJavaRequirementService(21),
            new FixedJavaRuntimeDetector([new JavaRuntimeInfo(_javaPath, 21)]),
            _host,
            static runtime => new ServerInitializationWorkflow(runtime, new ServerLaunchPlanner()),
            ui, ui, ui, ui);
        await customMismatchVm.InitializeAsync();
        await TestWait.UntilAsync(() => customMismatchVm.HasJavaMismatchHint && customMismatchVm.JavaRequirementHint.Contains("其他 Java", StringComparison.Ordinal), "自訂 Java 不符提示");
    }

    [Fact]
    public async Task UpgradeServer_MissingLibrariesAfterInstall_RollsBackOldCore()
    {
        var (workflow, manager, _, installer) = CreateWorkflow();
        var config = await CreateFabricServerAsync(manager, "MissingLibs", "1.21.4", "0.16.10", _backupTemp.FullName);
        string oldContent = await File.ReadAllTextAsync(Path.Combine(config.Path, "fabric-server-launch.jar"), TestContext.Current.CancellationToken);
        installer.SkipLibrariesNext = true;

        var result = await workflow.UpgradeServerAsync("MissingLibs", MinecraftVersion.Parse("1.21.5"), "0.16.12", AlwaysPassStartupAsync, cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Success);
        Assert.Contains("結構不完整", result.Message, StringComparison.Ordinal);
        Assert.Contains("libraries", result.Message, StringComparison.Ordinal);
        Assert.False(Directory.Exists(Path.Combine(config.Path, ".upgrade-old")));
        Assert.Equal(oldContent, await File.ReadAllTextAsync(Path.Combine(config.Path, "fabric-server-launch.jar"), TestContext.Current.CancellationToken));
        Assert.Equal("1.21.4", (await manager.GetServerAsync("MissingLibs", TestContext.Current.CancellationToken))!.MinecraftVersion.Value);
    }

    [Fact]
    public async Task UpgradeServer_StartupVerificationFails_RollsBackOldCoreAndConfig()
    {
        var (workflow, manager, _, _) = CreateWorkflow();
        var config = await CreateFabricServerAsync(manager, "VerifyFail", "1.21.4", "0.16.10", _backupTemp.FullName);
        string oldContent = await File.ReadAllTextAsync(Path.Combine(config.Path, "fabric-server-launch.jar"), TestContext.Current.CancellationToken);
        string oldBat = await File.ReadAllTextAsync(Path.Combine(config.Path, ServerDefaults.StartServerBatFileName), TestContext.Current.CancellationToken);

        var result = await workflow.UpgradeServerAsync("VerifyFail", MinecraftVersion.Parse("1.21.5"), "0.16.12", AlwaysFailStartupAsync, cancellationToken: TestContext.Current.CancellationToken);

        Assert.False(result.Success);
        Assert.Contains("啟動驗證未通過", result.Message, StringComparison.Ordinal);
        Assert.False(Directory.Exists(Path.Combine(config.Path, ".upgrade-old")));
        Assert.Equal(oldContent, await File.ReadAllTextAsync(Path.Combine(config.Path, "fabric-server-launch.jar"), TestContext.Current.CancellationToken));
        Assert.Equal(oldBat, await File.ReadAllTextAsync(Path.Combine(config.Path, ServerDefaults.StartServerBatFileName), TestContext.Current.CancellationToken));
        Assert.Equal("1.21.4", (await manager.GetServerAsync("VerifyFail", TestContext.Current.CancellationToken))!.MinecraftVersion.Value);
    }

    [Fact]
    public async Task UpgradeServerViewModel_StartupVerificationViaInitDialogFails_RollsBackAndOffersRestore()
    {
        var (workflow, manager, backups, _) = CreateWorkflow();
        var config = await CreateFabricServerAsync(manager, "VmVerifyFail", "1.21.4", "0.16.10", _backupTemp.FullName);
        string oldContent = await File.ReadAllTextAsync(Path.Combine(config.Path, "fabric-server-launch.jar"), TestContext.Current.CancellationToken);

        var ui = new ManualUiService
        {
            ConfirmResult = false,
            OnShowServerInitializationAsync = async initVm =>
            {
                await initVm.StartAsync();
                _host.GetFake("VmVerifyFail").RaiseExited(1);
                return initVm.IsSuccess;
            }
        };
        var catalog = new StubLoaderCatalog(["1.21.5", "1.21.4"], ["0.16.12", "0.16.10"]);
        using var vm = new UpgradeServerViewModel(
            config,
            workflow,
            backups,
            catalog,
            new FixedJavaRequirementService(21),
            new FixedJavaRuntimeDetector([new JavaRuntimeInfo(_javaPath, 21)]),
            _host,
            static runtime => new ServerInitializationWorkflow(runtime, new ServerLaunchPlanner()),
            ui,
            ui,
            ui,
            ui);

        await vm.InitializeAsync();
        vm.SelectedMinecraftVersion = "1.21.5";
        vm.SelectedLoaderVersion = "0.16.12";
        ui.ConfirmResult = true;
        ui.OnConfirm = () =>
        {
            if (ui.ConfirmMessages.Count >= 2)
            {
                ui.ConfirmResult = false;
            }
        };

        await vm.StartUpgradeCommand.ExecuteAsync(null);

        Assert.False(vm.UpgradeSucceeded);
        Assert.Equal(oldContent, await File.ReadAllTextAsync(Path.Combine(config.Path, "fabric-server-launch.jar"), TestContext.Current.CancellationToken));
        Assert.False(Directory.Exists(Path.Combine(config.Path, ".upgrade-old")));
    }

    private sealed class FakeLoaderInstaller : ILoaderInstallerService
    {
        public int InstallCount { get; private set; }
        public bool FailNext { get; set; }
        public bool CancelNext { get; set; }
        public bool SkipLibrariesNext { get; set; }

        public Task<string> InstallLoaderAsync(
            LoaderKind loader,
            string minecraftVersion,
            string loaderVersion,
            string serverDirectory,
            string javaExecutablePath,
            IProgress<LoaderInstallProgress>? progress = null,
            CancellationToken cancellationToken = default)
        {
            InstallCount++;
            if (CancelNext)
            {
                CancelNext = false;
                File.WriteAllText(Path.Combine(serverDirectory, "fabric-server-launch.jar"), "partial-cancelled");
                throw new OperationCanceledException("模擬使用者取消");
            }

            if (FailNext)
            {
                FailNext = false;
                File.WriteAllText(Path.Combine(serverDirectory, "fabric-server-launch.jar"), "partial-broken");
                throw new InvalidOperationException("模擬安裝器失敗");
            }

            File.WriteAllText(Path.Combine(serverDirectory, ServerDefaults.ServerJarFileName), $"vanilla-{minecraftVersion}");
            File.WriteAllText(Path.Combine(serverDirectory, "fabric-server-launch.jar"), $"new-{minecraftVersion}-{loaderVersion}");
            if (SkipLibrariesNext)
            {
                SkipLibrariesNext = false;
            }
            else
            {
                string libDir = Path.Combine(serverDirectory, ServerDefaults.LibrariesDirectoryName, "net", "fabricmc", "fabric-loader", loaderVersion);
                Directory.CreateDirectory(libDir);
                File.WriteAllText(Path.Combine(libDir, $"fabric-loader-{loaderVersion}.jar"), $"loader-{loaderVersion}");
            }

            return Task.FromResult("fabric-server-launch.jar");
        }
    }

    /// <summary>代理實際管理器，可讓下一次 UpdateServerAsync 失敗</summary>
    private sealed class FailOnceUpdateManager(IServerManager inner) : IServerManager
    {
        public bool FailNextUpdate { get; set; }

        public Task<ServerOperationResult> UpdateServerAsync(ServerConfig config, CancellationToken cancellationToken = default)
        {
            if (FailNextUpdate)
            {
                FailNextUpdate = false;
                return Task.FromResult(new ServerOperationResult(false, "模擬設定寫入失敗"));
            }

            return inner.UpdateServerAsync(config, cancellationToken);
        }

        public Task<IReadOnlyList<ServerConfig>> GetAllServersAsync(CancellationToken cancellationToken = default) => inner.GetAllServersAsync(cancellationToken);
        public Task<ServerConfig?> GetServerAsync(string name, CancellationToken cancellationToken = default) => inner.GetServerAsync(name, cancellationToken);
        public Task<ServerCreationResult> CreateServerAsync(ServerCreationPlan plan, IProgress<ServerCreationProgressReport>? progress = null, CancellationToken cancellationToken = default) => inner.CreateServerAsync(plan, progress, cancellationToken);
        public Task<ServerOperationResult> DeleteServerAsync(string name, CancellationToken cancellationToken = default) => inner.DeleteServerAsync(name, cancellationToken);
        public Task<ServerOperationResult> UpdateServerJavaPathAsync(string serverName, string? javaPath, CancellationToken cancellationToken = default) => inner.UpdateServerJavaPathAsync(serverName, javaPath, cancellationToken);
        public Task<ServerImportResult> ImportServerAsync(string sourceDirectory, string targetName, ImportTransferMode mode = ImportTransferMode.Copy, IProgress<ServerImportProgressReport>? progress = null, CancellationToken cancellationToken = default) => inner.ImportServerAsync(sourceDirectory, targetName, mode, progress, cancellationToken);
        public Task<MrpackInspectResult> InspectMrpackAsync(string mrpackPath, CancellationToken cancellationToken = default) => inner.InspectMrpackAsync(mrpackPath, cancellationToken);
        public Task<ServerImportResult> ImportMrpackAsync(string mrpackPath, string targetName, IReadOnlySet<string>? selectedOptionalPaths = null, IProgress<ServerImportProgressReport>? progress = null, CancellationToken cancellationToken = default) => inner.ImportMrpackAsync(mrpackPath, targetName, selectedOptionalPaths, progress, cancellationToken);
        public Task<ServerScanReport> ScanAndRegisterAsync(CancellationToken cancellationToken = default) => inner.ScanAndRegisterAsync(cancellationToken);
    }
}
