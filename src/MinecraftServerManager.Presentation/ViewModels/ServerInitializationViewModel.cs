using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Servers;
using MinecraftServerManager.Presentation.Collections;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>伺服器初始化視窗用途</summary>
public enum InitializationPurpose
{
    InitialSetup,
    UpgradeVerification,
}

/// <summary>初始化倒數計時顯示狀態</summary>
public enum InitializationCountdownState
{
    None,
    Success,
    Warning,
}

/// <summary>伺服器初次啟動初始化視窗 ViewModel</summary>
public sealed partial class ServerInitializationViewModel : DialogViewModelBase
{
    /// <summary>主控台行數上限</summary>
    public const int MaxConsoleLines = 5000;

    /// <summary>主控台修剪後保留行數</summary>
    public const int TrimmedConsoleLines = 4000;

    private const int MaxPendingLines = 5000;
    private const int MaxLinesPerFlush = 500;

    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ServerInitializationViewModel));

    private readonly IUiDispatcher _dispatcher;
    private readonly IServerRuntime _serverRuntime;
    private readonly ServerInitializationWorkflow _workflow;
    private readonly ServerConfig _config;
    private readonly string _javaExecutablePath;
    private readonly InitializationPurpose _purpose;
    private readonly LogLineBuffer<string> _pendingLines = new(MaxPendingLines);
    private readonly List<string> _flushBatch = [];

    // AppendLog 重用的單元素陣列（僅 UI 執行緒使用；AppendAndTrim 會複製內容）
    private readonly string[] _singleLine = new string[1];
    private IUiTimer? _flushTimer;
    private IUiTimer? _countdownTimer;
    private bool _isClosingExpected;
    private bool _isStopping;
    private bool _subscribed;

    public ServerInitializationViewModel(
        IServerRuntime serverRuntime,
        ServerInitializationWorkflow workflow,
        ServerConfig config,
        string javaExecutablePath,
        IUiDispatcher dispatcher,
        InitializationPurpose purpose = InitializationPurpose.InitialSetup)
    {
        ArgumentNullException.ThrowIfNull(serverRuntime);
        ArgumentNullException.ThrowIfNull(workflow);
        ArgumentNullException.ThrowIfNull(config);
        ArgumentException.ThrowIfNullOrWhiteSpace(javaExecutablePath);
        ArgumentNullException.ThrowIfNull(dispatcher);

        _dispatcher = dispatcher;
        _serverRuntime = serverRuntime;
        _config = config;
        _javaExecutablePath = javaExecutablePath;
        _workflow = workflow;
        _purpose = purpose;
        TitleText = purpose == InitializationPurpose.UpgradeVerification
            ? $"正在驗證升級後伺服器「{config.Name.Value}」"
            : $"正在初始化伺服器「{config.Name.Value}」";
        StatusText = purpose == InitializationPurpose.UpgradeVerification
            ? "狀態：正在準備啟動伺服器驗證新版核心能否正常運作..."
            : "狀態：正在準備啟動伺服器執行初次世界生成與設定...";
    }

    public string TitleText { get; }

    [ObservableProperty]
    public partial string StatusText { get; set; }

    [ObservableProperty]
    public partial bool IsProgressVisible { get; set; } = true;

    [ObservableProperty]
    public partial string CountdownText { get; set; } = string.Empty;

    [ObservableProperty]
    public partial InitializationCountdownState CountdownState { get; set; }

    [ObservableProperty]
    public partial int CountdownSeconds { get; set; }

    [ObservableProperty]
    public partial string CompleteButtonText { get; set; } = "完成初始化";

    [ObservableProperty]
    public partial bool IsCompleteEnabled { get; set; }

    [ObservableProperty]
    [NotifyCanExecuteChangedFor(nameof(CancelCommand))]
    public partial bool CanCancel { get; set; } = true;

    /// <summary>主控台輸出行（虛擬化清單來源）</summary>
    public BulkObservableCollection<string> ConsoleLines { get; } = [];

    public bool IsSuccess { get; private set; }

    /// <summary>訂閱伺服器輸出並啟動初始化流程（視窗載入後呼叫）</summary>
    public async Task StartAsync()
    {
        try
        {
            _serverRuntime.OutputLineReceived += OnOutputLineReceived;
            _serverRuntime.ServerReady += OnServerReady;
            _serverRuntime.ServerExited += OnServerExited;
            _subscribed = true;

            _flushTimer = _dispatcher.CreateUiTimer(TimeSpan.FromMilliseconds(150), FlushPendingLines);
            _flushTimer.StartTimer();

            AppendLog($"[系統] 準備啟動伺服器「{_config.Name.Value}」執行初次世界與設定初始化...");

            string executableName = await _workflow.ResolveExecutableNameAsync(_config.Path, _config.LoaderType).WaitAsync(LifetimeToken);
            if (IsDisposed || LifetimeToken.IsCancellationRequested)
            {
                return;
            }

            AppendLog(executableName.EndsWith(ServerDefaults.BatchScriptExtension, StringComparison.OrdinalIgnoreCase)
                ? $"[系統] 偵測到啟動腳本 {executableName}，即將執行..."
                : $"[系統] 啟動伺服器核心 {executableName}...");

            await _workflow.StartAsync(_javaExecutablePath, _config, executableName).WaitAsync(LifetimeToken);
            if (IsDisposed || LifetimeToken.IsCancellationRequested)
            {
                return;
            }
        }
        catch (OperationCanceledException)
        {
            Logger.Information("伺服器初次啟動初始化操作已由使用者取消。");
            StatusText = "狀態：初始化操作已取消";
            EnableClose();
            IsSuccess = false;
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "初次啟動伺服器失敗");
            AppendLog($"[錯誤] 伺服器啟動失敗：{ex.Message}");
            StatusText = "狀態：啟動伺服器時發生例外錯誤，請檢查輸出";
            EnableClose();
            IsSuccess = false;
            ShowFailureNotice();
        }
    }

    [RelayCommand(CanExecute = nameof(CanCancel))]
    public void Cancel()
    {
        IsSuccess = false;
        if (_serverRuntime.IsRunning)
        {
            if (!_isStopping)
            {
                CanCancel = false;
                StatusText = "狀態：正在停止伺服器...";
                StopTimersAndUnsubscribe();
                _ = RunSafeAsync(StopThenCloseAsync, "停止初始化伺服器", Logger);
            }

            return;
        }

        Close(false);
    }

    /// <summary>使用者確認完成初始化</summary>
    [RelayCommand]
    public void Complete()
    {
        IsSuccess = true;
        Close(IsSuccess);
    }

    /// <summary>視窗關閉前呼叫；伺服器仍在執行時回傳 true 攔截關閉，停止後再關閉</summary>
    public bool HandleClosing()
    {
        StopTimersAndUnsubscribe();
        if (!_serverRuntime.IsRunning || _isClosingExpected)
        {
            return false;
        }

        if (!_isStopping)
        {
            CanCancel = false;
            StatusText = "狀態：正在停止伺服器...";
            _ = RunSafeAsync(StopThenCloseAsync, "停止初始化伺服器", Logger);
        }

        return true;
    }

    private async Task StopThenCloseAsync()
    {
        _isStopping = true;
        try
        {
            await _workflow.StopAsync(TimeSpan.FromSeconds(5));
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "關閉視窗時停止伺服器發生例外");
        }
        finally
        {
            _isStopping = false;
        }

        _isClosingExpected = true;
        Close(IsSuccess);
    }

    private void OnOutputLineReceived(string line)
    {
        if (IsDisposed)
        {
            return;
        }

        _pendingLines.Post(line);
    }

    private void OnServerReady() => _dispatcher.PostToUi(() =>
    {
        if (IsDisposed)
        {
            return;
        }

        FlushPendingLines();
        StatusText = "狀態：伺服器已就緒！正在平順關閉以完成初始化...";
        AppendLog($"[系統] 伺服器準備完畢，{ReadyDetail(_config.LoaderType)}，正在傳送 stop 指令正常關閉...");
    });

    /// <summary>就緒說明：Vanilla 沒有模組或外掛</summary>
    private static string ReadyDetail(LoaderKind loader) =>
        !LoaderDescriptor.For(loader).SupportsModsOrPlugins ? "伺服器初始化完成" : $"所有{LoaderKinds.ContentTerm(loader)}載入完成";

    private void OnServerExited(int exitCode) => _dispatcher.PostToUi(() => HandleServerExited(exitCode));

    /// <summary>依是否已偵測到就緒訊號更新結束狀態並啟動倒數（釋放後忽略）</summary>
    public void HandleServerExited(int exitCode)
    {
        if (IsDisposed)
        {
            return;
        }

        FlushPendingLines();
        IsProgressVisible = false;
        EnableClose();
        if (_workflow.ReadyDetected && exitCode == 0)
        {
            IsSuccess = true;
            bool isUpgrade = _purpose == InitializationPurpose.UpgradeVerification;
            StatusText = isUpgrade ? "狀態：升級後伺服器啟動驗證完成！" : "狀態：伺服器初次啟動初始化完成！";
            AppendLog(isUpgrade
                ? $"[系統] 伺服器行程已安全結束（結束代碼：{exitCode}），升級啟動驗證通過！"
                : $"[系統] 伺服器行程已安全結束（結束代碼：{exitCode}），初次初始化完成！");
            CompleteButtonText = isUpgrade ? "完成驗證" : "完成初始化";
            StartSuccessCountdown(2);
        }
        else
        {
            IsSuccess = false;
            StatusText = _workflow.ReadyDetected
                ? $"狀態：伺服器就緒後異常結束（代碼：{exitCode}）"
                : $"狀態：伺服器未完成初始化即結束（代碼：{exitCode}）";
            AppendLog(_workflow.ReadyDetected
                ? $"[警告] 伺服器已就緒但關閉時發生異常結束（結束代碼：{exitCode}）。"
                : $"[警告] 伺服器行程已結束（結束代碼：{exitCode}），未收到就緒標記。");
            ShowFailureNotice();
        }
    }

    private void EnableClose()
    {
        IsCompleteEnabled = true;
        CompleteButtonText = "關閉";
    }

    private void StartSuccessCountdown(int seconds)
    {
        _countdownTimer?.Dispose();
        CountdownSeconds = seconds;
        CountdownState = InitializationCountdownState.Success;
        UpdateCountdownText();

        _countdownTimer = _dispatcher.CreateUiTimer(TimeSpan.FromSeconds(1), OnCountdownTick);
        _countdownTimer.StartTimer();
    }

    /// <summary>失敗時不自動關閉，保留日誌讓使用者檢視</summary>
    private void ShowFailureNotice()
    {
        _countdownTimer?.Dispose();
        _countdownTimer = null;
        CountdownSeconds = 0;
        CountdownState = InitializationCountdownState.Warning;
        CountdownText = "初始化未完成，請檢視日誌後關閉";
    }

    private void OnCountdownTick()
    {
        if (IsDisposed)
        {
            return;
        }

        CountdownSeconds--;
        UpdateCountdownText();
        if (CountdownSeconds <= 0)
        {
            _countdownTimer?.StopTimer();
            _isClosingExpected = true;
            Close(IsSuccess);
        }
    }

    private void UpdateCountdownText() =>
        CountdownText = _purpose == InitializationPurpose.UpgradeVerification
            ? $"啟動驗證通過！倒數 {CountdownSeconds} 秒後自動完成升級..."
            : $"初始化完成！倒數 {CountdownSeconds} 秒後自動進入管理頁面...";

    private void AppendLog(string line)
    {
        _singleLine[0] = line;
        ConsoleLines.AppendAndTrim(_singleLine, MaxConsoleLines, TrimmedConsoleLines);
        _singleLine[0] = null!;
    }

    /// <summary>排出待處理輸出（每次最多 500 行）並依關鍵字更新狀態文字（釋放後忽略）</summary>
    public void FlushPendingLines()
    {
        if (IsDisposed)
        {
            return;
        }

        _flushBatch.Clear();
        if (_pendingLines.DrainTo(_flushBatch, MaxLinesPerFlush) == 0)
        {
            return;
        }

        string? statusText = null;
        foreach (string line in _flushBatch)
        {
            statusText = DetectStatus(line) ?? statusText;
        }

        ConsoleLines.AppendAndTrim(_flushBatch, MaxConsoleLines, TrimmedConsoleLines);
        _flushBatch.Clear();
        if (statusText is not null)
        {
            StatusText = statusText;
        }
    }

    /// <summary>依伺服器輸出關鍵字推斷目前初始化階段，無對應時回傳 null</summary>
    public static string? DetectStatus(string line)
    {
        ArgumentNullException.ThrowIfNull(line);
        if (line.Contains("Loading dimension", StringComparison.OrdinalIgnoreCase) ||
            line.Contains("Preparing spawn area", StringComparison.OrdinalIgnoreCase))
        {
            return "狀態：準備世界與生成區域中...";
        }

        return line.Contains("Preparing level", StringComparison.OrdinalIgnoreCase)
            ? "狀態：載入世界中..."
            : null;
    }

    private void StopTimersAndUnsubscribe()
    {
        _countdownTimer?.StopTimer();
        _flushTimer?.StopTimer();
        if (_subscribed)
        {
            _serverRuntime.OutputLineReceived -= OnOutputLineReceived;
            _serverRuntime.ServerReady -= OnServerReady;
            _serverRuntime.ServerExited -= OnServerExited;
            _subscribed = false;
        }
    }

    protected override void OnDispose()
    {
        StopTimersAndUnsubscribe();
        _countdownTimer?.Dispose();
        _flushTimer?.Dispose();
        _workflow.Dispose();
    }
}
