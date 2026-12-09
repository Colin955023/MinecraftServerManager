using Microsoft.UI.Xaml;
using Microsoft.Windows.AppLifecycle;
using MinecraftServerManager.App.Services;
using MinecraftServerManager.Core;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Process;
using MinecraftServerManager.Infrastructure.Settings;
using MinecraftServerManager.Infrastructure.Utilities;
using MinecraftServerManager.Presentation;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.App;

/// <summary>應用程式進入點與整體生命週期管理</summary>
public partial class App : Application
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(App));
    private static readonly bool IsSmokeTest = Environment.GetCommandLineArgs().Any(a => string.Equals(a, "--smoke-test", StringComparison.OrdinalIgnoreCase));

    public App()
    {
        InitializeComponent();
    }

    private static string SingleInstanceKey => IsSmokeTest ? $"MinecraftServerManager.SmokeTest.{Environment.ProcessId}" : "MinecraftServerManager";

    public static void ReleaseSingleInstanceLock()
    {
        try
        {
            AppInstance.GetCurrent().UnregisterKey();
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "解除 AppInstance 單一實體註冊失敗");
        }
    }

    /// <summary>重新啟動失敗時重新註冊單一實體金鑰，避免使用者另開第二個執行個體</summary>
    public static void ReacquireSingleInstanceLock()
    {
        try
        {
            AppInstance.FindOrRegisterForKey(SingleInstanceKey);
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "重新註冊 AppInstance 單一實體失敗");
        }
    }

    protected override async void OnLaunched(LaunchActivatedEventArgs args)
    {
        base.OnLaunched(args);

        // 1. 最先註冊全域未處理例外處理常式
        UnhandledException += OnAppUnhandledException;
        AppDomain.CurrentDomain.UnhandledException += OnCurrentDomainUnhandledException;
        TaskScheduler.UnobservedTaskException += OnUnobservedTaskException;

        // 2. 單一實體防護：AppInstance 喚醒既有執行個體（煙霧測試改用獨立金鑰，避免與既有執行個體衝突誤判）
        try
        {
            var mainInstance = AppInstance.FindOrRegisterForKey(SingleInstanceKey);
            if (!mainInstance.IsCurrent)
            {
                var activatedArgs = AppInstance.GetCurrent().GetActivatedEventArgs();
                await mainInstance.RedirectActivationToAsync(activatedArgs);
                Environment.Exit(0);
                return;
            }
        }
        catch (OperationCanceledException)
        {
            Logger.Information("單一實體檢查已取消");
        }
        catch (Exception ex)
        {
            ShowNativeErrorMessageBox("單一實體檢查失敗", ex);
            Environment.Exit(1);
            return;
        }

        // 3. 於背景並行初始化記錄管線與當機診斷（原生閃退改以工作階段標記與 UI 例外追蹤留線索），以及讀取設定檔並驗證既有伺服器目錄，避免 UI 執行緒同步檔案 I/O
        int uiThreadId = Environment.CurrentManagedThreadId;
        var loggingTask = Task.Run(() =>
        {
            AppLogging.Initialize();
            Logger.Information("Minecraft Server Manager 啟動中（版本 {Version}）", AppInfo.Version);
            CrashDiagnostics.Install(uiThreadId);
        });
        var settingsTask = Task.Run(async () =>
        {
            var settings = new SettingsManager(RuntimePaths.GetUserDataDir());
            return (Settings: settings, ServersRoot: await TryResolveExistingServersRootAsync(settings));
        });
        await loggingTask;

        // 最後註冊：其他結束處理常式寫完記錄後再排清並釋放記錄檔
        AppDomain.CurrentDomain.ProcessExit += static (_, _) => AppLogging.Shutdown();

        AccentColorService? accentColorService = null;
        WinUiService? uiService = null;
        AppCompositionRoot? compositionRoot = null;
        MainWindow? mainWindow = null;
        bool windowEventsBound = false;
        bool rootTransferredToWindow = false;
        try
        {
            var (settingsManager, serversRoot) = await settingsTask;

            // 4. 先套用強調色再建立視窗，使控制項一開始就解析到可就地更新的筆刷
            var dispatcherQueue = Microsoft.UI.Dispatching.DispatcherQueue.GetForCurrentThread();
#pragma warning disable CA2000 // 所有權於註冊 mainWindow.Closed 後移交視窗關閉流程，之前發生例外由 catch 釋放
            accentColorService = new AccentColorService(action => dispatcherQueue.TryEnqueue(() => action()));
#pragma warning restore CA2000
            accentColorService.ApplyAccentColor(settingsManager.GetCustomAccentColor());

            var audioFeedback = new AudioFeedback(settingsManager);
#pragma warning disable CA2000 // 主視窗生命週期等同應用程式，由視窗關閉或 DisposeUninitializedAsync 釋放
            mainWindow = new MainWindow(audioFeedback);
#pragma warning restore CA2000
            var processRunner = new ProcessRunner();
#pragma warning disable CA2000 // 所有權於註冊 mainWindow.Closed 後移交視窗關閉流程，之前發生例外由 catch 釋放
            uiService = new WinUiService(dispatcherQueue, processRunner, accentColorService, audioFeedback);
#pragma warning restore CA2000
            uiService.RegisterMainWindow(mainWindow);

            // 再次啟動時由重新導向的啟用事件喚醒既有主視窗，關閉時解除訂閱避免洩漏
            var currentInstance = AppInstance.GetCurrent();
            void OnInstanceActivated(object? sender, AppActivationArguments e) => uiService.ActivateMainWindow();
            currentInstance.Activated += OnInstanceActivated;
            mainWindow.Closed += (_, _) =>
            {
                currentInstance.Activated -= OnInstanceActivated;
                uiService.Dispose();
                accentColorService.Dispose();

                // 服務釋放時仍可能寫日誌，最後才關閉日誌
                AppLogging.Shutdown();
            };
            windowEventsBound = true;

            // 5. 先還原位置；若已有有效伺服器目錄則與開窗並行初始化組合根與背景預熱，僅首次啟動才等待 Loaded 彈引導對話框
            mainWindow.PrepareForActivation(settingsManager, uiService);
            if (string.IsNullOrWhiteSpace(serversRoot))
            {
                mainWindow.Activate();
                await mainWindow.WaitForLoadedAsync();
                serversRoot = await PromptServersRootAsync(settingsManager, uiService);
                if (string.IsNullOrWhiteSpace(serversRoot))
                {
                    Logger.Information("使用者未選取伺服器目錄或選擇結束，正常關閉應用程式");
                    await mainWindow.DisposeAsync();
                    uiService.Dispose();
                    accentColorService.Dispose();
                    uiService.ShutdownApplication(0);
                    return;
                }
            }

            // 6. 建構組合根並載入主畫面，既有目錄情境於 Activate 前即完成初始化與啟動預熱
#pragma warning disable CA2000 // 所有權於 InitializeViewModel 移交 MainWindow.DisposeAsync
            compositionRoot = new AppCompositionRoot(serversRoot, uiService, uiService, uiService, uiService, uiService, settingsManager, processRunner, new ShellLauncher(ShellLauncher.StartShellProcess), accentColorService);
#pragma warning restore CA2000
            mainWindow.InitializeViewModel(compositionRoot);
            rootTransferredToWindow = true;
            mainWindow.Activate();

            if (IsSmokeTest)
            {
                await mainWindow.WaitForLoadedAsync();
                Logger.Information("偵測到 --smoke-test 參數，走訪各頁後安全結束以供發布測試驗證");
                await mainWindow.RunSmokeChecksAsync();
                await mainWindow.DisposeAsync();
                Logger.Information("煙霧測試完成，正常結束");
                Environment.Exit(0);
                return;
            }

            compositionRoot.StartBackgroundWarmup();
            _ = Task.Run(AppLogging.PruneArchivedLogs);
        }
        catch (OperationCanceledException)
        {
            Logger.Information("應用程式啟動初始化流程已取消");
            await DisposeUninitializedAsync();
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "應用程式啟動初始化流程發生例外");
            await DisposeUninitializedAsync();

            ShowNativeErrorMessageBox("應用程式啟動失敗", ex);
            Environment.Exit(1);
        }

        async ValueTask DisposeUninitializedAsync()
        {
            if (!rootTransferredToWindow && compositionRoot is not null)
            {
                await compositionRoot.DisposeAsync();
            }

            if (mainWindow is not null)
            {
                await mainWindow.DisposeAsync();
            }

            if (!windowEventsBound)
            {
                uiService?.Dispose();
                accentColorService?.Dispose();
            }
        }
    }

    private static async Task<string?> TryResolveExistingServersRootAsync(SettingsManager settings)
    {
        string current = settings.GetServersRoot();
        if (IsSmokeTest && string.IsNullOrWhiteSpace(current))
        {
            string smokeServers = Path.Combine(RuntimePaths.GetUserDataDir(), "servers");
            await settings.SetServersRootAsync(smokeServers);
            return await Task.Run(() => settings.GetValidatedServersRootPath(create: true));
        }

        if (string.IsNullOrWhiteSpace(current))
        {
            return null;
        }

        try
        {
            string validated = await Task.Run(() => settings.GetValidatedServersRootPath(create: true));
            Logger.Information("已驗證既有伺服器存放目錄：{Path}", validated);
            return validated;
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "既有伺服器目錄設定無效，重新提示選取");
            return null;
        }
    }

    private static async Task<string?> PromptServersRootAsync(SettingsManager settings, WinUiService ui)
    {
        while (true)
        {
            string? selectedFolder = await ui.PickFolderAsync("請選擇存放所有 Minecraft 伺服器的主資料夾");

            if (!string.IsNullOrWhiteSpace(selectedFolder))
            {
                try
                {
                    await settings.SetServersRootAsync(selectedFolder);
                    string validated = await Task.Run(() => settings.GetValidatedServersRootPath(create: true));
                    Logger.Information("使用者成功設定伺服器存放目錄：{Path}", validated);
                    return validated;
                }
                catch (Exception ex)
                {
                    Logger.Error(ex, "寫入伺服器目錄設定失敗");
                    await ui.ShowErrorAsync($"無法寫入設定或建立資料夾：{ex.Message}", "設定失敗");
                }
            }
            else
            {
                bool exitApp = await ui.ConfirmAsync(
                    "未選擇資料夾，是否要結束程式？",
                    "結束程式",
                    UiMessageLevel.Question);

                if (exitApp)
                {
                    return null;
                }
            }
        }
    }
}
