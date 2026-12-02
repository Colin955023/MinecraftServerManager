using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.Collections;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>已安裝 Java 執行環境清單項目</summary>
public sealed partial class JavaItemViewModel : ObservableObject
{
    public string DisplayName { get; init; } = string.Empty;

    public int MajorVersion { get; init; }

    public string DetailedVersion { get; init; } = "-";

    public string ExecutablePath { get; init; } = string.Empty;

    public string Vendor { get; init; } = "未知廠商";

    public bool IsRecommended { get; init; }

    public string StatusText { get; init; } = string.Empty;

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(HasUpdate))]
    public partial JavaWingetUpdateState UpdateState { get; set; } = JavaWingetUpdateState.NotChecked;

    [ObservableProperty]
    public partial string UpdateStatusText { get; set; } = "尚未檢查";

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(HasUpdate))]
    public partial string? WingetPackageId { get; set; }

    [ObservableProperty]
    public partial string? AvailableVersion { get; set; }

    public bool HasUpdate =>
        UpdateState == JavaWingetUpdateState.UpdateAvailable &&
        !string.IsNullOrWhiteSpace(WingetPackageId);
}

/// <summary>Java 主要版本選項</summary>
public sealed record JavaMajorOption(int Major, string DisplayName)
{
    public override string ToString() => DisplayName;
}

