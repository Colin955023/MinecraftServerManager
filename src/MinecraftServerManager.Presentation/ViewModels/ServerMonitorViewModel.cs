using System.Diagnostics;
using System.Diagnostics.CodeAnalysis;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.Collections;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>伺服器即時監控視窗 ViewModel</summary>
public sealed partial class ServerMonitorViewModel : ViewModelBase, IDisposable
{
    public const double MinLogFontSize = 10;
    public const double MaxLogFontSize = 20;
    public const double DefaultLogFontSize = 12;

    private const int DisplayedLogsHighWatermark = 2200;
    private const int DisplayedLogsLowWatermark = 1800;
    private static readonly TimeSpan InactiveFlushInterval = TimeSpan.FromSeconds(1);
    private static readonly TimeSpan SearchDebounceInterval = TimeSpan.FromMilliseconds(200);
    private const int MaxCommandHistory = 100;
    private const int DefaultMaxPlayers = 20;

    private static readonly string[] LogLevelFiltersCache = ["全部", "資訊", "警告", "錯誤"];
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ServerMonitorViewModel));

    private readonly IDialogService _dialogs;
    private readonly INotificationService _notifications;
    private readonly IUiDispatcher _dispatcher;
    private readonly IServerRuntime _serverRuntime;
    private readonly IServerLogReader _logReader;
    private readonly IServerPropertiesStore _propertiesStore;
    private readonly ILocalFileSystem _fileSystem;
    private readonly IExternalLauncher _launcher;
    private readonly ServerStopCoordinator _stopCoordinator;
    private readonly Func<Task> _startRequestHandler;
    private readonly IUiTimer _flushTimer;
    private readonly IUiTimer _inactiveFlushTimer;
    private readonly IUiTimer _activeStatsTimer;
    private readonly IUiTimer _inactiveStatsTimer;
    private readonly IUiTimer _searchDebounceTimer;

    // 超過高水位即修剪至低水位，緩衝只需比高水位多一行即可觸發修剪；項目於背景執行緒解析完成
    private readonly LogLineBuffer<ConsoleLogEntry> _logBuffer = new(DisplayedLogsHighWatermark + 1);
    private readonly List<ConsoleLogEntry> _allLogs = [];
    private readonly List<ConsoleLogEntry> _flushBatch = [];
    private readonly List<ConsoleLogEntry> _filteredBatch = [];
    private readonly ConsoleCommandHistory _commandHistory = new(MaxCommandHistory);
    private readonly string _serverPath;
    private readonly string _serverName;
    private long? _startTimestamp;
    private bool _serverReadyNotified;
    private int _logSessionId;
    private int _maxPlayers = DefaultMaxPlayers;
    private volatile bool _disposed;
    private int _memoryProbePending;
    private int _flushTimerActive;
    private int _flushWakePending;

    // 篩選用的搜尋字串，每次重建篩選時 Trim 一次
    private string _logQuery = string.Empty;

    public ServerMonitorViewModel(
        IServerRuntime serverRuntime,
        IServerLogReader logReader,
        IServerPropertiesStore propertiesStore,
        string serverName,
        IDialogService dialogs,
        INotificationService notifications,
        IUiDispatcher dispatcher,
        string serverPath,
        string mcVersion,
        ServerStopCoordinator stopCoordinator,
        Func<Task> startRequestHandler,
        ILocalFileSystem fileSystem,
        IExternalLauncher launcher)
    {
        ArgumentNullException.ThrowIfNull(stopCoordinator);
        ArgumentNullException.ThrowIfNull(startRequestHandler);
        ArgumentNullException.ThrowIfNull(serverRuntime);
        ArgumentNullException.ThrowIfNull(logReader);
        ArgumentNullException.ThrowIfNull(propertiesStore);
        ArgumentNullException.ThrowIfNull(dialogs);
        ArgumentNullException.ThrowIfNull(notifications);
        ArgumentNullException.ThrowIfNull(dispatcher);
        ArgumentNullException.ThrowIfNull(fileSystem);
        ArgumentNullException.ThrowIfNull(launcher);
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);

        _stopCoordinator = stopCoordinator;
        _startRequestHandler = startRequestHandler;
        _dialogs = dialogs;
        _notifications = notifications;
        _dispatcher = dispatcher;
        _serverRuntime = serverRuntime;
        _logReader = logReader;
        _propertiesStore = propertiesStore;
        _fileSystem = fileSystem;
        _launcher = launcher;
        _serverName = serverName;
        _serverPath = serverPath;

        OnlinePlayers.CollectionChanged += (_, _) => OnPropertyChanged(nameof(HasNoOnlinePlayers));
        MinecraftVersionText = string.IsNullOrWhiteSpace(mcVersion) ? "未知" : mcVersion;
        WindowTitle = $"伺服器主控台監控 — {serverName}";
        IsServerRunning = serverRuntime.IsRunning;

        if (IsServerRunning)
        {
            // 由執行階段的啟動時間還原執行時間，重開監控視窗不歸零
            _startTimestamp = serverRuntime.StartedTimestamp ?? Stopwatch.GetTimestamp();
            _serverReadyNotified = _serverRuntime.IsReady;
        }
        else
        {
            // 執行中的 latest.log 會被即時輸出取代，僅於停止狀態載入歷史
            _ = RunSafeAsync(LoadLatestLogHistoryAsync, "載入歷史 latest.log", Logger);
        }

        if (!string.IsNullOrWhiteSpace(_serverPath))
        {
            _ = RunSafeAsync(CheckLatestCrashReportAsync, "偵測最新崩潰報告", Logger);
        }

        _serverRuntime.OutputLineReceived += OnOutputLineReceived;
        _serverRuntime.ServerStarted += OnServerStarted;
        _serverRuntime.ServerExited += OnServerExited;
        _serverRuntime.ServerReady += OnServerReady;

        _flushTimer = _dispatcher.CreateUiTimer(TimeSpan.FromMilliseconds(100), OnFlushTimerTick);
        _activeStatsTimer = _dispatcher.CreateUiTimer(TimeSpan.FromSeconds(1), OnStatsTimerTick);
        _inactiveStatsTimer = _dispatcher.CreateUiTimer(TimeSpan.FromSeconds(5), OnStatsTimerTick);
        _inactiveFlushTimer = _dispatcher.CreateUiTimer(InactiveFlushInterval, OnFlushTimerTick);
        _searchDebounceTimer = _dispatcher.CreateUiTimer(SearchDebounceInterval, OnSearchDebounceTick);
        if (IsServerRunning)
        {
            StartTimers();
        }
    }

    public string WindowTitle { get; }

    [ObservableProperty]
    public partial string CommandText { get; set; } = string.Empty;

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(CanStartServer))]
    [NotifyCanExecuteChangedFor(
        nameof(StartServerCommand),
        nameof(StopServerCommand),
        nameof(SendCommandCommand),
        nameof(ForceKillCommand),
        nameof(ExecuteQuickCommandCommand),
        nameof(OpSelectedPlayerCommand),
        nameof(DeopSelectedPlayerCommand),
        nameof(KickSelectedPlayerCommand),
        nameof(BanSelectedPlayerCommand))]
    public partial bool IsServerRunning { get; set; }

    public bool CanStartServer => !IsServerRunning;

    [ObservableProperty]
    public partial string OnlinePlayersText { get; set; } = "0 / 20";

    [ObservableProperty]
    public partial string MemoryUsageText { get; set; } = "-";

    public string MinecraftVersionText { get; } = "-";

    [ObservableProperty]
    public partial string UptimeText { get; set; } = "00:00:00";

    [ObservableProperty]
    public partial bool IsAutoScrollEnabled { get; set; } = true;

    [ObservableProperty]
    [NotifyCanExecuteChangedFor(nameof(ZoomInLogsCommand), nameof(ZoomOutLogsCommand))]
    public partial double LogFontSize { get; set; } = DefaultLogFontSize;

    [ObservableProperty]
    public partial string LogSearchText { get; set; } = string.Empty;

    [ObservableProperty]
    public partial string SelectedLogLevelFilter { get; set; } = "全部";

    [SuppressMessage("Performance", "CA1822:Mark members as static", Justification = "x:Bind 靜態路徑在 SelectedLogLevelFilter 之後才更新，ItemsSource 為空時 SelectedItem 會被回寫為 null")]
    public string[] LogLevelFilters => LogLevelFiltersCache;

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(HasCrashReport))]
    [NotifyCanExecuteChangedFor(nameof(OpenCrashReportCommand))]
    public partial string? LatestCrashReportPath { get; private set; }

    public bool HasCrashReport => !string.IsNullOrWhiteSpace(LatestCrashReportPath);

    [ObservableProperty]
    [NotifyCanExecuteChangedFor(
        nameof(CopySelectedPlayerNameCommand),
        nameof(OpSelectedPlayerCommand),
        nameof(DeopSelectedPlayerCommand),
        nameof(KickSelectedPlayerCommand),
        nameof(BanSelectedPlayerCommand))]
    public partial string? SelectedPlayer { get; set; }

    /// <summary>監控視窗是否處於前景使用狀態（用於背景降頻輪詢）</summary>
    public bool IsWindowActive { get; private set; } = true;

    // 視窗最小化時統計完全暫停（不只降頻），還原時立即更新一次
    private bool _isWindowMinimized;

    public BulkObservableCollection<ConsoleLogEntry> Logs { get; } = [];

    public BulkObservableCollection<string> OnlinePlayers { get; } = [];

    public bool HasNoOnlinePlayers => OnlinePlayers.Count == 0;

    partial void OnLogFontSizeChanged(double value)
    {
        double clamped = Math.Clamp(value, MinLogFontSize, MaxLogFontSize);
        if (clamped != value)
        {
            LogFontSize = clamped;
        }
    }

    /// <summary>搜尋輸入防彈跳：停止輸入 200 ms 後才重建篩選</summary>
    partial void OnLogSearchTextChanged(string value)
    {
        if (_disposed)
        {
            return;
        }

        _searchDebounceTimer.StopTimer();
        _searchDebounceTimer.StartTimer();
    }

    private void OnSearchDebounceTick()
    {
        _searchDebounceTimer.StopTimer();
        if (!_disposed)
        {
            RebuildFilteredLogs();
        }
    }

    partial void OnSelectedLogLevelFilterChanged(string value)
    {
        if (value is null)
        {
            SelectedLogLevelFilter = "全部";
            return;
        }

        RebuildFilteredLogs();
    }

    /// <summary>啟動畫面更新計時器；日誌計時器採隨需啟動（有待排出資料時才開啟），已處置後不再啟動</summary>
    private void StartTimers()
    {
        if (_disposed)
        {
            return;
        }

        if (_isWindowMinimized)
        {
            StopStatsTimers();
        }
        else if (IsWindowActive)
        {
            _inactiveStatsTimer.StopTimer();
            _activeStatsTimer.StartTimer();
        }
        else
        {
            _activeStatsTimer.StopTimer();
            _inactiveStatsTimer.StartTimer();
        }

        if (_logBuffer.Count > 0 || Volatile.Read(ref _flushTimerActive) != 0)
        {
            StartActiveFlushTimer();
        }
    }

    private void StartActiveFlushTimer()
    {
        if (_disposed)
        {
            return;
        }

        Volatile.Write(ref _flushTimerActive, 1);
        if (IsWindowActive)
        {
            _inactiveFlushTimer.StopTimer();
            _flushTimer.StartTimer();
        }
        else
        {
            _flushTimer.StopTimer();
            _inactiveFlushTimer.StartTimer();
        }
    }

    private void StopFlushTimers()
    {
        Volatile.Write(ref _flushTimerActive, 0);
        _flushTimer.StopTimer();
        _inactiveFlushTimer.StopTimer();
    }

    private void EnsureFlushTimerRunning()
    {
        if (_disposed || Volatile.Read(ref _flushTimerActive) != 0)
        {
            return;
        }

        if (Interlocked.Exchange(ref _flushWakePending, 1) != 0)
        {
            return;
        }

        RunOnUiIfAlive(() =>
        {
            Volatile.Write(ref _flushWakePending, 0);
            if (IsServerRunning && _logBuffer.Count > 0)
            {
                StartActiveFlushTimer();
            }
            else if (!IsServerRunning && _logBuffer.Count > 0)
            {
                OnFlushTimerTick();
            }
        });
    }

    private void StopStatsTimers()
    {
        _activeStatsTimer.StopTimer();
        _inactiveStatsTimer.StopTimer();
    }

    /// <summary>依視窗是否處於前景切換頻率：統計前景 1 秒、背景 5 秒；日誌排出前景 100 ms、背景 1 秒</summary>
    public void SetWindowActive(bool isActive)
    {
        if (_disposed || IsWindowActive == isActive)
        {
            return;
        }

        IsWindowActive = isActive;
        if (!IsServerRunning)
        {
            return;
        }

        StartTimers();
        if (isActive)
        {
            OnFlushTimerTick();
            OnStatsTimerTick();
        }
    }

    /// <summary>視窗最小化時暫停統計計時器；還原時重新啟動並立即更新一次</summary>
    public void SetWindowMinimized(bool isMinimized)
    {
        if (_disposed || _isWindowMinimized == isMinimized)
        {
            return;
        }

        _isWindowMinimized = isMinimized;
        if (!IsServerRunning)
        {
            return;
        }

        StartTimers();
        if (!isMinimized)
        {
            OnStatsTimerTick();
        }
    }

    /// <summary>格式化執行時間；小時數不以 24 取餘</summary>
    public static string FormatUptime(TimeSpan elapsed) =>
        $"{(int)elapsed.TotalHours:D2}:{elapsed.Minutes:D2}:{elapsed.Seconds:D2}";

    private void OnStatsTimerTick()
    {
        if (_disposed)
        {
            return;
        }

        IsServerRunning = _serverRuntime.IsRunning;
        if (IsServerRunning)
        {
            _startTimestamp ??= _serverRuntime.StartedTimestamp ?? Stopwatch.GetTimestamp();
            UptimeText = FormatUptime(Stopwatch.GetElapsedTime(_startTimestamp.Value));

            RefreshMemoryUsage();
        }
        else
        {
            MemoryUsageText = "-";
        }
    }

    /// <summary>於背景取得工作集（列舉系統行程資訊），完成後回 UI 更新；前一次未完成時略過</summary>
    private void RefreshMemoryUsage()
    {
        if (Interlocked.Exchange(ref _memoryProbePending, 1) == 1)
        {
            return;
        }

        _ = RunSafeAsync(async () =>
        {
            try
            {
                long? workingSet = await Task.Run(_serverRuntime.GetWorkingSet64).ConfigureAwait(false);
                RunOnUiIfAlive(() =>
                {
                    if (IsServerRunning)
                    {
                        MemoryUsageText = workingSet.HasValue ? UnitFormatter.FormatBytes(workingSet.Value) : "-";
                    }
                });
            }
            finally
            {
                Volatile.Write(ref _memoryProbePending, 0);
            }
        }, "取得伺服器記憶體用量", Logger);
    }

    [RelayCommand]
    public void RefreshState()
    {
        if (_disposed)
        {
            return;
        }

        IsServerRunning = _serverRuntime.IsRunning;
        if (IsServerRunning)
        {
            StartTimers();
        }
        Logger.Information("手動重新整理監控視窗狀態");
    }

    [RelayCommand(CanExecute = nameof(CanStartServer))]
    public async Task StartServerAsync()
    {
        if (_serverRuntime.IsRunning)
        {
            AddLogLine(">>> 伺服器已在執行中");
            return;
        }

        Logger.Information("主控台請求啟動伺服器");
        _serverReadyNotified = false;
        AddLogLine(">>> 正在啟動伺服器...");
        await _startRequestHandler();
        RefreshState();
    }

    [RelayCommand(CanExecute = nameof(IsServerRunning))]
    public async Task StopServerAsync()
    {
        if (!_serverRuntime.IsRunning)
        {
            return;
        }

        Logger.Information("主控台請求平順停止伺服器");
        AddLogLine(">>> 傳送 stop 指令停止伺服器...");
        await _stopCoordinator.StopAsync(_serverName);
    }

    [RelayCommand(CanExecute = nameof(IsServerRunning))]
    public async Task ForceKillAsync()
    {
        if (!_serverRuntime.IsRunning)
        {
            return;
        }

        Logger.Information("主控台請求強制終止伺服器");
        AddLogLine(">>> 強制終止伺服器行程...");
        await _serverRuntime.StopAsync(TimeSpan.Zero);
    }

    /// <summary>派送至 UI 執行緒；執行時已處置則略過</summary>
    private void RunOnUiIfAlive(Action action) => _dispatcher.RunOnUi(() =>
    {
        if (!_disposed)
        {
            action();
        }
    });

    private void OnServerStarted(int pid)
    {
        _ = pid;
        RunOnUiIfAlive(() =>
        {
            ClearLogs();
            LatestCrashReportPath = null;
            IsServerRunning = true;
            _startTimestamp = _serverRuntime.StartedTimestamp ?? Stopwatch.GetTimestamp();
            _serverReadyNotified = false;
            StartTimers();
            AddLogLine("[系統] 伺服器行程已啟動...");
            Logger.Information("主控台已接收伺服器啟動事件");
        });
    }

    private void OnServerReady()
    {
        RunOnUiIfAlive(() =>
        {
            if (IsServerRunning)
            {
                AddLogLine("[系統] 伺服器已就緒，完成載入！");
                Logger.Information("主控台已接收伺服器就緒事件");

                if (!_serverReadyNotified)
                {
                    _serverReadyNotified = true;
                    _ = RunSafeAsync(ShowServerReadyNotificationAsync, "伺服器就緒通知", Logger);
                }
            }
        });
    }

    private async Task ShowServerReadyNotificationAsync()
    {
        try
        {
            (string serverIp, string serverPort) = await ServerPropertiesAddressHelper.ReadAddressAsync(_propertiesStore, _serverName);

            string msg = !string.IsNullOrWhiteSpace(serverIp)
                ? $"伺服器 {_serverName} 啟動完成！\n已在 {serverIp}:{serverPort} 開啟服務"
                : $"伺服器 {_serverName} 啟動完成！\n已在連接埠 {serverPort} 開啟服務";

            _notifications.Notify(msg, $"伺服器啟動成功 — {_serverName}", NotificationType.Success);
        }
        catch (OperationCanceledException)
        {
            Logger.Information("顯示伺服器就緒通知已取消");
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "顯示伺服器就緒通知失敗");
        }
    }

    private void OnServerExited(int exitCode)
    {
        RunOnUiIfAlive(() =>
        {
            IsServerRunning = false;
            SelectedPlayer = null;
            OnlinePlayers.Clear();
            UpdateOnlinePlayersText();
            MemoryUsageText = "-";
            UptimeText = "00:00:00";
            _startTimestamp = null;
            AddLogLine($"[系統] 伺服器行程已結束，結束代碼：{exitCode}");
            OnFlushTimerTick();
            StopFlushTimers();
            StopStatsTimers();
            if (exitCode != 0 && !string.IsNullOrWhiteSpace(_serverPath))
            {
                _ = RunSafeAsync(CheckLatestCrashReportAsync, "偵測最新崩潰報告", Logger);
            }

            Logger.Information("伺服器監控已捕捉伺服器結束事件，結束代碼：{ExitCode}", exitCode);
        });
    }

    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;
        _flushTimer.Dispose();
        _inactiveFlushTimer.Dispose();
        _activeStatsTimer.Dispose();
        _inactiveStatsTimer.Dispose();
        _searchDebounceTimer.Dispose();
        _serverRuntime.OutputLineReceived -= OnOutputLineReceived;
        _serverRuntime.ServerStarted -= OnServerStarted;
        _serverRuntime.ServerExited -= OnServerExited;
        _serverRuntime.ServerReady -= OnServerReady;

        // 繫結中的 Logs／OnlinePlayers 隨 ViewModel 釋放；僅清除未繫結的大型緩衝，避免關閉中視窗收到集合變更
        _logBuffer.Clear();
        _allLogs.Clear();
    }
}
