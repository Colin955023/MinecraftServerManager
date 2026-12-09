using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Settings;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>關於與偏好設定整合頁面 ViewModel；設定變更以防抖批次寫檔，處置時寫入未儲存變更</summary>
public sealed partial class AboutPreferencesViewModel : PageViewModel
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(AboutPreferencesViewModel));
    private static readonly TimeSpan SaveDebounce = TimeSpan.FromMilliseconds(500);
    private static readonly string[] ThemeModeNames = ["依照系統設定", "淺色", "深色"];

    private readonly IDialogService _dialogs;
    private readonly INotificationService _notifications;
    private readonly IProgressService _progress;
    private readonly IUiDispatcher _dispatcher;
    private readonly ISettingsManager _settingsManager;
    private readonly ServerStopCoordinator _stopCoordinator;
    private readonly UiDebouncer _saveDebouncer;
    private readonly IUpdateCheckerService _updateChecker;
    private readonly IAppUpdateService _appUpdateService;
    private readonly IExternalLauncher _launcher;
    private readonly IAccentColorService _accentColorService;
    private readonly Action<string> _onThemeModeChanged;
    private readonly Action _onResetWindowSizeRequested;
    private readonly SemaphoreSlim _saveGate = new(1, 1);
    private bool _suppressSave;
    private bool _savePending;
    private int _updateInProgress;

    public AboutPreferencesViewModel(
        IDialogService dialogs,
        INotificationService notifications,
        IProgressService progress,
        IUiDispatcher dispatcher,
        ISettingsManager settingsManager,
        ServerStopCoordinator stopCoordinator,
        IUpdateCheckerService updateChecker,
        Action<string> onThemeModeChanged,
        Action onResetWindowSizeRequested,
        IExternalLauncher launcher,
        IAppUpdateService appUpdateService,
        IAccentColorService accentColorService)
        : base("關於與設定", PageKeys.AboutPreferences)
    {
        ArgumentNullException.ThrowIfNull(dialogs);
        ArgumentNullException.ThrowIfNull(notifications);
        ArgumentNullException.ThrowIfNull(progress);
        ArgumentNullException.ThrowIfNull(dispatcher);
        ArgumentNullException.ThrowIfNull(settingsManager);
        ArgumentNullException.ThrowIfNull(stopCoordinator);
        ArgumentNullException.ThrowIfNull(updateChecker);
        ArgumentNullException.ThrowIfNull(onThemeModeChanged);
        ArgumentNullException.ThrowIfNull(onResetWindowSizeRequested);
        ArgumentNullException.ThrowIfNull(launcher);
        ArgumentNullException.ThrowIfNull(appUpdateService);
        ArgumentNullException.ThrowIfNull(accentColorService);

        _dialogs = dialogs;
        _notifications = notifications;
        _progress = progress;
        _dispatcher = dispatcher;
        _settingsManager = settingsManager;
        _stopCoordinator = stopCoordinator;
        _updateChecker = updateChecker;
        _appUpdateService = appUpdateService;
        _onThemeModeChanged = onThemeModeChanged;
        _onResetWindowSizeRequested = onResetWindowSizeRequested;
        _launcher = launcher;
        _accentColorService = accentColorService;
        _saveDebouncer = new(_dispatcher, SaveDebounce, () => _ = RunSafeAsync(FlushPendingSaveAsync, "儲存偏好設定", Logger));

        _suppressSave = true;
        IsAutoUpdateEnabled = _settingsManager.IsAutoUpdateEnabled();
        IsAutoBackupBeforeStartEnabled = _settingsManager.IsAutoBackupBeforeStartEnabled();
        IsSoundEffectsEnabled = _settingsManager.IsSoundEffectsEnabled();
        BackupRetentionCount = _settingsManager.GetBackupRetentionCount();
        SelectedThemeModeIndex = _settingsManager.GetThemeMode() switch
        {
            "light" => 1,
            "dark" => 2,
            _ => 0,
        };

        string? savedAccent = _settingsManager.GetCustomAccentColor();
        if (!string.IsNullOrWhiteSpace(savedAccent) && AccentColorMath.ParseColor(savedAccent) is Windows.UI.Color parsed)
        {
            // 強調色已於啟動時套用，此處只同步顯示狀態
            ApplyAccentState(savedAccent, parsed);
        }
        else
        {
            ApplyAccentState(null, _accentColorService.GetSystemAccentColor());
        }

        _suppressSave = false;
        _accentColorService.AccentColorChanged += OnAccentColorChanged;
    }

    public static string AppVersion => AppInfo.Version;

    public static string AppDescription => AppInfo.AppName;

    public static string AppAuthor => AppInfo.Author;

    public static string AppTargetFramework => AppInfo.TargetFramework;

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(IsManualCheckVisible))]
    public partial bool IsAutoUpdateEnabled { get; set; } = true;

    public bool IsManualCheckVisible => !IsAutoUpdateEnabled;

    [ObservableProperty]
    public partial bool IsAutoBackupBeforeStartEnabled { get; set; }

    /// <summary>對話框與通知是否播放提示音效</summary>
    [ObservableProperty]
    public partial bool IsSoundEffectsEnabled { get; set; } = true;

    [ObservableProperty]
    public partial double BackupRetentionCount { get; set; } = ServerDefaults.DefaultBackupRetentionCount;

    [ObservableProperty]
    public partial int SelectedThemeModeIndex { get; set; }

    [ObservableProperty]
    public partial string ScreenResolutionInfo { get; set; } = string.Empty;

    [ObservableProperty]
    public partial string CurrentWindowSizeInfo { get; set; } = string.Empty;

    [ObservableProperty]
    public partial string? CustomAccentColor { get; set; }

    [ObservableProperty]
    public partial string AccentColorSummaryText { get; set; } = "使用 Windows 系統強調色（預設）";

    [ObservableProperty]
    public partial Windows.UI.Color CurrentAccentColor { get; set; }

    [ObservableProperty]
    [NotifyCanExecuteChangedFor(nameof(ResetAccentColorCommand))]
    public partial bool IsCustomAccentColor { get; set; }

    public string[] ThemeModes { get; } = ThemeModeNames;

    private string SelectedThemeMode => SelectedThemeModeIndex switch
    {
        1 => "light",
        2 => "dark",
        _ => "system",
    };

    /// <summary>依主視窗即時尺寸更新「目前螢幕解析度」與「目前主視窗大小」顯示文字</summary>
    public void UpdateWindowMetrics(WindowMetrics metrics)
    {
        int percent = (int)Math.Round(metrics.Scale * 100);
        string scaleText = percent == 100 ? string.Empty : $"（縮放 {percent}%）";
        ScreenResolutionInfo = $"目前螢幕解析度：{metrics.ScreenWidth} × {metrics.ScreenHeight}{scaleText}";
        CurrentWindowSizeInfo = $"目前主視窗大小：{metrics.WindowWidth} × {metrics.WindowHeight}";
    }

    partial void OnIsAutoUpdateEnabledChanged(bool value) => ScheduleSave();

    partial void OnIsAutoBackupBeforeStartEnabledChanged(bool value) => ScheduleSave();

    partial void OnIsSoundEffectsEnabledChanged(bool value) => ScheduleSave();

    partial void OnBackupRetentionCountChanged(double value)
    {
        if (double.IsNaN(value))
        {
            BackupRetentionCount = _settingsManager.GetBackupRetentionCount();
            return;
        }

        int rounded = (int)Math.Clamp(Math.Round(value), ServerDefaults.MinBackupRetentionCount, ServerDefaults.MaxBackupRetentionCount);
        if (rounded != value)
        {
            BackupRetentionCount = rounded;
            return;
        }

        ScheduleSave();
    }

    partial void OnSelectedThemeModeIndexChanged(int value)
    {
        if (_suppressSave)
        {
            return;
        }

        ScheduleSave();
        _onThemeModeChanged(SelectedThemeMode);
    }

    [RelayCommand]
    private void OpenGithub() => OpenUrl(AppInfo.RepositoryUrl);

    [RelayCommand]
    private void OpenLicense() => OpenUrl(AppInfo.LicenseUrl);

    private void OpenUrl(string url) => _notifications.OpenUrlOrWarn(_launcher, url);

    [RelayCommand]
    private async Task ResetToDefaultSizeAsync()
    {
        if (await _dialogs.ConfirmAsync("確定要將主視窗大小與位置重設為預設值嗎？", "確認重設視窗大小"))
        {
            _onResetWindowSizeRequested();
        }
    }

    [RelayCommand]
    private async Task ResetAllSettingsAsync()
    {
        if (!await _dialogs.ConfirmAsync("確定要將所有偏好設定還原為原廠預設值嗎？", "確認還原預設", UiMessageLevel.Warning))
        {
            return;
        }

        // 批次還原全部欄位後一次寫檔並套用主題
        _suppressSave = true;
        try
        {
            IsAutoUpdateEnabled = true;
            IsAutoBackupBeforeStartEnabled = false;
            IsSoundEffectsEnabled = true;
            BackupRetentionCount = ServerDefaults.DefaultBackupRetentionCount;
            SelectedThemeModeIndex = 0;
            ApplyAccentState(null, _accentColorService.GetSystemAccentColor());
        }
        finally
        {
            _suppressSave = false;
        }

        await SaveNowAsync();
        _accentColorService.ApplyAccentColor(null);
        _onThemeModeChanged(SelectedThemeMode);
        _onResetWindowSizeRequested();
    }

    public void SelectAccentColor(Windows.UI.Color color)
    {
        string hex = AccentColorMath.ToHex(color);
        ApplyAccentState(hex, color);
        ScheduleSave();
        _accentColorService.ApplyAccentColor(hex);
    }

    [RelayCommand(CanExecute = nameof(IsCustomAccentColor))]
    public void ResetAccentColor()
    {
        ApplyAccentState(null, _accentColorService.GetSystemAccentColor());
        ScheduleSave();
        _accentColorService.ApplyAccentColor(null);
    }

    /// <summary>未使用自訂色時，系統強調色變更即同步顯示</summary>
    private void OnAccentColorChanged()
    {
        if (!IsDisposed && !IsCustomAccentColor)
        {
            CurrentAccentColor = _accentColorService.GetSystemAccentColor();
        }
    }

    /// <summary>重新計時防抖寫檔</summary>
    private void ScheduleSave()
    {
        if (_suppressSave || IsDisposed)
        {
            return;
        }

        _savePending = true;
        _saveDebouncer.Schedule();
    }

    /// <summary>立即寫入尚未儲存的變更；關閉應用程式前由頁面處置流程呼叫</summary>
    public async Task FlushPendingSaveAsync()
    {
        _saveDebouncer.Stop();
        if (_savePending)
        {
            await SaveNowAsync();
            return;
        }

        // 若防抖已觸發 SaveNowAsync() 正在寫檔，等待該次寫入完成才返回
        await _saveGate.WaitAsync();
        _saveGate.Release();
    }

    /// <summary>於 UI 執行緒擷取欄位快照，背景執行緒一次寫入全部偏好設定；失敗時記錄並通知</summary>
    private async Task SaveNowAsync()
    {
        _saveDebouncer.Stop();
        _savePending = false;
        var preferences = new UserPreferences(
            IsAutoUpdateEnabled,
            IsAutoBackupBeforeStartEnabled,
            (int)BackupRetentionCount,
            SelectedThemeMode,
            CustomAccentColor,
            IsSoundEffectsEnabled);
        await _saveGate.WaitAsync();
        try
        {
            await _settingsManager.SetPreferencesAsync(preferences);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            Logger.Error(ex, "儲存設定失敗");
            _notifications.Notify($"儲存設定失敗：{ex.Message}", NotificationType.Error);
        }
        finally
        {
            _saveGate.Release();
        }
    }

    protected override void OnDispose()
    {
        _accentColorService.AccentColorChanged -= OnAccentColorChanged;
        _saveDebouncer.Dispose();
    }

    /// <summary>更新強調色顯示狀態；hex 為 null 表示使用系統色</summary>
    private void ApplyAccentState(string? hex, Windows.UI.Color color)
    {
        CustomAccentColor = hex;
        CurrentAccentColor = color;
        IsCustomAccentColor = hex is not null;
        AccentColorSummaryText = hex is null ? "使用 Windows 系統強調色（預設）" : $"自訂顏色：{hex}";
    }
}
