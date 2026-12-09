using MinecraftServerManager.Core.Loaders;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class CreateServerViewModelTests
{
    internal static CreateServerViewModel Create(
        ILoaderCatalogService? loaderCatalog = null,
        long systemMemoryMb = 16384,
        NoOpUiService? ui = null,
        IJavaRuntimeDetector? javaDetector = null,
        IServerManager? serverManager = null,
        IExternalLauncher? launcher = null,
        Action<string, string?>? navigateCallback = null,
        IMinecraftJavaRequirementService? javaRequirementService = null,
        IServerRuntimeHost? runtimeHost = null,
        IServerDialogFactory? dialogFactory = null)
    {
        var actualUi = ui ?? NoOpUiService.Instance;
        var actualDetector = javaDetector ?? NoOp.Create<IJavaRuntimeDetector>();
        var actualReq = javaRequirementService ?? NoOp.Create<IMinecraftJavaRequirementService>();
        var actualHost = runtimeHost ?? NoOp.Create<IServerRuntimeHost>();
        var actualManager = serverManager ?? NoOp.Create<IServerManager>();
        var actualLauncher = launcher ?? NoOp.Create<IExternalLauncher>();
        var actualFactory = dialogFactory ?? new TestServerDialogFactory(actualUi, actualDetector, actualReq, actualHost);
        return new(
            actualUi,
            actualUi,
            actualUi,
            actualUi,
            actualDetector,
            actualManager,
            loaderCatalog ?? NoOp.Create<ILoaderCatalogService>(),
            systemMemoryMb,
            actualLauncher,
            navigateCallback ?? (static (_, _) => { }),
            actualReq,
            actualHost,
            actualFactory);
    }

    private sealed class TestServerDialogFactory(
        NoOpUiService ui,
        IJavaRuntimeDetector javaDetector,
        IMinecraftJavaRequirementService javaRequirementService,
        IServerRuntimeHost runtimeHost) : IServerDialogFactory
    {
        public ServerPropertiesViewModel CreateProperties(string serverName) => throw new NotSupportedException();
        public PlayerManagementViewModel CreatePlayerManagement(string serverName, string serverPath) => throw new NotSupportedException();
        public UpgradeServerViewModel CreateUpgrade(ServerConfig config) => throw new NotSupportedException();
        public ManageJavaViewModel CreateManageJava(string currentJavaPath = "", string minecraftVersion = "") =>
            new(javaDetector, javaRequirementService, NoOp.Create<IJavaInstaller>(), currentJavaPath, minecraftVersion, new Infrastructure.FileSystem.LocalFileSystem(), ui, ui, ui, runtimeHost);
        public ServerMonitorViewModel CreateMonitor(IServerRuntime runtime, string serverName, string serverPath, string mcVersion, Func<Task> startRequestHandler) => throw new NotSupportedException();
        public ServerInitializationViewModel CreateInitialization(IServerRuntime runtime, ServerConfig config, string javaExecutablePath, InitializationPurpose purpose = InitializationPurpose.InitialSetup) =>
            new(runtime, new Infrastructure.Servers.ServerInitializationWorkflow(runtime, new Infrastructure.Servers.ServerLaunchPlanner()), config, javaExecutablePath, ui, purpose);
        public BackupSettingsViewModel CreateBackupSettings(ServerConfig config, Func<string, int, Task<bool>> saveCallback) => throw new NotSupportedException();
        public RestoreBackupViewModel CreateRestoreBackup(string serverName, LoaderKind loaderType, string? backupDirectory, Func<bool> isServerRunningCheck) => throw new NotSupportedException();
        public ImportServerViewModel CreateImportServer() => throw new NotSupportedException();
        public ServerMemoryViewModel CreateServerMemory(ServerConfig config, Func<int, int?, Task<bool>> saveCallback, long systemMemoryMb) => throw new NotSupportedException();
        public JvmArgsViewModel CreateJvmArgs(int? javaMajor, int memoryMaxMb, LoaderKind loaderType = LoaderKind.Unknown, IEnumerable<string>? existingArgs = null) =>
            new(javaMajor, memoryMaxMb, loaderType, existingArgs);
    }

    [Fact]
    public void MemoryValidation_InvalidValues_ReportsErrors()
    {
        var vm = Create(systemMemoryMb: 16384);
        vm.MinMemoryMb = "4096";
        vm.MaxMemoryMb = "2048";
        Assert.True(vm.IsMemoryError);
        Assert.Contains("最小記憶體不可大於最大記憶體", vm.MemoryWarningText);

        vm.MinMemoryMb = "1024";
        vm.MaxMemoryMb = "32768";
        Assert.True(vm.IsMemoryError);
        Assert.Contains("超過系統總記憶體", vm.MemoryWarningText);

        vm.MinMemoryMb = "1024";
        vm.MaxMemoryMb = "12288";
        Assert.False(vm.IsMemoryError);
        Assert.Contains("超過系統記憶體的一半", vm.MemoryWarningText);

        vm.MinMemoryMb = "1024";
        vm.MaxMemoryMb = "4096";
        Assert.False(vm.IsMemoryError);
        Assert.Empty(vm.MemoryWarningText);
    }

    [Fact]
    public void ResetForm_ModifiedForm_RestoresDefaults()
    {
        var vm = Create();
        vm.ServerName = "自訂伺服器";
        vm.SelectedLoader = "Fabric";
        vm.MaxMemoryMb = "8192";

        vm.ResetFormCommand.Execute(null);

        Assert.Equal(string.IsNullOrWhiteSpace(vm.SelectedMinecraftVersion) ? "Paper" : $"Paper {vm.SelectedMinecraftVersion}", vm.ServerName);
        Assert.Equal("Paper", vm.SelectedLoader);
        Assert.Equal(ServerDefaults.DefaultMemoryMaxMb.ToString(System.Globalization.CultureInfo.InvariantCulture), vm.MaxMemoryMb);
    }

    [Fact]
    public void IsMinecraftVersionReloadEnabled_LoaderChanged_Toggles()
    {
        var vm = Create();
        Assert.Equal("Paper", vm.SelectedLoader);
        Assert.False(vm.IsMinecraftVersionReloadEnabled);

        vm.SelectedLoader = "Fabric";
        Assert.True(vm.IsMinecraftVersionReloadEnabled);

        vm.SelectedLoader = "Forge";
        Assert.True(vm.IsMinecraftVersionReloadEnabled);

        vm.SelectedLoader = "NeoForge";
        Assert.True(vm.IsMinecraftVersionReloadEnabled);

        vm.SelectedLoader = "Quilt";
        Assert.True(vm.IsMinecraftVersionReloadEnabled);

        vm.SelectedLoader = "Paper";
        Assert.False(vm.IsMinecraftVersionReloadEnabled);

        vm.SelectedLoader = "Fabric";
        Assert.True(vm.IsMinecraftVersionReloadEnabled);
        vm.ResetFormCommand.Execute(null);
        Assert.Equal("Paper", vm.SelectedLoader);
        Assert.False(vm.IsMinecraftVersionReloadEnabled);
    }

    [Fact]
    public void LoaderVersionsMenu_LoaderChanged_EnabledOnlyForForgeFamily()
    {
        var vm = Create();
        vm.SelectedLoader = "Paper";
        Assert.False(vm.IsLoaderVersionEnabled);

        vm.SelectedLoader = "Fabric";
        Assert.False(vm.IsLoaderVersionEnabled);

        vm.SelectedLoader = "Quilt";
        Assert.False(vm.IsLoaderVersionEnabled);

        vm.SelectedLoader = "Forge";
        Assert.True(vm.IsLoaderVersionEnabled);

        vm.SelectedLoader = "NeoForge";
        Assert.True(vm.IsLoaderVersionEnabled);
    }

    [Fact]
    public async Task InitializeVersions_NoManualSelection_SelectsLatest()
    {
        var fakeCatalog = new FakeLoaderCatalog();
        var vm = Create(fakeCatalog);

        await TestWait.UntilAsync(() => !vm.IsLoadingVersions && vm.SelectedMinecraftVersion is not null, "版本清單載入");

        Assert.Equal("26.3", vm.SelectedMinecraftVersion);
        Assert.Equal("Paper 26.3", vm.ServerName);
    }

    [Fact]
    public async Task LoadVersions_StaleResponse_KeepsNewerSelection()
    {
        var catalog = new PendingLoaderCatalog();
        var vm = Create(catalog);

        vm.SelectedLoader = "Fabric";
        vm.SelectedLoader = "Quilt";

        catalog.Complete(LoaderKind.Quilt, "Q1");
        catalog.Complete(LoaderKind.Fabric, "F1");
        catalog.Complete(LoaderKind.Paper, "P1");

        // 接續工作於 Complete 內同步執行，返回時過期回應已處理完畢
        Assert.Null(SynchronizationContext.Current);
        Assert.Equal(["Q1"], vm.AvailableMinecraftVersions);
    }

    [Fact]
    public void ResetForm_ManualServerName_FollowsLoaderAgain()
    {
        var vm = Create();
        vm.ServerName = "SuperServer";

        vm.ResetFormCommand.Execute(null);
        vm.SelectedLoader = "Fabric";

        Assert.Equal("Fabric", vm.ServerName);
    }

    [Fact]
    public void ReloadMinecraftVersionsCommand_Paper_IsDisabled()
    {
        var vm = Create();

        Assert.False(vm.ReloadMinecraftVersionsCommand.CanExecute(null));
        vm.SelectedLoader = "Fabric";
        Assert.True(vm.ReloadMinecraftVersionsCommand.CanExecute(null));
    }

    [Fact]
    public async Task ReloadMinecraftVersions_Failure_NotifiesWarning()
    {
        var ui = new ManualUiService();
        var vm = Create(new FailingReloadCatalog(), ui: ui);
        vm.SelectedLoader = "Fabric";

        await vm.ReloadMinecraftVersionsCommand.ExecuteAsync(null);

        Assert.Contains(ui.Notifications, n => n.Type == Presentation.Services.NotificationType.Warning && n.Message.Contains("重新整理 Minecraft 版本清單失敗", StringComparison.Ordinal));
        Assert.False(vm.IsLoadingVersions);
    }

    [Fact]
    public async Task CreateServerCommand_ValidInput_CreatesServerAndNotifiesSuccess()
    {
        using var rootTemp = new TempDirectory("msm-create-vm-");
        string javaExe = rootTemp.Combine("java.exe");
        await File.WriteAllTextAsync(javaExe, "stub java", TestContext.Current.CancellationToken);

        var ui = new ManualUiService();
        var serverManager = TestServerManagers.Create(rootTemp.FullName);
        var runtimeHost = new FakeServerRuntimeHost();
        string? navigatedPage = null;
        string? navigatedServer = null;

        using var vm = Create(
            loaderCatalog: new FakeLoaderCatalog(),
            systemMemoryMb: 16384,
            ui: ui,
            javaDetector: new FixedJavaRuntimeDetector(21, javaExe),
            serverManager: serverManager,
            launcher: new RecordingLauncher(),
            navigateCallback: (page, target) =>
            {
                navigatedPage = page;
                navigatedServer = target;
            },
            javaRequirementService: new FixedJavaRequirementService(21),
            runtimeHost: runtimeHost);

        await TestWait.UntilAsync(() => !vm.IsLoadingVersions && vm.SelectedMinecraftVersion is not null, "版本清單載入");
        vm.ServerName = "IntegrationTestServer";
        vm.JavaPath = javaExe;

        await vm.CreateServerCommand.ExecuteAsync(null);

        Assert.False(vm.IsCreating);
        Assert.Empty(ui.ErrorMessages);
        Assert.True(Directory.Exists(Path.Combine(rootTemp.FullName, "IntegrationTestServer")));
        var saved = await serverManager.GetServerAsync("IntegrationTestServer", TestContext.Current.CancellationToken);
        Assert.Equal(javaExe, saved?.JavaPath);
        Assert.Contains(ui.Notifications, n => n.Type == Presentation.Services.NotificationType.Success && n.Message.Contains("IntegrationTestServer", StringComparison.Ordinal));
        Assert.Equal("manage", navigatedPage);
        Assert.Equal("IntegrationTestServer", navigatedServer);
    }

    [Fact]
    public async Task CreateServerCommand_EmptyJavaPath_PersistsEmptyJavaPathForAutoDetection()
    {
        using var rootTemp = new TempDirectory("msm-create-auto-java-");
        string javaExe = rootTemp.Combine("java.exe");
        await File.WriteAllTextAsync(javaExe, "stub java", TestContext.Current.CancellationToken);

        var ui = new ManualUiService();
        var serverManager = TestServerManagers.Create(rootTemp.FullName);

        using var vm = Create(
            loaderCatalog: new FakeLoaderCatalog(),
            systemMemoryMb: 16384,
            ui: ui,
            javaDetector: new FixedJavaRuntimeDetector(21, javaExe),
            serverManager: serverManager,
            launcher: new RecordingLauncher(),
            javaRequirementService: new FixedJavaRequirementService(21),
            runtimeHost: new FakeServerRuntimeHost());

        await TestWait.UntilAsync(() => !vm.IsLoadingVersions && vm.SelectedMinecraftVersion is not null, "版本清單載入");
        vm.ServerName = "AutoJavaServer";

        await vm.CreateServerCommand.ExecuteAsync(null);

        var saved = await serverManager.GetServerAsync("AutoJavaServer", TestContext.Current.CancellationToken);
        Assert.NotNull(saved);
        Assert.Equal(string.Empty, saved.JavaPath);
    }

    [Fact]
    public void ApplyMaxMemoryPreset_ValidPreset_UpdatesMaxMemoryAndValidation()
    {
        var vm = Create(systemMemoryMb: 16384);

        Assert.Equal("4096 MB", vm.QuarterMemoryPresetLabel);
        Assert.Equal("8192 MB", vm.HalfMemoryPresetLabel);
        Assert.Equal("12288 MB", vm.ThreeQuarterMemoryPresetLabel);
        Assert.Contains("16384 MB", vm.MemoryRecommendationText);
        Assert.True(vm.ApplyMaxMemoryPresetCommand.CanExecute("1/4"));

        vm.ApplyMaxMemoryPresetCommand.Execute("1/4");
        Assert.Equal("4096", vm.MaxMemoryMb);
        Assert.False(vm.IsMemoryError);
        Assert.Empty(vm.MemoryWarningText);

        vm.ApplyMaxMemoryPresetCommand.Execute("1/2");
        Assert.Equal("8192", vm.MaxMemoryMb);
        Assert.False(vm.IsMemoryError);
        Assert.Empty(vm.MemoryWarningText);

        vm.ApplyMaxMemoryPresetCommand.Execute("3/4");
        Assert.Equal("12288", vm.MaxMemoryMb);
        Assert.False(vm.IsMemoryError);
        Assert.Contains("超過系統記憶體的一半", vm.MemoryWarningText);
    }

    [Fact]
    public void ApplyMaxMemoryPreset_DifferentOrUnknownSystemMemory_ScalesOrDisablesPresets()
    {
        var vm8G = Create(systemMemoryMb: 8192);
        Assert.Equal("2048 MB", vm8G.QuarterMemoryPresetLabel);
        Assert.Equal("4096 MB", vm8G.HalfMemoryPresetLabel);
        Assert.Equal("6144 MB", vm8G.ThreeQuarterMemoryPresetLabel);
        vm8G.ApplyMaxMemoryPresetCommand.Execute("3/4");
        Assert.Equal("6144", vm8G.MaxMemoryMb);

        var vmUnknown = Create(systemMemoryMb: 0);
        Assert.Equal("1/4", vmUnknown.QuarterMemoryPresetLabel);
        Assert.Equal("1/2", vmUnknown.HalfMemoryPresetLabel);
        Assert.Equal("3/4", vmUnknown.ThreeQuarterMemoryPresetLabel);
        Assert.False(vmUnknown.ApplyMaxMemoryPresetCommand.CanExecute("1/2"));
    }

    [Fact]
    public async Task JavaRequirementHint_SelectedVersionAndLocalJava_UpdatesReadyOrMissingStatus()
    {
        var detector = new FixedJavaRuntimeDetector([new JavaRuntimeInfo(@"C:\Java\21\bin\java.exe", 21, DetailedVersion: "21.0.5")]);
        using var vmReady = Create(
            loaderCatalog: new FakeLoaderCatalog(),
            javaDetector: detector,
            javaRequirementService: new FixedJavaRequirementService(21),
            runtimeHost: new FakeServerRuntimeHost());

        await TestWait.UntilAsync(() => !string.IsNullOrEmpty(vmReady.JavaRequirementHint), "就緒狀態更新");

        Assert.False(vmReady.IsJavaRequirementMissing);
        Assert.Contains("需要 Java 21", vmReady.JavaRequirementHint);
        Assert.Contains("21.0.5", vmReady.JavaRequirementHint);

        using var vmMissing = Create(
            loaderCatalog: new FakeLoaderCatalog(),
            javaDetector: new FixedJavaRuntimeDetector([]),
            javaRequirementService: new FixedJavaRequirementService(21),
            runtimeHost: new FakeServerRuntimeHost());

        await TestWait.UntilAsync(() => !string.IsNullOrEmpty(vmMissing.JavaRequirementHint), "缺少狀態更新");

        Assert.True(vmMissing.IsJavaRequirementMissing);
        Assert.Contains("缺少 Java 21", vmMissing.JavaRequirementHint);
    }

    private sealed class FailingReloadCatalog : ILoaderCatalogService
    {
        public Task<IReadOnlyList<LoaderVersion>> GetMinecraftVersionsForLoaderAsync(LoaderKind loader, bool includeSnapshots = false, bool forceReload = false, CancellationToken cancellationToken = default) =>
            forceReload ? throw new HttpRequestException("offline") : Task.FromResult<IReadOnlyList<LoaderVersion>>([]);

        public Task<IReadOnlyList<LoaderVersion>> GetPaperMinecraftVersionsAsync(bool forceReload = false, CancellationToken cancellationToken = default) =>
            Task.FromResult<IReadOnlyList<LoaderVersion>>([]);

        public Task<IReadOnlyList<LoaderVersion>> GetLoaderVersionsAsync(LoaderKind loader, string minecraftVersion, CancellationToken cancellationToken = default) =>
            Task.FromResult<IReadOnlyList<LoaderVersion>>([]);

        public Task ForceReloadAllLoadersAsync(CancellationToken cancellationToken = default) => Task.CompletedTask;
        public Task WarmupLoadersAsync(CancellationToken cancellationToken = default) => Task.CompletedTask;
    }

    /// <summary>版本請求待測試完成；接續工作於 <see cref="Complete"/> 內同步執行</summary>
    private sealed class PendingLoaderCatalog : ILoaderCatalogService
    {
        private readonly System.Collections.Concurrent.ConcurrentDictionary<LoaderKind, TaskCompletionSource<IReadOnlyList<LoaderVersion>>> _pending = new();

        public void Complete(LoaderKind loader, string version) =>
            Request(loader).SetResult([new(version)]);

        private TaskCompletionSource<IReadOnlyList<LoaderVersion>> Request(LoaderKind loader) =>
            _pending.GetOrAdd(loader, static _ => new());

        public Task<IReadOnlyList<LoaderVersion>> GetMinecraftVersionsForLoaderAsync(LoaderKind loader, bool includeSnapshots = false, bool forceReload = false, CancellationToken cancellationToken = default) =>
            Request(loader).Task;

        public Task<IReadOnlyList<LoaderVersion>> GetPaperMinecraftVersionsAsync(bool forceReload = false, CancellationToken cancellationToken = default) =>
            Request(LoaderKind.Paper).Task;

        public Task<IReadOnlyList<LoaderVersion>> GetLoaderVersionsAsync(LoaderKind loader, string minecraftVersion, CancellationToken cancellationToken = default) =>
            Task.FromResult<IReadOnlyList<LoaderVersion>>([new("最新穩定版")]);

        public Task ForceReloadAllLoadersAsync(CancellationToken cancellationToken = default) => Task.CompletedTask;
        public Task WarmupLoadersAsync(CancellationToken cancellationToken = default) => Task.CompletedTask;
    }

    private sealed class FakeLoaderCatalog : ILoaderCatalogService
    {
        public Task<IReadOnlyList<LoaderVersion>> GetMinecraftVersionsForLoaderAsync(LoaderKind loader, bool includeSnapshots = false, bool forceReload = false, CancellationToken cancellationToken = default) =>
            Task.FromResult<IReadOnlyList<LoaderVersion>>([new("26.3"), new("1.21.4"), new("1.20.1")]);

        public Task<IReadOnlyList<LoaderVersion>> GetPaperMinecraftVersionsAsync(bool forceReload = false, CancellationToken cancellationToken = default) =>
            Task.FromResult<IReadOnlyList<LoaderVersion>>([new("26.3"), new("1.21.4")]);

        public Task<IReadOnlyList<LoaderVersion>> GetLoaderVersionsAsync(LoaderKind loader, string minecraftVersion, CancellationToken cancellationToken = default) =>
            Task.FromResult<IReadOnlyList<LoaderVersion>>([new("最新穩定版")]);

        public Task ForceReloadAllLoadersAsync(CancellationToken cancellationToken = default) => Task.CompletedTask;
        public Task WarmupLoadersAsync(CancellationToken cancellationToken = default) => Task.CompletedTask;
    }

    [Fact]
    public async Task CreateServerCommand_RequirementLookupFails_FallsBackToCachedJavaMajor()
    {
        using var rootTemp = new TempDirectory("msm-create-fallback-");
        string javaExe = rootTemp.Combine("java21.exe");
        await File.WriteAllTextAsync(javaExe, "stub java 21", TestContext.Current.CancellationToken);

        var ui = new ManualUiService();
        var reqService = new FailingLookupCachedJavaRequirementService(21);
        var javaDetector = new FixedJavaRuntimeDetector(21, javaExe);

        using var vm = Create(
            loaderCatalog: new FakeLoaderCatalog(),
            systemMemoryMb: 16384,
            ui: ui,
            javaDetector: javaDetector,
            javaRequirementService: reqService);

        await TestWait.UntilAsync(() => !vm.IsLoadingVersions && vm.SelectedMinecraftVersion is not null, "等待版本清單載入");
        vm.ServerName = "FallbackTest";
        vm.JavaPath = string.Empty;

        await vm.CreateServerCommand.ExecuteAsync(null);

        Assert.DoesNotContain("Java 版本不相符", ui.ErrorTitles);
        Assert.DoesNotContain(ui.Notifications, static n => n.Message.Contains("未設定合適的 Java 執行檔路徑", StringComparison.Ordinal));
        Assert.Contains("建立伺服器失敗", ui.ErrorTitles);
    }

    private sealed class FailingLookupCachedJavaRequirementService(int cachedMajor) : IMinecraftJavaRequirementService
    {
        public Task<int> GetRequiredJavaMajorAsync(string minecraftVersion, CancellationToken cancellationToken = default) =>
            Task.FromException<int>(new HttpRequestException("模擬網路錯誤"));

        public int? GetCachedJavaMajor(string minecraftVersion) => cachedMajor;

        public Task<IReadOnlyDictionary<string, int>> PreloadAllJavaRequirementsAsync(bool force = false, CancellationToken cancellationToken = default) =>
            Task.FromResult<IReadOnlyDictionary<string, int>>(new Dictionary<string, int>());

        public IReadOnlyList<int> GetCachedAvailableJavaMajors() => [cachedMajor];

        public void ReloadCache()
        {
        }
    }
}

