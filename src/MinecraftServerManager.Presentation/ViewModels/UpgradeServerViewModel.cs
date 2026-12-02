using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Servers;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Servers;
using MinecraftServerManager.Presentation.Collections;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>同載入器核心一鍵升級視窗 ViewModel</summary>
public sealed partial class UpgradeServerViewModel : DialogViewModelBase
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(UpgradeServerViewModel));

    private readonly ServerConfig _config;
    private readonly IServerUpgradeService _upgradeService;
    private readonly IServerBackupService _backupService;
    private readonly ILoaderCatalogService _loaderCatalog;
    private readonly IMinecraftJavaRequirementService _javaRequirementService;
    private readonly IJavaRuntimeDetector _javaDetector;
    private readonly IDialogService _dialogs;
    private readonly INotificationService _notifications;
    private readonly IProgressService _progress;
    private readonly IUiDispatcher _dispatcher;
    private readonly IServerRuntimeHost _runtimeHost;
    private readonly Func<IServerRuntime, ServerInitializationWorkflow> _createInitializationWorkflow;

    // 背景回報的最新進度；UI 尚未取走前只排一次派送，連續回報時只顯示最新一筆
    private ServerUpgradeProgressReport? _pendingProgress;
    private readonly SerialCancellation _loaderVersionsLoad = new();
    private readonly SerialCancellation _javaCheck = new();
    private readonly SerialCancellation _upgradeRun = new();

    public UpgradeServerViewModel(
        ServerConfig config,
        IServerUpgradeService upgradeService,
        IServerBackupService backupService,
        ILoaderCatalogService loaderCatalog,
        IMinecraftJavaRequirementService javaRequirementService,
        IJavaRuntimeDetector javaDetector,
        IServerRuntimeHost runtimeHost,
        Func<IServerRuntime, ServerInitializationWorkflow> createInitializationWorkflow,
        IDialogService dialogs,
        INotificationService notifications,
        IProgressService progress,
        IUiDispatcher dispatcher)
    {
        ArgumentNullException.ThrowIfNull(config);
        ArgumentNullException.ThrowIfNull(upgradeService);
        ArgumentNullException.ThrowIfNull(backupService);
        ArgumentNullException.ThrowIfNull(loaderCatalog);
        ArgumentNullException.ThrowIfNull(javaRequirementService);
        ArgumentNullException.ThrowIfNull(javaDetector);
        ArgumentNullException.ThrowIfNull(runtimeHost);
        ArgumentNullException.ThrowIfNull(createInitializationWorkflow);
        ArgumentNullException.ThrowIfNull(dialogs);
        ArgumentNullException.ThrowIfNull(notifications);
        ArgumentNullException.ThrowIfNull(progress);
        ArgumentNullException.ThrowIfNull(dispatcher);

        _config = config;
        _upgradeService = upgradeService;
        _backupService = backupService;
        _loaderCatalog = loaderCatalog;
        _javaRequirementService = javaRequirementService;
        _javaDetector = javaDetector;
        _runtimeHost = runtimeHost;
        _createInitializationWorkflow = createInitializationWorkflow;
        _dialogs = dialogs;
        _notifications = notifications;
        _progress = progress;
        _dispatcher = dispatcher;

        CurrentVersionSummary = $"{config.Name.Value}（目前：Minecraft {config.MinecraftVersion.Value} ／ {config.LoaderType} {config.LoaderVersion}）";
        HasLoaderVersionSelector = config.LoaderType != LoaderKind.Vanilla;
        SupportsModsOrPlugins = config.LoaderType is not (LoaderKind.Vanilla or LoaderKind.Unknown);
    }

    public string CurrentVersionSummary { get; }

    public bool HasLoaderVersionSelector { get; }

    public bool SupportsModsOrPlugins { get; }

    public BulkObservableCollection<string> MinecraftVersions { get; } = [];

    public BulkObservableCollection<string> LoaderVersions { get; } = [];

    [ObservableProperty]
    public partial string? SelectedMinecraftVersion { get; set; }

    [ObservableProperty]
    public partial string? SelectedLoaderVersion { get; set; }

    [ObservableProperty]
    public partial string JavaRequirementHint { get; set; } = string.Empty;

    [ObservableProperty]
    public partial bool HasJavaMismatchHint { get; set; }

    [ObservableProperty]
    public partial bool IsLoadingVersions { get; set; }

    [ObservableProperty]
    [NotifyCanExecuteChangedFor(nameof(StartUpgradeCommand))]
    public partial bool IsUpgrading { get; set; }

    [ObservableProperty]
    public partial int UpgradeProgressPercent { get; set; }

    [ObservableProperty]
    public partial string StatusMessage { get; set; } = string.Empty;

    [ObservableProperty]
    public partial string ErrorMessage { get; set; } = string.Empty;

    public bool UpgradeSucceeded { get; private set; }

    protected override void OnDispose()
    {
        _upgradeRun.Dispose();
        _loaderVersionsLoad.Dispose();
        _javaCheck.Dispose();
    }

    /// <summary>視窗載入時讀取大於或等於目前版本的同載入器 Minecraft 版本清單</summary>
    public Task InitializeAsync() => LoadMinecraftVersionsAsync();

    private async Task LoadMinecraftVersionsAsync()
    {
        IsLoadingVersions = true;
        ErrorMessage = string.Empty;
        StatusMessage = "正在載入可升級的 Minecraft 版本...";
        try
        {
            var catalog = await _loaderCatalog.GetMinecraftVersionsForLoaderAsync(_config.LoaderType, includeSnapshots: false, cancellationToken: LifetimeToken);

            var allowed = catalog
                .Select(static v => v.Version)
                .Where(v => ServerUpgradePolicy.IsAllowedMinecraftTarget(_config.MinecraftVersion.Value, v))
                .Distinct(StringComparer.OrdinalIgnoreCase)
                .ToList();

            MinecraftVersions.ReplaceAll(allowed);
            SelectedMinecraftVersion = allowed.FirstOrDefault();
            StatusMessage = allowed.Count == 0
                ? "找不到大於或等於目前版本的目標版本"
                : string.Empty;
        }
        catch (OperationCanceledException)
        {
            Logger.Information("載入可升級 Minecraft 版本清單已取消");
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "載入可升級 Minecraft 版本清單失敗");
            ErrorMessage = $"無法載入版本清單：{ex.Message}";
        }
        finally
        {
            IsLoadingVersions = false;
            StartUpgradeCommand.NotifyCanExecuteChanged();
        }
    }

    partial void OnSelectedMinecraftVersionChanged(string? value)
    {
        ErrorMessage = string.Empty;
        StartUpgradeCommand.NotifyCanExecuteChanged();
        if (string.IsNullOrWhiteSpace(value))
        {
            LoaderVersions.Clear();
            SelectedLoaderVersion = null;
            JavaRequirementHint = string.Empty;
            HasJavaMismatchHint = false;
            return;
        }

        _ = RunSafeAsync(() => RefreshJavaRequirementAsync(value), "檢查目標版本 Java 需求", Logger);
        if (HasLoaderVersionSelector)
        {
            _ = RunSafeAsync(() => LoadLoaderVersionsAsync(value), "載入目標載入器版本", Logger);
        }
        else
        {
            SelectedLoaderVersion = value;
        }
    }

    partial void OnSelectedLoaderVersionChanged(string? value)
    {
        ErrorMessage = string.Empty;
        StartUpgradeCommand.NotifyCanExecuteChanged();
    }

    private async Task LoadLoaderVersionsAsync(string minecraftVersion)
    {
        CancellationToken ct = _loaderVersionsLoad.Next();
        IsLoadingVersions = true;
        try
        {
            var versions = await _loaderCatalog.GetLoaderVersionsAsync(_config.LoaderType, minecraftVersion, ct);
            ct.ThrowIfCancellationRequested();

            bool sameMc = ServerUpgradePolicy.CompareVersions(minecraftVersion, _config.MinecraftVersion.Value) == 0;
            var filtered = versions
                .Select(static v => v.Version)
                .Where(v => !sameMc || ServerUpgradePolicy.ValidateUpgradeTarget(
                    _config.LoaderType,
                    _config.MinecraftVersion.Value,
                    _config.LoaderVersion,
                    minecraftVersion,
                    v) is null)
                .Distinct(StringComparer.OrdinalIgnoreCase)
                .ToList();

            LoaderVersions.ReplaceAll(filtered);
            SelectedLoaderVersion = filtered.FirstOrDefault();
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested)
        {
            Logger.Information("載入目標載入器版本已取消");
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "載入 {Loader} {Mc} 載入器版本失敗", _config.LoaderType, minecraftVersion);
            ErrorMessage = $"載入載入器版本失敗：{ex.Message}";
        }
        finally
        {
            if (!ct.IsCancellationRequested)
            {
                IsLoadingVersions = false;
                StartUpgradeCommand.NotifyCanExecuteChanged();
            }
        }
    }

    private async Task RefreshJavaRequirementAsync(string targetMc)
    {
        CancellationToken ct = _javaCheck.Next();
        try
        {
            if (await JavaResolutionHelper.GetRequiredMajorWithCacheFallbackAsync(_javaRequirementService, targetMc, ct) is not int requiredMajor)
            {
                JavaRequirementHint = string.Empty;
                HasJavaMismatchHint = false;
                return;
            }

            var detected = await _javaDetector.DetectAsync(forceRefresh: false, cancellationToken: ct);
            ct.ThrowIfCancellationRequested();

            bool hasMatchingJava = detected.Any(j => j.MajorVersion == requiredMajor);
            bool hasCustomMismatch = false;
            if (!string.IsNullOrWhiteSpace(_config.JavaPath))
            {
                var custom = detected.FirstOrDefault(j => string.Equals(j.ExecutablePath, _config.JavaPath, StringComparison.OrdinalIgnoreCase));
                hasCustomMismatch = custom is null || custom.MajorVersion != requiredMajor;
            }

            if (!hasMatchingJava)
            {
                JavaRequirementHint = $"需要 Java {requiredMajor}（本機尚未安裝，請先至「管理 Java」安裝）";
                HasJavaMismatchHint = true;
            }
            else if (hasCustomMismatch)
            {
                JavaRequirementHint = $"需要 Java {requiredMajor}（此伺服器目前指定了其他 Java 版本，升級後可於「變更 Java 環境」切換或還原自動偵測）";
                HasJavaMismatchHint = true;
            }
            else
            {
                JavaRequirementHint = $"需要 Java {requiredMajor}（本機已就緒）";
                HasJavaMismatchHint = false;
            }
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested)
        {
            Logger.Information("查詢目標版本 Java 需求已取消");
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "查詢目標版本 {Mc} Java 需求失敗", targetMc);
            JavaRequirementHint = string.Empty;
            HasJavaMismatchHint = false;
        }
    }

    private bool CanStartUpgrade() =>
        !IsUpgrading
        && !IsLoadingVersions
        && !string.IsNullOrWhiteSpace(SelectedMinecraftVersion)
        && (!HasLoaderVersionSelector || !string.IsNullOrWhiteSpace(SelectedLoaderVersion));

    [RelayCommand(CanExecute = nameof(CanStartUpgrade))]
    public async Task StartUpgradeAsync()
    {
        if (string.IsNullOrWhiteSpace(SelectedMinecraftVersion))
        {
            return;
        }

        string targetMc = SelectedMinecraftVersion.Trim();
        string targetLoader = HasLoaderVersionSelector ? (SelectedLoaderVersion?.Trim() ?? string.Empty) : targetMc;
        if (ServerUpgradePolicy.ValidateUpgradeTarget(
                _config.LoaderType,
                _config.MinecraftVersion.Value,
                _config.LoaderVersion,
                targetMc,
                targetLoader) is { } validationError)
        {
            ErrorMessage = validationError;
            return;
        }

        if (!await _dialogs.ConfirmAsync(
                $"即將把伺服器「{_config.Name.Value}」從 {_config.MinecraftVersion.Value}（{_config.LoaderType} {_config.LoaderVersion}）升級至 {targetMc}（{_config.LoaderType} {targetLoader}）。\n\n升級前會先自動建立備份，安裝新版核心後將自動啟動伺服器驗證可正常運作，世界、{LoaderKinds.ContentTerm(_config.LoaderType)}與設定檔不會被清除。\n\n是否繼續？",
                "確認核心升級"))
        {
            return;
        }

        ErrorMessage = string.Empty;
        IsUpgrading = true;
        UpgradeProgressPercent = 0;
        StatusMessage = "正在準備核心升級...";

        CancellationToken upgradeToken = _upgradeRun.Next();
        try
        {
            var progress = new SynchronousProgress<ServerUpgradeProgressReport>(report =>
            {
                if (Interlocked.Exchange(ref _pendingProgress, report) is null)
                {
                    _dispatcher.PostToUi(ApplyPendingProgress);
                }
            });

            ServerUpgradeResult result = await _upgradeService.UpgradeServerAsync(
                _config.Name.Value,
                MinecraftVersion.Parse(targetMc),
                targetLoader,
                VerifyUpgradedServerAsync,
                progress,
                upgradeToken);

            if (result.Success)
            {
                UpgradeSucceeded = true;
                _dispatcher.PostToUi(() => Close(true));
                return;
            }

            ErrorMessage = result.Message;
            StatusMessage = string.Empty;

            if (result.PreUpgradeBackup is { } backup && !string.IsNullOrWhiteSpace(_config.BackupPath))
            {
                bool restore = await _dialogs.ConfirmAsync(
                    $"{result.Message}\n\n是否要使用升級前建立的備份（{backup.FileName}）進行完整還原？",
                    "升級失敗，是否從備份還原",
                    UiMessageLevel.Warning);
                if (restore)
                {
                    await RestoreFromPreUpgradeBackupAsync(backup);
                }
            }
        }
        catch (OperationCanceledException)
        {
            Logger.Information("使用者取消了伺服器「{Name}」的核心升級", _config.Name.Value);
            StatusMessage = "核心升級已取消";
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "核心升級過程發生例外");
            ErrorMessage = $"核心升級失敗：{ex.Message}";
            StatusMessage = string.Empty;
        }
        finally
        {
            IsUpgrading = false;
            StartUpgradeCommand.NotifyCanExecuteChanged();
        }
    }

    private Task<bool> VerifyUpgradedServerAsync(ServerConfig updatedConfig, string javaPath, CancellationToken cancellationToken)
    {
        var tcs = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        _dispatcher.PostToUi(async () =>
        {
            try
            {
                if (cancellationToken.IsCancellationRequested)
                {
                    tcs.TrySetCanceled(cancellationToken);
                    return;
                }

                IServerRuntime runtime = _runtimeHost.GetRuntime(updatedConfig.Name.Value);
                using var initVm = new ServerInitializationViewModel(
                    runtime,
                    _createInitializationWorkflow(runtime),
                    updatedConfig,
                    javaPath,
                    _dispatcher,
                    InitializationPurpose.UpgradeVerification);
                bool verified = await _dialogs.ShowServerInitializationAsync(initVm);
                tcs.TrySetResult(verified);
            }
            catch (OperationCanceledException oce)
            {
                Logger.Information("升級後伺服器啟動驗證已取消");
                tcs.TrySetCanceled(oce.CancellationToken);
            }
            catch (Exception ex)
            {
                Logger.Error(ex, "升級後伺服器啟動驗證視窗發生例外");
                tcs.TrySetException(ex);
            }
        });
        return tcs.Task;
    }

    private async Task RestoreFromPreUpgradeBackupAsync(ServerBackupInfo backup)
    {
        try
        {
            bool restored;
            using (var progressDialog = _progress.ShowServerBackupProgress(_config.Name.Value, isRestore: true))
            {
                restored = await _backupService.RestoreBackupAsync(
                    _config.Name.Value,
                    backup.FileName,
                    _config.BackupPath,
                    progressDialog.Progress);
            }

            if (restored)
            {
                _notifications.Notify($"已從備份 {backup.FileName} 完整還原伺服器「{_config.Name.Value}」", NotificationType.Success);
            }
            else
            {
                _notifications.Notify($"從備份 {backup.FileName} 還原失敗，請至「還原備份」手動檢查", NotificationType.Error);
            }
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Error(ex, "升級失敗後從備份還原失敗");
            _notifications.Notify($"從備份還原失敗：{ex.Message}", NotificationType.Error);
        }
    }

    private void ApplyPendingProgress()
    {
        if (Interlocked.Exchange(ref _pendingProgress, null) is { } report && !IsDisposed)
        {
            UpgradeProgressPercent = report.Percentage;
            StatusMessage = report.StageText;
        }
    }

    [RelayCommand]
    public void Cancel()
    {
        if (IsUpgrading)
        {
            _upgradeRun.Cancel();
            return;
        }

        Close(false);
    }
}
