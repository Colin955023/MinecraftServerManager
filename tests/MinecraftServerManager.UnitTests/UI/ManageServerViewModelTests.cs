using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;
using MinecraftServerManager.Presentation.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class ManageServerViewModelTests : IDisposable
{
    private readonly List<TempDirectory> _tempDirectories = [];

    public void Dispose()
    {
        foreach (TempDirectory directory in _tempDirectories)
        {
            directory.Dispose();
        }
    }

    private TempDirectory CreateTemp(string prefix)
    {
        var directory = new TempDirectory(prefix);
        _tempDirectories.Add(directory);
        return directory;
    }

    private ManageServerViewModel CreateTestViewModel(
        Core.Ports.IExternalLauncher? launcher = null,
        NoOpUiService? uiService = null,
        string? customRoot = null)
    {
        string root = customRoot ?? CreateTemp("msm-manage-test-").FullName;
        var settings = TestDependencies.CreateSettings(root);
        var deps = TestDependencies.Create(root, uiService, launcher, settings);
        return TestDependencies.CreateManagePage(deps);
    }

    [Fact]
    public async Task SelectedServerMemory_RowChangedAndRefreshed_Updates()
    {
        string root = CreateTemp("msm-manage-test-").FullName;
        var settings = TestDependencies.CreateSettings(root);
        var deps = TestDependencies.Create(root, settings: settings);
        var manager = deps.ServerManager;
        var vm = TestDependencies.CreateManagePage(deps);

        var plan = ServerCreationPlan.Create(
            name: ServerName.Parse("MemoryServer"),
            minecraftVersion: MinecraftVersion.Parse("1.20.4"),
            loaderType: LoaderKind.Paper,
            memoryMaxMb: 2048,
            memoryMinMb: 1024);

        var created = await manager.CreateServerAsync(plan, cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(created.Completed);

        await vm.List.RefreshServersAsync();
        var server = vm.List.Servers.FirstOrDefault(s => s.Name == "MemoryServer");
        Assert.NotNull(server);
        vm.List.SelectedServer = server;

        Assert.Equal("1024 MB ~ 2048 MB", vm.List.SelectedServerMemory);

        var updatedConfig = new ServerConfig(
            name: ServerName.Parse(server.Name),
            minecraftVersion: MinecraftVersion.Parse(server.Version),
            loaderType: LoaderKind.Paper,
            loaderVersion: "",
            memoryMaxMb: 20480,
            memoryMinMb: 10240,
            path: server.Path);
        await manager.UpdateServerAsync(updatedConfig, TestContext.Current.CancellationToken);

        await vm.List.RefreshAndSelectServerAsync("MemoryServer");

        Assert.Equal("10240 MB ~ 20480 MB", vm.List.SelectedServerMemory);
    }

    [Fact]
    public async Task ChangeServersRoot_WhenSubdirectorySelected_ChangesSettingWithoutMigration()
    {
        string root = CreateTemp("msm-change-root-").FullName;
        string subDir = Path.Combine(root, "SubFolder");
        Directory.CreateDirectory(subDir);
        var ui = new ManualUiService { FolderToPick = subDir };
        var vm = CreateTestViewModel(uiService: ui, customRoot: root);

        await vm.ServersRoot.ChangeServersRootCommand.ExecuteAsync(null);

        Assert.Null(ui.LastErrorMessage);
        Assert.True(ui.RestartCalled);
        Assert.Equal(Path.Combine(subDir, "servers"), vm.List.DetectPath);
    }

    [Fact]
    public async Task ChangeServersRoot_WhenHasContentAndUserChoosesMigrate_RelocatesAndRestarts()
    {
        string oldRoot = CreateTemp("msm-old-root-").FullName;
        string newRoot = Path.Combine(CreateTemp("msm-new-root-").FullName, "target");
        string serverDir = Path.Combine(oldRoot, "MyServer");
        Directory.CreateDirectory(serverDir);
        await File.WriteAllTextAsync(Path.Combine(serverDir, "server.jar"), "jar", TestContext.Current.CancellationToken);

        var ui = new ManualUiService
        {
            FolderToPick = newRoot,
            YesNoCancelDecision = true,
        };
        var vm = CreateTestViewModel(uiService: ui, customRoot: oldRoot);

        await vm.ServersRoot.ChangeServersRootCommand.ExecuteAsync(null);

        Assert.True(ui.RestartCalled);
        Assert.Equal(Path.Combine(newRoot, "servers"), vm.List.DetectPath);
        Assert.True(File.Exists(Path.Combine(newRoot, "servers", "MyServer", "server.jar")));
    }

    [Fact]
    public async Task ChangeServersRoot_WhenRestartFails_ReportsRestartFailureNotMigrationFailure()
    {
        string oldRoot = CreateTemp("msm-old-root-").FullName;
        string newRoot = Path.Combine(CreateTemp("msm-new-root-").FullName, "target");
        string serverDir = Path.Combine(oldRoot, "MyServer");
        Directory.CreateDirectory(serverDir);
        await File.WriteAllTextAsync(Path.Combine(serverDir, "server.jar"), "jar", TestContext.Current.CancellationToken);

        var ui = new ManualUiService
        {
            FolderToPick = newRoot,
            YesNoCancelDecision = true,
            RestartException = new IOException("找不到工作目錄"),
        };
        var vm = CreateTestViewModel(uiService: ui, customRoot: oldRoot);

        await vm.ServersRoot.ChangeServersRootCommand.ExecuteAsync(null);

        Assert.NotNull(ui.LastErrorMessage);
        Assert.Contains("手動重新開啟", ui.LastErrorMessage, StringComparison.Ordinal);
        Assert.DoesNotContain("已自動復原", ui.LastErrorMessage, StringComparison.Ordinal);
        Assert.True(File.Exists(Path.Combine(newRoot, "servers", "MyServer", "server.jar")));
    }

    [Fact]
    public void SelectedServer_Changed_UpdatesActionStates()
    {
        var vm = CreateTestViewModel();
        Assert.False(vm.List.HasSelectedServer);
        Assert.False(vm.Lifecycle.StartServerCommand.CanExecute(null));
        Assert.False(vm.Lifecycle.StopServerCommand.CanExecute(null));
        Assert.False(vm.Lifecycle.MonitorServerCommand.CanExecute(null));
        Assert.False(vm.ConfigureServerCommand.CanExecute(null));
        Assert.False(vm.OpenServerFolderCommand.CanExecute(null));
        Assert.False(vm.Backup.BackupServerCommand.CanExecute(null));
        Assert.False(vm.Backup.RestoreBackupCommand.CanExecute(null));
        Assert.False(vm.DeleteServerCommand.CanExecute(null));

        var server = new ServerRowItem
        {
            Name = "Survival",
            Version = "1.21.4",
            Loader = "Vanilla",
            Status = "已停止",
            Path = @"C:\servers\Survival"
        };
        vm.List.SelectedServer = server;

        Assert.True(vm.List.HasSelectedServer);
        Assert.Equal("Survival", vm.List.SelectedServer?.Name);
        Assert.True(vm.Lifecycle.StartServerCommand.CanExecute(null));
        Assert.True(vm.Lifecycle.StopServerCommand.CanExecute(null));
        Assert.True(vm.Lifecycle.MonitorServerCommand.CanExecute(null));
        Assert.True(vm.ConfigureServerCommand.CanExecute(null));
        Assert.True(vm.OpenServerFolderCommand.CanExecute(null));
        Assert.True(vm.Backup.BackupServerCommand.CanExecute(null));
        Assert.True(vm.Backup.RestoreBackupCommand.CanExecute(null));
        Assert.True(vm.DeleteServerCommand.CanExecute(null));

        vm.List.SelectedServer = null;
        Assert.False(vm.List.HasSelectedServer);
        Assert.False(vm.Lifecycle.StartServerCommand.CanExecute(null));
        Assert.False(vm.DeleteServerCommand.CanExecute(null));
    }

    [Fact]
    public async Task ChangeServersRoot_WhenUserDefersRestart_SavesSettingAndDoesNotRestart()
    {
        string root = CreateTemp("msm-defer-root-").FullName;
        string subDir = Path.Combine(root, "SubFolder");
        Directory.CreateDirectory(subDir);
        var ui = new ManualUiService { FolderToPick = subDir };
        ui.ChoiceResults.Enqueue(false);
        var vm = CreateTestViewModel(uiService: ui, customRoot: root);

        await vm.ServersRoot.ChangeServersRootCommand.ExecuteAsync(null);

        Assert.False(ui.RestartCalled);
        Assert.Equal(Path.Combine(subDir, "servers"), vm.List.DetectPath);
        Assert.Equal(NotificationType.Info, ui.LastNotification?.Type);
    }

    [Fact]
    public async Task OpenBackupFolder_WhenConfiguredFolderMissing_AsksToReconfigure()
    {
        var ui = new ManualUiService { ConfirmResult = false };
        var vm = CreateTestViewModel(uiService: ui);
        vm.List.SelectedServer = new ServerRowItem
        {
            Name = "TestServer",
            Version = "1.21.4",
            Loader = "Paper",
            Status = "已停止",
            Path = CreateTemp("msm-backup-missing-").FullName,
            BackupPath = Path.Combine(CreateTemp("msm-backup-parent-").FullName, "missing")
        };

        await vm.Backup.OpenBackupFolderCommand.ExecuteAsync(null);

        Assert.Contains("備份資料夾不存在", Assert.Single(ui.ConfirmMessages), StringComparison.Ordinal);
    }

    [Fact]
    public async Task OpenBackupFolder_NoBackupPath_DoesNotCreateOrOpen()
    {
        string tempDir = CreateTemp("msm-backup-test-").FullName;
        var fakeLauncher = new RecordingLauncher();
        var vm = CreateTestViewModel(launcher: fakeLauncher);
        vm.List.SelectedServer = new ServerRowItem
        {
            Name = "TestServer",
            Version = "1.21.4",
            Loader = "Paper",
            Status = "已停止",
            Path = tempDir,
            BackupPath = string.Empty
        };

        await vm.Backup.OpenBackupFolderCommand.ExecuteAsync(null);

        string internalBackupDir = Path.Combine(tempDir, "backups");
        Assert.False(Directory.Exists(internalBackupDir));
        Assert.DoesNotContain(internalBackupDir, fakeLauncher.OpenedFolders);
    }

    [Fact]
    public void SelectedServer_MissingFiles_DisablesStartAndShowsDetail()
    {
        var vm = CreateTestViewModel();
        var server = new ServerRowItem
        {
            Name = "BrokenServer",
            Version = "1.21.4",
            Loader = "NeoForge",
            Status = "缺少重要檔案：win_args.txt",
            HasMissingFiles = true,
            Path = @"C:\servers\BrokenServer"
        };
        vm.List.SelectedServer = server;

        Assert.True(vm.List.HasSelectedServer);
        Assert.False(vm.Lifecycle.StartServerCommand.CanExecute(null));
        Assert.False(vm.Lifecycle.MonitorServerCommand.CanExecute(null));
        Assert.Contains("win_args.txt", server.Status);
    }

    [Fact]
    public void SelectedServerMemory_WhenMinMemoryNotSet_ShouldOnlyDisplayMaxMemory()
    {
        var vm = CreateTestViewModel();
        var server = new ServerRowItem
        {
            Name = "ServerNoMin",
            MemoryMaxMb = 4096,
            MemoryMinMb = null,
        };
        vm.List.SelectedServer = server;

        Assert.Equal("4096 MB", vm.List.SelectedServerMemory);
    }

    [Fact]
    public void SelectedServerMemory_WhenMinMemorySet_ShouldDisplayRange()
    {
        var vm = CreateTestViewModel();
        var server = new ServerRowItem
        {
            Name = "ServerWithMin",
            MemoryMaxMb = 4096,
            MemoryMinMb = 2048,
        };
        vm.List.SelectedServer = server;

        Assert.Equal("2048 MB ~ 4096 MB", vm.List.SelectedServerMemory);
    }

    [Fact]
    public async Task ChangeAndResetServerJava_ValidServer_UpdatesAndResetsJavaPath()
    {
        string root = CreateTemp("msm-manage-java-path-").FullName;
        string java21 = Path.Combine(root, "jdk-21", "bin", "java.exe");
        Directory.CreateDirectory(Path.GetDirectoryName(java21)!);
        await File.WriteAllTextAsync(java21, "java21", TestContext.Current.CancellationToken);

        var ui = new JavaPickerUiService { PickedJavaPath = java21 };
        var settings = TestDependencies.CreateSettings(root);
        var deps = TestDependencies.Create(
            root,
            uiService: ui,
            settings: settings,
            javaDetector: new FixedJavaRuntimeDetector([new Core.Ports.JavaRuntimeInfo(java21, 21, DetailedVersion: "21.0.5")]),
            javaRequirementService: new FixedJavaRequirementService(21));
        using var vm = TestDependencies.CreateManagePage(deps);

        var created = await deps.ServerManager.CreateServerAsync(
            ServerCreationPlan.Create(
                name: ServerName.Parse("JavaServer"),
                minecraftVersion: MinecraftVersion.Parse("1.21.4"),
                loaderType: LoaderKind.Paper,
                memoryMaxMb: 2048),
            cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(created.Completed);

        await vm.List.RefreshAndSelectServerAsync("JavaServer");
        await vm.ChangeServerJavaCommand.ExecuteAsync(null);

        var updated = await deps.ServerManager.GetServerAsync("JavaServer", TestContext.Current.CancellationToken);
        Assert.Equal(java21, updated?.JavaPath);

        await vm.ResetServerJavaCommand.ExecuteAsync(null);

        var reset = await deps.ServerManager.GetServerAsync("JavaServer", TestContext.Current.CancellationToken);
        Assert.Equal(string.Empty, reset?.JavaPath);
    }

    private sealed class JavaPickerUiService : ManualUiService
    {
        public string? PickedJavaPath { get; init; }

        public override Task<bool?> ShowManageJavaAsync(ManageJavaViewModel viewModel)
        {
            if (string.IsNullOrWhiteSpace(PickedJavaPath))
            {
                return Task.FromResult<bool?>(false);
            }

            viewModel.SelectedJava = new JavaItemViewModel
            {
                DisplayName = "Java 21",
                MajorVersion = 21,
                ExecutablePath = PickedJavaPath,
            };
            viewModel.Apply();
            return Task.FromResult<bool?>(true);
        }
    }

    [Fact]
    public async Task UpgradeServerAsync_VanillaServer_NotifiesWarningWithoutOpeningDialog()
    {
        string root = CreateTemp("msm-upgrade-vanilla-").FullName;
        var settings = TestDependencies.CreateSettings(root);
        var ui = new ManualUiService();
        var deps = TestDependencies.Create(root, ui, settings: settings);
        var vm = TestDependencies.CreateManagePage(deps);

        var created = await deps.ServerManager.CreateServerAsync(
            ServerCreationPlan.Create(
                name: ServerName.Parse("VanillaServer"),
                minecraftVersion: MinecraftVersion.Parse("1.21.4"),
                loaderType: LoaderKind.Paper,
                memoryMaxMb: 2048),
            cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(created.Completed);
        await deps.ServerManager.UpdateServerAsync(
            created.Config!.WithLoader(
                MinecraftVersion.Parse("1.21.4"),
                LoaderKind.Vanilla,
                string.Empty),
            TestContext.Current.CancellationToken);

        await vm.List.RefreshAndSelectServerAsync("VanillaServer");
        await vm.UpgradeServerCommand.ExecuteAsync(null);

        Assert.Contains(ui.Notifications, static n =>
            n.Type == NotificationType.Warning &&
            n.Message.Contains("原版伺服器不支援此功能", StringComparison.Ordinal));
    }
}
