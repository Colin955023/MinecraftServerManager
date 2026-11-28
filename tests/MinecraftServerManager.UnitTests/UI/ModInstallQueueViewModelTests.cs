using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Mods;
using MinecraftServerManager.Presentation.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class ModInstallQueueViewModelTests : IAsyncDisposable
{
    private const string OfficialBase = "https://cdn.modrinth.com/data/";
    private readonly TempDirectory _temp = new("msm-mod-queue-");
    private readonly FakeServerRuntimeHost _host = new();

    public async ValueTask DisposeAsync()
    {
        await _host.DisposeAsync();
        _temp.Dispose();
    }

    private ServerConfig CreateServer(string name = "FabricSrv", LoaderKind loader = LoaderKind.Fabric) =>
        TestServerConfigs.Create(name, loader: loader, loaderVersion: "0.16.0", path: _temp.Combine(name));

    private (ModInstallQueueViewModel Vm, ModsContext Context, ManualUiService Ui, StubModrinthClient Modrinth, FakeQueueModManager ModManager, FakeQueueFileService FileService) CreateVm(
        ServerConfig? server = null,
        IModDependencyPlanner? planner = null)
    {
        var context = new ModsContext();
        if (server is not null)
        {
            context.SetServer(server);
        }

        var ui = new ManualUiService();
        var modrinth = new StubModrinthClient();
        var modManager = new FakeQueueModManager();
        var fileService = new FakeQueueFileService();
        var depPlanner = planner ?? new ModDependencyPlanner(modrinth);
        var vm = new ModInstallQueueViewModel(context, depPlanner, fileService, ui, ui, ui, modManager, modrinth, _host);
        return (vm, context, ui, modrinth, modManager, fileService);
    }

    [Fact]
    public async Task PickVersionAndQueueAsync_NullOrRejectedClientOnly_DoesNotQueue()
    {
        var (vm, _, ui, _, _, _) = CreateVm(CreateServer());
        using (vm)
        {
            await vm.PickVersionAndQueueAsync(null);
            Assert.Empty(vm.InstallQueue);

            ui.ConfirmResult = false;
            await vm.PickVersionAndQueueAsync(new OnlineModRowItem { Id = "c1", Title = "ClientOnly", ServerSide = "unsupported" });

            Assert.Single(ui.ConfirmMessages);
            Assert.Contains("純用戶端", ui.ConfirmMessages[0], StringComparison.Ordinal);
            Assert.Empty(vm.InstallQueue);
        }
    }

    [Fact]
    public async Task PickVersionAndQueueAsync_WithDependenciesAndDeduplication_QueuesSelectedAndPlans()
    {
        var server = CreateServer();
        var existingDep = new LocalModInfo("dep-up", "OldDep", "old-dep.jar.disabled", "1.0.0", "1.21.4", "fabric", status: ModStatus.Disabled);
        var depInstall = new OnlineModVersion(
            "v-dep-new", "2.0.0", "NewDep",
            files: [new ModFile("new-dep.jar", OfficialBase + "dep1/new-dep.jar", IsPrimary: true, Hashes: new Dictionary<string, string> { ["sha512"] = "h1" })],
            projectId: "dep-new");
        var depUpdate = new OnlineModVersion(
            "v-dep-up", "2.1.0", "UpDep",
            files: [new ModFile("up-dep.jar", OfficialBase + "dep2/up-dep.jar", IsPrimary: true)],
            projectId: "dep-up");

        var planner = new FakeDependencyPlanner([
            new ModDependencyPlanItem(depInstall, ModInstallAction.Install, Reason: "必要相依"),
            new ModDependencyPlanItem(depUpdate, ModInstallAction.Update, existingDep, Reason: "升級相依")
        ]);

        var (vm, _, ui, modrinth, _, _) = CreateVm(server, planner);
        using (vm)
        {
            modrinth.Versions["main-mod"] =
            [
                new OnlineModVersion(
                    "v1", "1.0.0", "MainMod",
                    files: [new ModFile("main.jar", OfficialBase + "main/main.jar", IsPrimary: true)],
                    dependencies: [new OnlineModDependency("dep-new", ModDependencyType.Required)],
                    projectId: "main-mod")
            ];

            ui.ConfirmResult = true;
            ui.OnShowModVersionPickerAsync = async picker =>
            {
                await picker.LoadVersionsAsync();
                picker.QueueCommand.Execute(null);
                return true;
            };

            var row = new OnlineModRowItem { Id = "main-mod", Title = "MainMod", ServerSide = "required" };
            await vm.PickVersionAndQueueAsync(row);

            Assert.Equal(3, vm.InstallQueue.Count);
            Assert.Equal("安裝清單：2 個新增，1 個更新", vm.InstallQueueHint);
            Assert.Equal("安裝", vm.InstallQueue[0].ActionText);
            Assert.Equal("1.0.0", vm.InstallQueue[0].VersionDisplay);
            Assert.Equal("更新", vm.InstallQueue[2].ActionText);
            Assert.Equal("1.0.0 ➔ 2.1.0", vm.InstallQueue[2].VersionDisplay);
            Assert.True(vm.InstallQueue[2].PreserveDisabledState);
            Assert.Contains(ui.ConfirmMessages, static m => m.Contains("【全新安裝】", StringComparison.Ordinal) && m.Contains("【更新升級】", StringComparison.Ordinal));

            // 再次挑選相同版本時主檔與相依皆不重複加入
            await vm.PickVersionAndQueueAsync(row);
            Assert.Equal(3, vm.InstallQueue.Count);
        }
    }

    [Fact]
    public async Task PickVersionAndQueueAsync_ServerSwitchedDuringConfirm_SkipsDependencies()
    {
        var serverA = CreateServer("ServerA");
        var serverB = CreateServer("ServerB");
        var depVer = new OnlineModVersion("v-d", "1.0", "Dep", files: [new ModFile("d.jar", OfficialBase + "d/d.jar", IsPrimary: true)], projectId: "dep");
        var planner = new FakeDependencyPlanner([new ModDependencyPlanItem(depVer, ModInstallAction.Install)]);

        var (vm, context, ui, modrinth, _, _) = CreateVm(serverA, planner);
        using (vm)
        {
            modrinth.Versions["m1"] =
            [
                new OnlineModVersion("v1", "1.0", "M1",
                    files: [new ModFile("m1.jar", OfficialBase + "m1/m1.jar", IsPrimary: true)],
                    dependencies: [new OnlineModDependency("dep", ModDependencyType.Required)],
                    projectId: "m1")
            ];
            ui.OnShowModVersionPickerAsync = async picker =>
            {
                await picker.LoadVersionsAsync();
                picker.QueueCommand.Execute(null);
                return true;
            };
            ui.OnConfirm = () => context.SetServer(serverB);

            await vm.PickVersionAndQueueAsync(new OnlineModRowItem { Id = "m1", Title = "M1" });

            Assert.Empty(vm.InstallQueue); // OnServerChanged 清空佇列且相依不再補加
        }
    }

    [Fact]
    public async Task InstallQueuedModsAsync_GuardsEmptyNoServerRunningAndUnofficial()
    {
        var (vm, context, ui, _, _, _) = CreateVm();
        using (vm)
        {
            // 1. 空佇列
            await vm.InstallQueuedModsAsync(TestContext.Current.CancellationToken);
            Assert.Equal(NotificationType.Warning, ui.LastNotification!.Value.Type);

            // 2. 未選伺服器
            vm.InstallQueue.Add(new ModInstallQueueItem { Title = "Unofficial", FileName = "bad.jar", DownloadUrl = "https://evil.example/bad.jar" });
            await vm.InstallQueuedModsAsync(TestContext.Current.CancellationToken);
            Assert.Contains("伺服器", ui.LastNotification!.Value.Message, StringComparison.Ordinal);

            // 3. 伺服器執行中
            var server = CreateServer("RunningSrv");
            context.SetServer(server);
            vm.InstallQueue.Add(new ModInstallQueueItem { Title = "Unofficial", FileName = "bad.jar", DownloadUrl = "https://evil.example/bad.jar" });
            _host.GetFake("RunningSrv").IsRunning = true;
            await vm.InstallQueuedModsAsync(TestContext.Current.CancellationToken);
            Assert.Contains("先停止", ui.LastNotification!.Value.Message, StringComparison.Ordinal);

            // 4. 全為非官方來源
            _host.GetFake("RunningSrv").IsRunning = false;
            await vm.InstallQueuedModsAsync(TestContext.Current.CancellationToken);
            Assert.Contains("非官方", ui.LastNotification!.Value.Message, StringComparison.Ordinal);
            Assert.Single(vm.InstallQueue);
        }
    }

    [Fact]
    public async Task InstallQueuedModsAsync_MixedSuccessAndFailure_PreservesDisabledDeletesOldAndKeepsFailed()
    {
        var server = CreateServer("InstallSrv");
        var (vm, context, ui, _, modManager, fileService) = CreateVm(server);
        int modsChangedCount = 0;
        context.RegisterModsChangedHandler(() => { modsChangedCount++; return Task.CompletedTask; });
        fileService.ThrowOnCleanup = true;
        modManager.FailFiles.Add("fail.jar");
        modManager.ThrowFiles.Add("boom.jar");

        using (vm)
        {
            vm.InstallQueue.Add(new ModInstallQueueItem
            {
                Title = "UpdatedDisabled",
                FileName = "new.jar",
                OldFileName = "old.jar.disabled",
                DownloadUrl = OfficialBase + "a/new.jar",
                Action = ModInstallAction.Update,
                PreserveDisabledState = true
            });
            vm.InstallQueue.Add(new ModInstallQueueItem
            {
                Title = "FailedMod",
                FileName = "fail.jar",
                DownloadUrl = OfficialBase + "b/fail.jar"
            });
            vm.InstallQueue.Add(new ModInstallQueueItem
            {
                Title = "BoomMod",
                FileName = "boom.jar",
                DownloadUrl = OfficialBase + "c/boom.jar"
            });
            vm.UpdateInstallQueueHint();

            await vm.InstallQueuedModsAsync(TestContext.Current.CancellationToken);

            Assert.Equal(1, modsChangedCount);
            Assert.Contains(("new.jar", false), modManager.DisabledCalls);
            Assert.Contains("old.jar.disabled", fileService.DeletedOldFiles);
            Assert.Equal(2, vm.InstallQueue.Count); // 失敗與例外保留於佇列
            Assert.Equal(NotificationType.Warning, ui.LastNotification!.Value.Type);
            Assert.Contains("已成功安裝 1 個模組，2 個失敗", ui.LastNotification!.Value.Message, StringComparison.Ordinal);

            vm.ClearInstallQueue();
            Assert.Empty(vm.InstallQueue);
            Assert.Equal("安裝清單為空", vm.InstallQueueHint);
        }
    }

    [Fact]
    public async Task PickVersionAndQueueAsync_InstallImmediately_AndViewInstallQueue_TriggersInstall()
    {
        var server = CreateServer("ImmediateSrv", LoaderKind.Paper);
        var (vm, _, ui, modrinth, modManager, _) = CreateVm(server);
        using (vm)
        {
            modrinth.Versions["p1"] =
            [
                new OnlineModVersion("vp1", "1.0", "Plugin1",
                    files: [new ModFile("p1.jar", OfficialBase + "p1/p1.jar", IsPrimary: true)],
                    projectId: "p1")
            ];
            ui.OnShowModVersionPickerAsync = async picker =>
            {
                await picker.LoadVersionsAsync();
                picker.InstallCommand.Execute(null);
                return true;
            };

            await vm.PickVersionAndQueueAsync(new OnlineModRowItem { Id = "p1", Title = "Plugin1" });

            Assert.Single(modManager.InstalledFiles);
            Assert.Empty(vm.InstallQueue);
            Assert.Equal(NotificationType.Success, ui.LastNotification!.Value.Type);
            Assert.Contains("外掛", ui.LastNotification!.Value.Message, StringComparison.Ordinal);

            // ViewInstallQueueAsync 確認後背景觸發安裝
            vm.InstallQueue.Add(new ModInstallQueueItem { Title = "P2", FileName = "p2.jar", DownloadUrl = OfficialBase + "p2/p2.jar" });
            ui.ModInstallQueueResult = true;
            await vm.ViewInstallQueueAsync();
            await TestWait.UntilAsync(() => modManager.InstalledFiles.Contains("p2.jar"), "檢視視窗確認後完成安裝");

            vm.Dispose(); // 重複釋放冪等
        }
    }

    private sealed class FakeDependencyPlanner(IReadOnlyList<ModDependencyPlanItem> plans) : IModDependencyPlanner
    {
        public OnlineModCompatibilityReport EvaluateCompatibility(
            OnlineModVersion targetVersion,
            string serverMinecraftVersion,
            LoaderKind serverLoader,
            IReadOnlyList<LocalModInfo> installedMods,
            string? serverSide = null) =>
            throw new NotSupportedException();

        public Task<IReadOnlyList<ModDependencyPlanItem>> ResolveDependenciesRecursivelyAsync(
            IReadOnlyList<OnlineModDependency> initialDependencies,
            string serverMinecraftVersion,
            LoaderKind serverLoader,
            IReadOnlyList<LocalModInfo> installedMods,
            string? rootProjectId = null,
            int maxDepth = 5,
            int maxItems = 20,
            bool upgradeInstalled = true,
            CancellationToken cancellationToken = default) =>
            Task.FromResult(plans);
    }

    private sealed class FakeQueueFileService : IModFileService
    {
        public bool ThrowOnCleanup { get; set; }
        public List<string> DeletedOldFiles { get; } = [];

        public bool IsOfficialModrinthSource(string? url) =>
            url is not null && url.StartsWith(OfficialBase, StringComparison.OrdinalIgnoreCase);

        public Task CleanupStagingDirectoryAsync(string serverPath, LoaderKind loader = LoaderKind.Unknown, CancellationToken cancellationToken = default) =>
            ThrowOnCleanup ? Task.FromException(new IOException("清理失敗")) : Task.CompletedTask;

        public Task<string> EnsureModsDirectoryAsync(string serverPath, LoaderKind loader = LoaderKind.Unknown, CancellationToken cancellationToken = default) =>
            Task.FromResult(serverPath);

        public Task<string> ResolveModFilePathAsync(string serverPath, string fileName, LoaderKind loader = LoaderKind.Unknown, CancellationToken cancellationToken = default) =>
            Task.FromResult(Path.Combine(serverPath, fileName));

        public Task DeleteModFileVariantsAsync(string serverPath, string fileName, LoaderKind loader = LoaderKind.Unknown, CancellationToken cancellationToken = default)
        {
            lock (DeletedOldFiles)
            {
                DeletedOldFiles.Add(fileName);
            }

            return Task.CompletedTask;
        }
    }

    private sealed class FakeQueueModManager : IModManager
    {
        public HashSet<string> FailFiles { get; } = new(StringComparer.OrdinalIgnoreCase);
        public HashSet<string> ThrowFiles { get; } = new(StringComparer.OrdinalIgnoreCase);
        public List<string> InstalledFiles { get; } = [];
        public List<(string FileName, bool Enabled)> DisabledCalls { get; } = [];

        public Task<IReadOnlyList<LocalModInfo>> GetModsAsync(string serverDirectory, bool includeDisabled = true, LoaderKind loader = LoaderKind.Unknown, bool computeMissingHashes = true, CancellationToken cancellationToken = default) =>
            Task.FromResult<IReadOnlyList<LocalModInfo>>([]);

        public Task<LocalModMutationResult> SetModStateAsync(string serverDirectory, string modId, bool enable, LoaderKind loader = LoaderKind.Unknown, CancellationToken cancellationToken = default)
        {
            lock (DisabledCalls)
            {
                DisabledCalls.Add((modId, enable));
            }

            return Task.FromResult(new LocalModMutationResult(ModOperationStatus.Completed));
        }

        public Task<LocalModMutationResult> DeleteModsAsync(string serverDirectory, IReadOnlyList<string> modIds, LoaderKind loader = LoaderKind.Unknown, CancellationToken cancellationToken = default) =>
            Task.FromResult(new LocalModMutationResult(ModOperationStatus.Completed));

        public Task<LocalModMutationResult> ImportModAsync(string serverDirectory, string sourceFilePath, LoaderKind loader = LoaderKind.Unknown, CancellationToken cancellationToken = default) =>
            Task.FromResult(new LocalModMutationResult(ModOperationStatus.Completed));

        public Task<ModFileOperationResult> InstallOnlineModAsync(
            string serverDirectory,
            string downloadUrl,
            string fileName,
            string? expectedHash = null,
            string? hashAlgorithm = null,
            IProgress<int>? progress = null,
            LoaderKind loader = LoaderKind.Unknown,
            CancellationToken cancellationToken = default)
        {
            if (ThrowFiles.Contains(fileName))
            {
                return Task.FromException<ModFileOperationResult>(new IOException("模擬下載例外"));
            }

            if (FailFiles.Contains(fileName))
            {
                return Task.FromResult(new ModFileOperationResult(ModOperationStatus.Failed, Message: "雜湊不符"));
            }

            lock (InstalledFiles)
            {
                InstalledFiles.Add(fileName);
            }

            return Task.FromResult(new ModFileOperationResult(ModOperationStatus.Completed));
        }
    }
}
