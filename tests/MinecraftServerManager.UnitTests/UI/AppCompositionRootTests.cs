using MinecraftServerManager.Infrastructure.Settings;
using MinecraftServerManager.Infrastructure.Utilities;
using MinecraftServerManager.Presentation;
using MinecraftServerManager.Presentation.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

/// <summary>組合根於隔離使用者資料目錄下建構與釋放</summary>
[Collection("EnvironmentVariableCollection")]
public sealed class AppCompositionRootTests : IDisposable
{

    private readonly TempDirectory _testRootTemp = new("msm-composition-test-");
    private readonly string _testRoot;

    public AppCompositionRootTests()
    {
        _testRoot = _testRootTemp.FullName;
    }

    public void Dispose() => _testRootTemp.Dispose();

    [Fact]
    public async Task Constructor_IsolatedDataDir_BuildsObjectGraph()
    {
        string userDataDir = Path.Combine(_testRoot, "userdata");
        using var scoped = new ScopedEnvironmentVariable("MSM_USER_DATA_DIR", userDataDir);
        Assert.Equal(Path.GetFullPath(userDataDir), RuntimePaths.GetUserDataDir());

        var ui = NoOpUiService.Instance;
        await using var root = new AppCompositionRoot(_testRoot, ui, ui, ui, ui, ui, new SettingsManager(_testRoot), new Infrastructure.Process.ProcessRunner(), new Infrastructure.Process.ShellLauncher(static _ => { }), NoOp.Create<IAccentColorService>());

        Assert.NotNull(root.MainViewModel);
        Assert.False(root.IsServerRunning);

        // 建立頁面可成功導覽，代表各頁面的相依注入完整
        root.MainViewModel.Navigate("manage");
        var manageVm = Assert.IsType<ManageServerViewModel>(root.MainViewModel.CurrentPage);

        // 等待導覽觸發之背景清單更新完成，避免釋放後仍存取暫存目錄
        await WaitUntilIdleAsync(manageVm.List);
    }

    [Fact]
    public async Task DisposeAsync_WaitsForBackgroundWarmupToFinish()
    {
        string userDataDir = Path.Combine(_testRoot, "warmup-userdata");
        using var scoped = new ScopedEnvironmentVariable("MSM_USER_DATA_DIR", userDataDir);
        var ui = NoOpUiService.Instance;
        var root = new AppCompositionRoot(
            _testRoot,
            ui,
            ui,
            ui,
            ui,
            ui,
            new SettingsManager(_testRoot),
            new Infrastructure.Process.ProcessRunner(),
            new Infrastructure.Process.ShellLauncher(static _ => { }),
            NoOp.Create<IAccentColorService>());
        var started = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var finish = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);

        root.StartBackgroundWarmup(async _ =>
        {
            started.TrySetResult();
            await finish.Task.ConfigureAwait(false);
        });
        await started.Task.WaitAsync(TestContext.Current.CancellationToken);

        Task disposeTask = root.DisposeAsync().AsTask();
        Assert.False(disposeTask.IsCompleted);

        finish.TrySetResult();
        await disposeTask;
    }

    [Fact]
    public async Task DisposeAsync_CalledTwice_IsIdempotent()
    {
        string userDataDir = Path.Combine(_testRoot, "dispose-userdata");
        using var scoped = new ScopedEnvironmentVariable("MSM_USER_DATA_DIR", userDataDir);
        var ui = NoOpUiService.Instance;
        var root = new AppCompositionRoot(_testRoot, ui, ui, ui, ui, ui, new SettingsManager(_testRoot), new Infrastructure.Process.ProcessRunner(), new Infrastructure.Process.ShellLauncher(static _ => { }), NoOp.Create<IAccentColorService>());
        root.StartBackgroundWarmup(static _ => Task.CompletedTask);

        // 主視窗關閉與結束流程可能各釋放一次，第二次須直接返回
        await root.DisposeAsync();
        ValueTask second = root.DisposeAsync();

        Assert.True(second.IsCompletedSuccessfully);
        await second;
    }

    private static Task WaitUntilIdleAsync(ServerListViewModel list) =>
        TestWait.UntilAsync(() => !list.IsBusy, "伺服器清單更新完成");
}
