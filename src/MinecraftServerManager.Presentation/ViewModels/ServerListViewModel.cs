using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Settings;
using MinecraftServerManager.Presentation.Collections;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>伺服器管理頁：伺服器清單、選取狀態、執行狀態偵測與目錄大小背景計算</summary>
public sealed partial class ServerListViewModel : ViewModelBase, IDisposable
{
    private const string StoppingStatusText = "停止中";
    private const string RunningStatusText = "執行中";
    private static readonly TimeSpan RelativeTimeRefreshInterval = TimeSpan.FromSeconds(60);

    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ServerListViewModel));

    private readonly INotificationService _notifications;
    private readonly IUiDispatcher _dispatcher;
    private readonly ISettingsManager _settingsManager;
    private readonly IServerManager _serverManager;
    private readonly IServerBackupService _backupService;
    private readonly IScheduledBackupService _scheduledBackup;
    private readonly IServerRuntimeHost _runtimeHost;
    private readonly ServerStopCoordinator _stopCoordinator;
    private readonly IServerIntegrityService _integrityService;
    private readonly IServerDirectorySizeService _directorySizeService;
    private readonly ILocalFileSystem _fileSystem;
    private readonly TimeProvider _timeProvider;
    private readonly IUiTimer _relativeTimeTimer;
    private bool _pageVisible;
    private bool _windowMinimized;
    private readonly Action<string> _navigateCallback;
    private readonly SerialCancellation _sizeCalculation = new();
    private readonly SerialCancellation _refresh = new();
    private readonly List<IRelayCommand> _dependentCommands = [];
    private long _statusProbeSequence;
    private int _disposed;

    public ServerListViewModel(
        ISettingsManager settingsManager,
        IServerManager serverManager,
        IServerBackupService backupService,
        IScheduledBackupService scheduledBackup,
        IServerRuntimeHost runtimeHost,
        ServerStopCoordinator stopCoordinator,
        IServerIntegrityService integrityService,
        IServerDirectorySizeService directorySizeService,
        ILocalFileSystem fileSystem,
        TimeProvider timeProvider,
        INotificationService notifications,
        IUiDispatcher dispatcher,
        Action<string> navigateCallback)
    {
        ArgumentNullException.ThrowIfNull(navigateCallback);
        ArgumentNullException.ThrowIfNull(settingsManager);
        ArgumentNullException.ThrowIfNull(serverManager);
        ArgumentNullException.ThrowIfNull(backupService);
        ArgumentNullException.ThrowIfNull(scheduledBackup);
        ArgumentNullException.ThrowIfNull(runtimeHost);
        ArgumentNullException.ThrowIfNull(stopCoordinator);
        ArgumentNullException.ThrowIfNull(integrityService);
        ArgumentNullException.ThrowIfNull(directorySizeService);
        ArgumentNullException.ThrowIfNull(fileSystem);
        ArgumentNullException.ThrowIfNull(timeProvider);
        ArgumentNullException.ThrowIfNull(notifications);
        ArgumentNullException.ThrowIfNull(dispatcher);

        _notifications = notifications;
        _dispatcher = dispatcher;
        _settingsManager = settingsManager;
        _serverManager = serverManager;
        _backupService = backupService;
        _scheduledBackup = scheduledBackup;
        _runtimeHost = runtimeHost;
        _stopCoordinator = stopCoordinator;
        _integrityService = integrityService;
        _directorySizeService = directorySizeService;
        _fileSystem = fileSystem;
        _timeProvider = timeProvider;
        _navigateCallback = navigateCallback;
        // 建構時僅取記憶體設定值，已驗證路徑由首次重新整理於背景執行緒解析
        DetectPath = _settingsManager.GetServersRoot();

        _runtimeHost.ServerStateChanged += OnServerStateChanged;
        _stopCoordinator.StoppingStateChanged += OnServerStateChanged;
        _scheduledBackup.ScheduleChanged += OnScheduleChanged;
        _relativeTimeTimer = _dispatcher.CreateUiTimer(RelativeTimeRefreshInterval, RefreshRelativeTimes);
    }

    [ObservableProperty]
    public partial string DetectPath { get; set; } = string.Empty;

    [ObservableProperty]
    public partial ServerRowItem? SelectedServer { get; set; }

    [ObservableProperty]
    public partial string SelectedServerMemory { get; set; } = "-";

    [ObservableProperty]
    public partial string SelectedServerBackupPath { get; set; } = "-";

    [ObservableProperty]
    public partial bool IsBusy { get; set; }

    [ObservableProperty]
    public partial string BusyStatusText { get; set; } = string.Empty;

    [ObservableProperty]
    public partial bool HasSelectedServer { get; set; }

    public BulkObservableCollection<ServerRowItem> Servers { get; } = [];

    public bool CanStartOrMonitorServer => HasSelectedServer && SelectedServer is not null && !SelectedServer.HasMissingFiles;

    public bool CanManagePlayers => HasSelectedServer && !IsSelectedServerActive;

    /// <summary>選取伺服器是否為目前執行中的伺服器</summary>
    public bool IsSelectedServerActive =>
        SelectedServer is not null &&
        (SelectedServer.IsRunning || SelectedServer.IsStopping || _runtimeHost.IsRunning(SelectedServer.Name));

    public void Dispose()
    {
        if (Interlocked.Exchange(ref _disposed, 1) != 0)
        {
            return;
        }

        _runtimeHost.ServerStateChanged -= OnServerStateChanged;
        _stopCoordinator.StoppingStateChanged -= OnServerStateChanged;
        _scheduledBackup.ScheduleChanged -= OnScheduleChanged;
        _relativeTimeTimer.Dispose();
        _sizeCalculation.Dispose();
        _refresh.Dispose();
    }

    /// <summary>管理頁顯示時才定時重算備份相對時間；顯示當下立即更新一次</summary>
    public void SetPageVisible(bool visible)
    {
        _pageVisible = visible;
        UpdateRelativeTimeTimer();
    }

    /// <summary>主視窗最小化時暫停重算；還原時立即更新一次</summary>
    public void SetWindowMinimized(bool minimized)
    {
        _windowMinimized = minimized;
        UpdateRelativeTimeTimer();
    }

    private void UpdateRelativeTimeTimer()
    {
        _relativeTimeTimer.StopTimer();
        if (!_pageVisible || _windowMinimized)
        {
            return;
        }

        RefreshRelativeTimes();
        _relativeTimeTimer.StartTimer();
    }

    private void RefreshRelativeTimes()
    {
        var now = _timeProvider.GetLocalNow();
        foreach (var row in Servers)
        {
            row.SetNextScheduledBackup(_scheduledBackup.GetNextScheduledBackupUtc(row.Name), now);
        }
    }

    /// <summary>排程時間變更只更新下次備份；僅於排程備份完成時重新讀取磁碟上的備份摘要</summary>
    private void OnScheduleChanged(string serverName, bool backupCompleted) =>
        _dispatcher.PostToUi(() =>
        {
            if (Volatile.Read(ref _disposed) != 0 || FindServer(serverName) is not { } row)
            {
                return;
            }

            row.SetNextScheduledBackup(_scheduledBackup.GetNextScheduledBackupUtc(serverName), _timeProvider.GetLocalNow());
            if (backupCompleted)
            {
                _ = RunSafeAsync(() => RefreshSingleBackupSummaryAsync(row), "更新伺服器備份摘要", Logger);
            }
        });

    private async Task RefreshSingleBackupSummaryAsync(ServerRowItem row)
    {
        var summary = await _backupService.GetBackupSummaryAsync(row.Name, row.BackupPath);
        row.SetBackupSummary(summary, _timeProvider.GetLocalNow(), _scheduledBackup.GetNextScheduledBackupUtc(row.Name));
    }

    /// <summary>於背景執行緒取得已驗證之伺服器存放根目錄，驗證失敗時改用設定值</summary>
    public Task<string> ResolveServersDirectoryAsync(CancellationToken cancellationToken = default) =>
        Task.Run(ResolveServersDirectory, cancellationToken);

    private string ResolveServersDirectory()
    {
        try
        {
            return _settingsManager.GetValidatedServersRootPath();
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "取得已驗證之伺服器根目錄失敗，改用設定值");
            return _settingsManager.GetServersRoot();
        }
    }

    partial void OnSelectedServerChanged(ServerRowItem? value) => UpdateSelectedServerDetails(value);

    /// <summary>重新計算選取伺服器之詳細資訊並通知相依命令</summary>
    public void UpdateSelectedServerDetails(ServerRowItem? value)
    {
        HasSelectedServer = value is not null;
        if (value is not null)
        {
            string backupInfo = !string.IsNullOrWhiteSpace(value.BackupPath)
                ? value.BackupPath
                : "未設定外部備份資料夾";

            string memoryDisplay = ServerStatusFormatter.FormatMemoryDisplay(value.MemoryMinMb, value.MemoryMaxMb);
            SelectedServerMemory = memoryDisplay;
            SelectedServerBackupPath = backupInfo;
        }
        else
        {
            SelectedServerMemory = "-";
            SelectedServerBackupPath = "-";
        }

        OnPropertyChanged(nameof(CanStartOrMonitorServer));
        OnPropertyChanged(nameof(CanManagePlayers));
        OnPropertyChanged(nameof(IsSelectedServerActive));
        foreach (IRelayCommand command in _dependentCommands)
        {
            command.NotifyCanExecuteChanged();
        }
    }

    /// <summary>登記選取狀態變更時須重新評估可否執行的命令</summary>
    public void RegisterDependentCommands(params IRelayCommand[] commands) => _dependentCommands.AddRange(commands);

    [RelayCommand]
    public void AddServer() => _navigateCallback(PageKeys.Create);

    /// <summary>自清單移除指定項目並清除選取</summary>
    public void RemoveServer(ServerRowItem row)
    {
        Servers.Remove(row);
        if (ReferenceEquals(SelectedServer, row))
        {
            SelectedServer = null;
        }
    }

    /// <summary>若有選取伺服器則執行指定非同步動作，並自動攔截例外通知使用者</summary>
    public async Task RunForSelectedServerAsync(
        Func<ServerRowItem, Task> action,
        string? failureTitle = null,
        ComponentLogger? logger = null)
    {
        ArgumentNullException.ThrowIfNull(action);
        if (SelectedServer is not { } selected)
        {
            return;
        }

        try
        {
            await action(selected);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            logger?.Error(ex, failureTitle ?? "執行伺服器操作失敗");
            _notifications.Notify($"{(failureTitle is null ? "操作失敗" : failureTitle)}：{ex.Message}", NotificationType.Error);
        }
    }

    /// <summary>更新已選取伺服器的設定檔，更新成功後自動重新整理並選取</summary>
    public async Task<bool> UpdateSelectedServerConfigAsync(
        Func<ServerConfig, ServerConfig> mutator,
        string? successMessage = null,
        string failureTitle = "更新伺服器設定失敗",
        ComponentLogger? logger = null)
    {
        ArgumentNullException.ThrowIfNull(mutator);
        if (SelectedServer is not { } selected)
        {
            return false;
        }

        try
        {
            if (await _notifications.GetServerOrWarnAsync(_serverManager, selected.Name) is not { } config)
            {
                return false;
            }

            var updated = mutator(config);
            var result = await _serverManager.UpdateServerAsync(updated);
            if (result.Success)
            {
                if (!string.IsNullOrWhiteSpace(successMessage))
                {
                    _notifications.Notify(successMessage, NotificationType.Success);
                }

                await RefreshAndSelectServerAsync(updated.Name.Value);
                return true;
            }

            logger?.Warning("{Title}：{Message}", failureTitle, result.Message);
            _notifications.Notify($"{failureTitle}：{result.Message}", NotificationType.Error);
            return false;
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            logger?.Error(ex, failureTitle);
            _notifications.Notify($"{failureTitle}：{ex.Message}", NotificationType.Error);
            return false;
        }
    }

    private ServerRowItem? FindServer(string name) =>
        Servers.FirstOrDefault(x => string.Equals(x.Name, name, StringComparison.OrdinalIgnoreCase));
}