public sealed class CreateServerSynchronizationTests
{
    [Fact]
    public void ServerName_LoaderOrVersionChanged_Synchronizes()
    {
        var vm = CreateServerViewModelTests.Create();
        // 初始切換 loader（版本尚未載入時與 loader 同步）
        vm.SelectedLoader = "Fabric";
        Assert.Equal("Fabric", vm.ServerName);

        // 切換版本
        vm.SelectedMinecraftVersion = "1.20.1";
        Assert.Equal("Fabric 1.20.1", vm.ServerName);

        // 帶字尾切換
        vm.ServerName = "Fabric 1.20.1 - 冒險伺服器";
        vm.SelectedLoader = "Forge";
        Assert.Equal("Forge 1.20.1 - 冒險伺服器", vm.ServerName);

        // 完全自訂名稱不覆蓋
        vm.ServerName = "SuperServer";
        vm.SelectedLoader = "NeoForge";
        Assert.Equal("SuperServer", vm.ServerName);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task OpenManageJava_AppliedOrCancelled_UpdatesJavaPathOnlyWhenApplied(bool apply)
    {
        const string Picked = @"C:\Java\jdk-21\bin\java.exe";
        var ui = new ManageJavaPickingUiService(apply ? Picked : null);
        var vm = CreateServerViewModelTests.Create(ui: ui);
        string original = vm.JavaPath;

        await vm.OpenManageJavaCommand.ExecuteAsync(null);

        Assert.Equal(1, ui.OpenedCount);
        Assert.Equal(apply ? Picked : original, vm.JavaPath);
    }

    private sealed class ManageJavaPickingUiService(string? pickedJavaPath) : NoOpUiService
    {
        public int OpenedCount { get; private set; }

        public override Task<bool?> ShowManageJavaAsync(ManageJavaViewModel viewModel)
        {
            OpenedCount++;
            if (pickedJavaPath is null)
            {
                return Task.FromResult<bool?>(false);
            }

            viewModel.SelectedJava = new JavaItemViewModel { DisplayName = "Java 21", MajorVersion = 21, ExecutablePath = pickedJavaPath };
            viewModel.Apply();
            return Task.FromResult<bool?>(true);
        }
    }

    [Fact]
    public void SelectedMinecraftVersion_NullFromComboBoxReset_IsIgnored()
    {
        var vm = CreateServerViewModelTests.Create();
        vm.SelectedMinecraftVersion = "1.21.4";

        vm.SelectedMinecraftVersion = null!;

        Assert.Null(vm.SelectedMinecraftVersion);
    }
}
