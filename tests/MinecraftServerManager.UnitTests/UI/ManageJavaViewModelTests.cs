using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Presentation.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class ManageJavaViewModelTests : IDisposable
{
    private readonly TempDirectory _tempDirTemp = new("msm_java_vm_test_");
    private readonly string _tempDir;
    private readonly string _dummyJava17;
    private readonly string _dummyJava21;

    public ManageJavaViewModelTests()
    {
        _tempDir = _tempDirTemp.FullName;
        _dummyJava17 = Path.Combine(_tempDir, "java17.exe");
        _dummyJava21 = Path.Combine(_tempDir, "java21.exe");
        File.WriteAllText(_dummyJava17, "fake binary 17");
    }

    public void Dispose() => _tempDirTemp.Dispose();

    [Fact]
    public async Task InstallWithWinget_WhenTargetMajorAlreadyExistsLocally_TriggersGuardAndSkipsInstall()
    {
        var detector = new FixedJavaRuntimeDetector(
        [
            new JavaRuntimeInfo(_dummyJava17, 17, Is64Bit: true, Vendor: "Microsoft", DetailedVersion: "17.0.10")
        ]);
        var installer = new FakeJavaInstaller();

        using var vm = new ManageJavaViewModel(
            javaDetector: detector,
            javaRequirementService: NoOp.Create<IMinecraftJavaRequirementService>(),
            javaInstaller: installer,
            currentJavaPath: string.Empty,
            minecraftVersion: "1.20.1",
            fileSystem: new Infrastructure.FileSystem.LocalFileSystem(),
            dialogs: NoOpUiService.Instance,
            notifications: NoOpUiService.Instance,
            pickers: NoOpUiService.Instance,
            runtimeHost: new FakeServerRuntimeHost())
        {
            SelectedInstallMajorOption = new JavaMajorOption(17, "Java 17")
        };

        await vm.InstallWithWingetAsync();

        // 驗證防護機制生效：因本機已有 Java 17，絕對不觸發 winget 安裝
        Assert.False(installer.InstallInvoked);
        Assert.NotNull(vm.SelectedJava);
        Assert.Equal(17, vm.SelectedJava.MajorVersion);
        Assert.Equal("17.0.10", vm.SelectedJava.DetailedVersion);
        Assert.Equal(_dummyJava17, vm.SelectedJava.ExecutablePath);
        Assert.Contains("本機已有可使用的 Java 17", vm.StatusMessage);
    }

    [Fact]
    public async Task InstallWithWinget_WhenTargetMajorDoesNotExistLocally_ProceedsWithWingetInstall()
    {
        var detector = new FixedJavaRuntimeDetector(
        [
            new JavaRuntimeInfo(_dummyJava17, 17, Is64Bit: true, Vendor: "Microsoft")
        ]);
        var installer = new FakeJavaInstaller
        {
            OnInstall = major =>
            {
                File.WriteAllText(_dummyJava21, "fake binary 21");
                detector.Add(new JavaRuntimeInfo(_dummyJava21, major, Is64Bit: true, Vendor: "Microsoft", DetailedVersion: "21.0.5"));
            }
        };

        using var vm = new ManageJavaViewModel(
            javaDetector: detector,
            javaRequirementService: NoOp.Create<IMinecraftJavaRequirementService>(),
            javaInstaller: installer,
            currentJavaPath: string.Empty,
            minecraftVersion: "1.20.5",
            fileSystem: new Infrastructure.FileSystem.LocalFileSystem(),
            dialogs: NoOpUiService.Instance,
            notifications: NoOpUiService.Instance,
            pickers: NoOpUiService.Instance,
            runtimeHost: new FakeServerRuntimeHost())
        {
            SelectedInstallMajorOption = new JavaMajorOption(21, "Java 21")
        };

        await vm.InstallWithWingetAsync();

        // 驗證無既有版本時正常執行 winget 安裝
        Assert.True(installer.InstallInvoked);
        Assert.Equal(21, installer.LastInstalledMajor);
        Assert.NotNull(vm.SelectedJava);
        Assert.Equal(21, vm.SelectedJava.MajorVersion);
        Assert.Equal("21.0.5", vm.SelectedJava.DetailedVersion);
        Assert.Equal(_dummyJava21, vm.SelectedJava.ExecutablePath);
        Assert.Contains("成功安裝並選取 Java 21", vm.StatusMessage);
    }

    [Fact]
    public async Task InstallWithWinget_Installing_KeepsBusyUntilFinished()
    {
        var detector = new FixedJavaRuntimeDetector(
        [
            new JavaRuntimeInfo(_dummyJava17, 17, Is64Bit: true, Vendor: "Microsoft")
        ]);
        ManageJavaViewModel? vm = null;
        bool? busyDuringInstall = null;
        var installer = new FakeJavaInstaller
        {
            OnInstall = _ => busyDuringInstall = vm?.IsBusy
        };

        vm = new ManageJavaViewModel(
            javaDetector: detector,
            javaRequirementService: NoOp.Create<IMinecraftJavaRequirementService>(),
            javaInstaller: installer,
            currentJavaPath: string.Empty,
            minecraftVersion: "1.20.5",
            fileSystem: new Infrastructure.FileSystem.LocalFileSystem(),
            dialogs: NoOpUiService.Instance,
            notifications: NoOpUiService.Instance,
            pickers: NoOpUiService.Instance,
            runtimeHost: new FakeServerRuntimeHost())
        {
            SelectedInstallMajorOption = new JavaMajorOption(21, "Java 21")
        };

        await vm.InstallWithWingetAsync();

        // 安裝前先重新載入清單（巢狀忙碌），安裝途中仍須維持忙碌，全部結束後才解除
        Assert.True(busyDuringInstall);
        Assert.False(vm.IsBusy);
    }

    [Fact]
    public void Constructor_RequiredMajor_SelectsItAndShowsSingleVersion()
    {
        using var vm = new ManageJavaViewModel(
            javaDetector: new FixedJavaRuntimeDetector([new JavaRuntimeInfo(_dummyJava17, 17)]),
            javaRequirementService: new FixedJavaRequirementService(17),
            javaInstaller: new FakeJavaInstaller(),
            currentJavaPath: string.Empty,
            minecraftVersion: "1.20.1",
            fileSystem: new Infrastructure.FileSystem.LocalFileSystem(),
            dialogs: NoOpUiService.Instance,
            notifications: NoOpUiService.Instance,
            pickers: NoOpUiService.Instance,
            runtimeHost: new FakeServerRuntimeHost());

        Assert.Equal(17, vm.SelectedInstallMajorOption?.Major);
        Assert.Equal(17, vm.SelectedInstallMajor);
        Assert.Equal("Java 17", vm.RequiredMajorText);
        var item = Assert.Single(vm.InstalledJavas);
        Assert.Equal("Java 17", item.DisplayName);
        Assert.Equal("-", item.DetailedVersion);
        Assert.Equal("尚未檢查", item.UpdateStatusText);
        Assert.True(vm.ApplyCommand.CanExecute(null));
    }

    [Fact]
    public async Task InstallWithWinget_WithoutTargetMajor_DoesNotInstall()
    {
        var installer = new FakeJavaInstaller();
        using var vm = new ManageJavaViewModel(
            javaDetector: new FixedJavaRuntimeDetector([]),
            javaRequirementService: NoOp.Create<IMinecraftJavaRequirementService>(),
            javaInstaller: installer,
            currentJavaPath: string.Empty,
            minecraftVersion: string.Empty,
            fileSystem: new Infrastructure.FileSystem.LocalFileSystem(),
            dialogs: NoOpUiService.Instance,
            notifications: NoOpUiService.Instance,
            pickers: NoOpUiService.Instance,
            runtimeHost: new FakeServerRuntimeHost());

        await vm.InstallWithWingetAsync();

        Assert.False(vm.InstallWithWingetCommand.CanExecute(null));
        Assert.False(installer.InstallInvoked);
        Assert.Equal("請先選擇要安裝的 Java 版本", vm.StatusMessage);
    }

    [Fact]
    public async Task CheckUpdatesAsync_AllUpToDateOrUnmanaged_UpdatesRowsWithoutPromptingUpgrade()
    {
        File.WriteAllText(_dummyJava21, "fake binary 21");
        var detector = new FixedJavaRuntimeDetector(
        [
            new JavaRuntimeInfo(_dummyJava17, 17, Vendor: "Microsoft", DetailedVersion: "17.0.13"),
            new JavaRuntimeInfo(_dummyJava21, 21, Vendor: "GraalVM", DetailedVersion: "21.0.2"),
        ]);
        var installer = new FakeJavaInstaller
        {
            OnCheckUpdates = _ =>
            [
                new JavaUpdateCheckItem(_dummyJava17, JavaWingetUpdateState.UpToDate, "Microsoft.OpenJDK.17", "17.0.13.1"),
                new JavaUpdateCheckItem(_dummyJava21, JavaWingetUpdateState.NotManagedByWinget),
            ]
        };
        var ui = new ManualUiService();

        using var vm = new ManageJavaViewModel(
            detector,
            NoOp.Create<IMinecraftJavaRequirementService>(),
            installer,
            string.Empty,
            string.Empty,
            new Infrastructure.FileSystem.LocalFileSystem(),
            ui,
            ui,
            ui,
            new FakeServerRuntimeHost());

        await vm.CheckUpdatesAsync();

        Assert.Empty(ui.ConfirmMessages);
        Assert.Empty(installer.UpgradedPackageIds);
        Assert.Equal(JavaWingetUpdateState.UpToDate, vm.InstalledJavas[0].UpdateState);
        Assert.Equal("已是最新", vm.InstalledJavas[0].UpdateStatusText);
        Assert.Equal(JavaWingetUpdateState.NotManagedByWinget, vm.InstalledJavas[1].UpdateState);
        Assert.Equal("非 winget 管理", vm.InstalledJavas[1].UpdateStatusText);
        Assert.False(vm.UpgradeSelectedJavaCommand.CanExecute(null));
    }

    [Fact]
    public async Task CheckUpdatesAsync_WithUpdatesAndRunningServer_WarnsAndUpgradesOnConfirm()
    {
        File.WriteAllText(_dummyJava21, "fake binary 21");
        var detector = new FixedJavaRuntimeDetector(
        [
            new JavaRuntimeInfo(_dummyJava21, 21, Vendor: "Microsoft", DetailedVersion: "21.0.4"),
        ]);
        var installer = new FakeJavaInstaller
        {
            OnCheckUpdates = _ =>
            [
                new JavaUpdateCheckItem(_dummyJava21, JavaWingetUpdateState.UpdateAvailable, "Microsoft.OpenJDK.21", "21.0.4.7", "21.0.5.11"),
            ]
        };
        var host = new FakeServerRuntimeHost();
        host.GetFake("Survival").IsRunning = true;
        var ui = new RecordingLevelUiService { ConfirmResult = true };

        using var vm = new ManageJavaViewModel(
            detector,
            NoOp.Create<IMinecraftJavaRequirementService>(),
            installer,
            string.Empty,
            "1.21.4",
            new Infrastructure.FileSystem.LocalFileSystem(),
            ui,
            ui,
            ui,
            host);

        await vm.CheckUpdatesAsync();

        string confirm = Assert.Single(ui.ConfirmMessages);
        Assert.Contains("伺服器正在執行中", confirm, StringComparison.Ordinal);
        Assert.Contains("21.0.4 ➔ 21.0.5.11", confirm, StringComparison.Ordinal);
        Assert.Equal(UiMessageLevel.Warning, ui.LastConfirmLevel);
        Assert.Equal(["Microsoft.OpenJDK.21"], installer.UpgradedPackageIds);
    }

    [Fact]
    public async Task UpgradeSelectedJavaAsync_SelectedHasUpdate_UpgradesSinglePackage()
    {
        File.WriteAllText(_dummyJava21, "fake binary 21");
        var detector = new FixedJavaRuntimeDetector(
        [
            new JavaRuntimeInfo(_dummyJava17, 17, Vendor: "Microsoft", DetailedVersion: "17.0.10"),
            new JavaRuntimeInfo(_dummyJava21, 21, Vendor: "Microsoft", DetailedVersion: "21.0.4"),
        ]);
        var installer = new FakeJavaInstaller
        {
            OnCheckUpdates = _ =>
            [
                new JavaUpdateCheckItem(_dummyJava17, JavaWingetUpdateState.UpdateAvailable, "Microsoft.OpenJDK.17", "17.0.10.7", "17.0.13.1"),
                new JavaUpdateCheckItem(_dummyJava21, JavaWingetUpdateState.UpdateAvailable, "Microsoft.OpenJDK.21", "21.0.4.7", "21.0.5.11"),
            ]
        };
        var ui = new ManualUiService { ConfirmResult = false };

        using var vm = new ManageJavaViewModel(
            detector,
            NoOp.Create<IMinecraftJavaRequirementService>(),
            installer,
            string.Empty,
            string.Empty,
            new Infrastructure.FileSystem.LocalFileSystem(),
            ui,
            ui,
            ui,
            new FakeServerRuntimeHost());

        // 第一次檢查取消全部升級，保留可更新狀態
        await vm.CheckUpdatesAsync();
        vm.SelectedJava = vm.InstalledJavas[1];
        Assert.True(vm.UpgradeSelectedJavaCommand.CanExecute(null));

        ui.ConfirmResult = true;
        await vm.UpgradeSelectedJavaAsync();

        Assert.Equal(["Microsoft.OpenJDK.21"], installer.UpgradedPackageIds);
    }

    private sealed class RecordingLevelUiService : ManualUiService
    {
        public UiMessageLevel LastConfirmLevel { get; private set; }

        public override Task<bool> ConfirmAsync(string message, string title, UiMessageLevel level = UiMessageLevel.Question)
        {
            LastConfirmLevel = level;
            return base.ConfirmAsync(message, title, level);
        }
    }

    private sealed class FakeJavaInstaller : IJavaInstaller
    {
        public bool InstallInvoked { get; private set; }
        public int LastInstalledMajor { get; private set; }
        public List<string> UpgradedPackageIds { get; } = [];
        public Action<int>? OnInstall { get; init; }
        public Func<IReadOnlyList<JavaRuntimeInfo>, IReadOnlyList<JavaUpdateCheckItem>>? OnCheckUpdates { get; init; }

        public Task<ProcessExitResult> InstallWithWingetAsync(int majorVersion, CancellationToken cancellationToken = default)
        {
            InstallInvoked = true;
            LastInstalledMajor = majorVersion;
            OnInstall?.Invoke(majorVersion);
            return Task.FromResult(new ProcessExitResult(0, false));
        }

        public Task<IReadOnlyList<JavaUpdateCheckItem>> CheckUpdatesWithWingetAsync(
            IReadOnlyList<JavaRuntimeInfo> runtimes,
            CancellationToken cancellationToken = default)
        {
            IReadOnlyList<JavaUpdateCheckItem> result = OnCheckUpdates is not null
                ? OnCheckUpdates(runtimes)
                : runtimes.Select(static r => new JavaUpdateCheckItem(r.ExecutablePath, JavaWingetUpdateState.NotManagedByWinget)).ToArray();
            return Task.FromResult(result);
        }

        public Task<ProcessExitResult> UpgradeWithWingetAsync(string packageId, CancellationToken cancellationToken = default)
        {
            UpgradedPackageIds.Add(packageId);
            return Task.FromResult(new ProcessExitResult(0, false));
        }
    }
}