/// <summary>Java 管理對話視窗 ViewModel（核心清單、自動偵測與手動選取）</summary>
public sealed partial class ManageJavaViewModel : DialogViewModelBase
{
    private const string UnlimitedMajorText = "未限定（依需求選擇）";

    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ManageJavaViewModel));
    private readonly IDialogService _dialogs;
    private readonly INotificationService _notifications;
    private readonly IPickerService _pickers;
    private readonly IJavaRuntimeDetector _javaDetector;
    private readonly IJavaInstaller _javaInstaller;
    private readonly ILocalFileSystem _fileSystem;
    private readonly IServerRuntimeHost _runtimeHost;
    private readonly SerialCancellation _listFetch = new();
    private int _busyDepth;

    public ManageJavaViewModel(
        IJavaRuntimeDetector javaDetector,
        IMinecraftJavaRequirementService javaRequirementService,
        IJavaInstaller javaInstaller,
        string currentJavaPath,
        string minecraftVersion,
        ILocalFileSystem fileSystem,
        IDialogService dialogs,
        INotificationService notifications,
        IPickerService pickers,
        IServerRuntimeHost runtimeHost)
    {
        ArgumentNullException.ThrowIfNull(javaDetector);
        ArgumentNullException.ThrowIfNull(javaRequirementService);
        ArgumentNullException.ThrowIfNull(javaInstaller);
        ArgumentNullException.ThrowIfNull(fileSystem);
        ArgumentNullException.ThrowIfNull(dialogs);
        ArgumentNullException.ThrowIfNull(notifications);
        ArgumentNullException.ThrowIfNull(pickers);
        ArgumentNullException.ThrowIfNull(runtimeHost);
        _dialogs = dialogs;
        _notifications = notifications;
        _pickers = pickers;
        _fileSystem = fileSystem;
        _javaDetector = javaDetector;
        _javaInstaller = javaInstaller;
        _runtimeHost = runtimeHost;

        MinecraftVersionText = minecraftVersion ?? string.Empty;
        AvailableInstallOptions.ReplaceAll(javaRequirementService.GetCachedAvailableJavaMajors()
            .Select(static m => new JavaMajorOption(m, $"Java {m}")));
        RequiredMajor = javaRequirementService.GetCachedJavaMajor(MinecraftVersionText);
        if (SelectedInstallMajorOption is null && AvailableInstallOptions.Count > 0)
        {
            SelectedInstallMajorOption = AvailableInstallOptions[^1];
        }

        ResultJavaPath = currentJavaPath;
        _ = RunSafeAsync(() => LoadInstalledJavasAsync(currentJavaPath), "載入已安裝 Java 清單", Logger);

        if (!RequiredMajor.HasValue && !string.IsNullOrWhiteSpace(MinecraftVersionText))
        {
            _ = RunSafeAsync(() => ResolveRequiredMajorAsync(javaRequirementService), "補齊 Java 版本需求", Logger);
        }
    }

    public string MinecraftVersionText { get; }

    [ObservableProperty]
    public partial string RequiredMajorText { get; set; } = UnlimitedMajorText;

    [ObservableProperty]
    public partial int? RequiredMajor { get; set; }

    [ObservableProperty]
    [NotifyCanExecuteChangedFor(nameof(ApplyCommand), nameof(UpgradeSelectedJavaCommand))]
    public partial JavaItemViewModel? SelectedJava { get; set; }

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(SelectedInstallMajor))]
    [NotifyCanExecuteChangedFor(nameof(InstallWithWingetCommand))]
    public partial JavaMajorOption? SelectedInstallMajorOption { get; set; }

    public int SelectedInstallMajor => SelectedInstallMajorOption?.Major ?? 0;

    [ObservableProperty]
    [NotifyCanExecuteChangedFor(
        nameof(RefreshCommand),
        nameof(AutoDetectCommand),
        nameof(InstallWithWingetCommand),
        nameof(CheckUpdatesCommand),
        nameof(UpgradeSelectedJavaCommand),
        nameof(BrowseFileCommand),
        nameof(ApplyCommand))]
    public partial bool IsBusy { get; private set; }

    [ObservableProperty]
    public partial string StatusMessage { get; set; } = string.Empty;

    public BulkObservableCollection<JavaItemViewModel> InstalledJavas { get; } = [];
    public BulkObservableCollection<JavaMajorOption> AvailableInstallOptions { get; } = [];

    public string? ResultJavaPath { get; private set; }

    private bool IsIdle => !IsBusy;

    private bool CanInstall => !IsBusy && SelectedInstallMajor > 0;

    private bool CanUpgradeSelected => !IsBusy && SelectedJava is { HasUpdate: true };

    private bool CanApply => !IsBusy && SelectedJava is not null;

    [RelayCommand]
    public void Cancel() => Close(false);

    private async Task ResolveRequiredMajorAsync(IMinecraftJavaRequirementService javaRequirementService)
    {
        CancellationToken token = LifetimeToken;
        try
        {
            RequiredMajor = await javaRequirementService.GetRequiredJavaMajorAsync(MinecraftVersionText, token);
            await LoadInstalledJavasAsync(ResultJavaPath);
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested)
        {
            Logger.Information("視窗已關閉，取消補齊 Java 版本需求");
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "非同步補齊 Minecraft 版本「{Version}」指定 Java 需求失敗", MinecraftVersionText);
        }
    }

    partial void OnRequiredMajorChanged(int? value)
    {
        RequiredMajorText = value.HasValue ? $"Java {value.Value}" : UnlimitedMajorText;
        if (value is int major && AvailableInstallOptions.FirstOrDefault(o => o.Major == major) is { } option)
        {
            SelectedInstallMajorOption = option;
        }
    }

    [RelayCommand(CanExecute = nameof(IsIdle))]
    public Task RefreshAsync() => LoadInstalledJavasAsync(SelectedJava?.ExecutablePath ?? ResultJavaPath, forceRefresh: true);

    [RelayCommand(CanExecute = nameof(IsIdle))]
    public Task AutoDetectAsync() => RunBusyAsync(
        initialStatus: "正在自動尋找最符合的 Java...",
        cancelLog: "視窗已關閉，取消自動偵測 Java",
        failureStatusPrefix: "自動偵測失敗",
        failureLog: "自動偵測 Java 失敗",
        async token =>
        {
            JavaRuntimeInfo? matched = RequiredMajor.HasValue
                ? await _javaDetector.FindBestMatchAsync(RequiredMajor.Value, token)
                : null;

            if (matched is null)
            {
                var all = await _javaDetector.DetectAsync(forceRefresh: true, token);
                matched = all.Count > 0 ? all[0] : null;
            }

            await LoadInstalledJavasAsync(matched?.ExecutablePath);
            StatusMessage = matched is not null
                ? $"已配對最佳版本：Java {matched.MajorVersion}"
                : "本機尚未安裝符合需求的 Java 版本";
        });

    [RelayCommand(CanExecute = nameof(IsIdle))]
    public async Task BrowseFileAsync()
    {
        if (await _pickers.PickFilesAsync("選取 Java 執行檔", FileTypeChoice.JavaExecutable) is not { Count: > 0 } picked)
        {
            return;
        }

        string path = picked[0];
        var existing = InstalledJavas.FirstOrDefault(j => string.Equals(j.ExecutablePath, path, StringComparison.OrdinalIgnoreCase));
        if (existing is null)
        {
            existing = new JavaItemViewModel
            {
                DisplayName = "自訂指定 Java",
                MajorVersion = 0,
                DetailedVersion = "-",
                ExecutablePath = path,
                Vendor = "自訂路徑",
                StatusText = "使用者手動指定",
                UpdateStatusText = "手動指定",
                UpdateState = JavaWingetUpdateState.NotManagedByWinget,
            };
            InstalledJavas.Insert(0, existing);
        }

        SelectedJava = existing;
        StatusMessage = $"已手動選取：{path}";
    }

    [RelayCommand(CanExecute = nameof(CanApply))]
    public void Apply()
    {
        if (SelectedJava is null)
        {
            StatusMessage = "請先從清單選取一個 Java 版本";
            return;
        }

        ResultJavaPath = SelectedJava.ExecutablePath;
        Close(true);
    }

    /// <summary>共用忙碌狀態、取消記錄與錯誤回饋包裝</summary>
    private async Task RunBusyAsync(
        string? initialStatus,
        string cancelLog,
        string failureStatusPrefix,
        string failureLog,
        Func<CancellationToken, Task> work,
        string? errorDialogTitle = null,
        string? errorDialogPrefix = null,
        bool logErrorLevel = false,
        CancellationToken? overrideToken = null)
    {
        CancellationToken token = overrideToken ?? LifetimeToken;
        BeginBusy();
        if (initialStatus is not null)
        {
            StatusMessage = initialStatus;
        }

        try
        {
            await work(token);
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested)
        {
            Logger.Information(cancelLog);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            if (logErrorLevel)
            {
                Logger.Error(ex, failureLog);
            }
            else
            {
                Logger.Warning(ex, failureLog);
            }

            StatusMessage = $"{failureStatusPrefix}：{ex.Message}";
            if (errorDialogTitle is not null)
            {
                await _dialogs.ShowErrorAsync($"{errorDialogPrefix ?? failureStatusPrefix}：\n{ex.Message}", errorDialogTitle);
            }
        }
        finally
        {
            EndBusy();
        }
    }

    private void BeginBusy()
    {
        _busyDepth++;
        IsBusy = true;
    }

    private void EndBusy()
    {
        _busyDepth = Math.Max(0, _busyDepth - 1);
        IsBusy = _busyDepth > 0;
    }

    /// <summary>重新載入已安裝 Java 清單；新的載入會取消尚未完成的前一次</summary>
    private Task LoadInstalledJavasAsync(string? preferredPath, bool forceRefresh = false)
    {
        if (IsDisposed)
        {
            return Task.CompletedTask;
        }

        CancellationToken requestToken = _listFetch.Next();
        return RunBusyAsync(
            initialStatus: null,
            cancelLog: "Java 清單載入已由新的載入取代或視窗已關閉",
            failureStatusPrefix: "載入 Java 清單失敗",
            failureLog: "載入已安裝 Java 清單失敗",
            overrideToken: requestToken,
            work: async token =>
            {
                var detected = await _javaDetector.DetectAsync(forceRefresh, token);
                token.ThrowIfCancellationRequested();
                var items = new List<JavaItemViewModel>();
                JavaItemViewModel? toSelect = null;
                foreach (var j in detected)
                {
                    if (string.IsNullOrWhiteSpace(j.ExecutablePath) || !Path.IsPathFullyQualified(j.ExecutablePath))
                    {
                        continue;
                    }

                    bool isMatch = RequiredMajor.HasValue && j.MajorVersion == RequiredMajor.Value;
                    var item = new JavaItemViewModel
                    {
                        DisplayName = $"Java {j.MajorVersion}",
                        MajorVersion = j.MajorVersion,
                        DetailedVersion = string.IsNullOrWhiteSpace(j.DetailedVersion) ? "-" : j.DetailedVersion,
                        ExecutablePath = j.ExecutablePath,
                        Vendor = string.IsNullOrWhiteSpace(j.Vendor) ? "OpenJDK / Oracle" : j.Vendor,
                        IsRecommended = isMatch,
                        StatusText = RequiredMajor.HasValue
                            ? (isMatch ? "符合需求" : $"不符需求（需要 Java {RequiredMajor.Value}）")
                            : "可用",
                    };
                    items.Add(item);

                    if (!string.IsNullOrWhiteSpace(preferredPath) &&
                        string.Equals(j.ExecutablePath, preferredPath, StringComparison.OrdinalIgnoreCase))
                    {
                        toSelect = item;
                    }
                    else if (toSelect is null && isMatch)
                    {
                        toSelect = item;
                    }
                }

                InstalledJavas.ReplaceAll(items);
                SelectedJava = toSelect ?? InstalledJavas.FirstOrDefault();
                UpgradeSelectedJavaCommand.NotifyCanExecuteChanged();
            });
    }

    protected override void OnDispose() => _listFetch.Dispose();
}
