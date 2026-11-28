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

/// <summary>Java 管理對話視窗 ViewModel</summary>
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
        if (value is int major && FindInstallOption(major) is { } option)
        {
            SelectedInstallMajorOption = option;
        }
    }

    private JavaMajorOption? FindInstallOption(int major) => AvailableInstallOptions.FirstOrDefault(o => o.Major == major);

    [RelayCommand(CanExecute = nameof(IsIdle))]
    public Task RefreshAsync() => LoadInstalledJavasAsync(SelectedJava?.ExecutablePath ?? ResultJavaPath, forceRefresh: true);

    [RelayCommand(CanExecute = nameof(IsIdle))]
    public async Task AutoDetectAsync()
    {
        CancellationToken token = LifetimeToken;
        BeginBusy();
        StatusMessage = "正在自動尋找最符合的 Java...";
        try
        {
            JavaRuntimeInfo? matched = null;
            if (RequiredMajor.HasValue)
            {
                matched = await _javaDetector.FindBestMatchAsync(RequiredMajor.Value, token);
            }

            if (matched is null)
            {
                var all = await _javaDetector.DetectAsync(forceRefresh: true, token);
                matched = all.Count > 0 ? all[0] : null;
            }

            await LoadInstalledJavasAsync(matched?.ExecutablePath);
            StatusMessage = matched is not null
                ? $"已配對最佳版本：Java {matched.MajorVersion}"
                : "本機尚未安裝符合需求的 Java 版本";
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested)
        {
            Logger.Information("視窗已關閉，取消自動偵測 Java");
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "自動偵測 Java 失敗");
            StatusMessage = $"自動偵測失敗：{ex.Message}";
        }
        finally
        {
            EndBusy();
        }
    }

    [RelayCommand(CanExecute = nameof(CanInstall))]
    public async Task InstallWithWingetAsync()
    {
        int targetMajor = SelectedInstallMajor;
        if (targetMajor <= 0)
        {
            StatusMessage = "請先選擇要安裝的 Java 版本";
            return;
        }

        CancellationToken token = LifetimeToken;
        BeginBusy();
        StatusMessage = "正在檢查本機 Java 候選版本...";
        try
        {
            await LoadInstalledJavasAsync(SelectedJava?.ExecutablePath ?? ResultJavaPath, forceRefresh: true);

            JavaItemViewModel? existing = null;
            foreach (var candidate in InstalledJavas.ToList())
            {
                if (candidate.MajorVersion == targetMajor
                    && await _fileSystem.FileExistsAsync(candidate.ExecutablePath, token))
                {
                    existing = candidate;
                    break;
                }
            }

            if (existing is not null)
            {
                SelectedJava = existing;
                StatusMessage = $"本機已有可使用的 Java {targetMajor}，已自動選取：{existing.ExecutablePath}";
                _notifications.Notify(
                    $"本機已偵測到可使用的 Java {targetMajor}！\n\n路徑：{existing.ExecutablePath}\n廠商：{existing.Vendor}\n\n系統已為您自動選取該版本，無需重複安裝。",
                    "本機已有可用版本",
                    NotificationType.Info);
                return;
            }

            StatusMessage = $"正在透過 winget 安裝 Java {targetMajor}，請在 UAC 提示時允許...";
            await _javaInstaller.InstallWithWingetAsync(targetMajor, token);
            StatusMessage = $"Java {targetMajor} 安裝完成，正在重新整理清單...";
            await LoadInstalledJavasAsync(null, forceRefresh: true);

            if (InstalledJavas.FirstOrDefault(j => j.MajorVersion == targetMajor) is { } justInstalled)
            {
                SelectedJava = justInstalled;
            }

            StatusMessage = $"成功安裝並選取 Java {targetMajor}";
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested)
        {
            Logger.Information("視窗已關閉，取消安裝 Java {Major}", targetMajor);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Error(ex, "winget 安裝 Java {Major} 失敗", targetMajor);
            StatusMessage = $"安裝失敗：{ex.Message}";
            await _dialogs.ShowErrorAsync($"安裝 Java {targetMajor} 失敗或被拒絕：\n{ex.Message}", "Java 安裝失敗");
        }
        finally
        {
            EndBusy();
        }
    }

    [RelayCommand(CanExecute = nameof(IsIdle))]
    public async Task CheckUpdatesAsync()
    {
        if (InstalledJavas.Count == 0)
        {
            StatusMessage = "目前清單中沒有可檢查更新的 Java";
            return;
        }

        CancellationToken token = LifetimeToken;
        BeginBusy();
        StatusMessage = "正在透過 winget 檢查 Java 更新...";
        try
        {
            var detected = await _javaDetector.DetectAsync(forceRefresh: false, token);
            var runtimeByPath = detected.ToDictionary(static r => r.ExecutablePath, StringComparer.OrdinalIgnoreCase);

            var runtimesToCheck = new List<JavaRuntimeInfo>();
            var customManualItems = new List<JavaItemViewModel>();
            foreach (var item in InstalledJavas)
            {
                if (runtimeByPath.TryGetValue(item.ExecutablePath, out var runtime))
                {
                    runtimesToCheck.Add(runtime);
                }
                else if (item.MajorVersion > 0)
                {
                    runtimesToCheck.Add(new JavaRuntimeInfo(
                        item.ExecutablePath,
                        item.MajorVersion,
                        Vendor: item.Vendor,
                        DetailedVersion: item.DetailedVersion == "-" ? null : item.DetailedVersion));
                }
                else
                {
                    customManualItems.Add(item);
                }
            }

            foreach (var manual in customManualItems)
            {
                manual.UpdateState = JavaWingetUpdateState.NotManagedByWinget;
                manual.WingetPackageId = null;
                manual.AvailableVersion = null;
                manual.UpdateStatusText = "非 winget 管理";
            }

            IReadOnlyList<JavaUpdateCheckItem> checkItems = runtimesToCheck.Count > 0
                ? await _javaInstaller.CheckUpdatesWithWingetAsync(runtimesToCheck, token)
                : [];
            token.ThrowIfCancellationRequested();

            var resultByPath = checkItems.ToDictionary(static r => r.ExecutablePath, StringComparer.OrdinalIgnoreCase);
            foreach (var item in InstalledJavas)
            {
                if (!resultByPath.TryGetValue(item.ExecutablePath, out var check))
                {
                    continue;
                }

                item.UpdateState = check.State;
                item.WingetPackageId = check.WingetPackageId;
                item.AvailableVersion = check.AvailableVersion;
                item.UpdateStatusText = FormatUpdateStatusText(check.State, check.AvailableVersion);
            }

            UpgradeSelectedJavaCommand.NotifyCanExecuteChanged();

            var updatableItems = InstalledJavas
                .Where(static i => i.HasUpdate)
                .DistinctBy(static i => i.WingetPackageId, StringComparer.OrdinalIgnoreCase)
                .ToList();

            if (updatableItems.Count == 0)
            {
                bool allFailed = InstalledJavas.All(static i => i.UpdateState == JavaWingetUpdateState.CheckFailed);
                StatusMessage = allFailed
                    ? "winget 更新檢查失敗，請確認網路連線或稍後重試"
                    : "檢查完成，所有由 winget 管理的 Java 皆為最新版本";
                return;
            }

            StatusMessage = $"檢查完成，發現 {updatableItems.Count} 個可更新的 Java 套件";

            string summaryLines = string.Join(
                "\n",
                updatableItems.Select(static u =>
                    $"• {u.DisplayName}（{u.Vendor}）：{u.DetailedVersion} ➔ {u.AvailableVersion ?? "最新版本"}（{u.WingetPackageId}）"));
            string confirmMessage = BuildUpgradeConfirmationMessage(
                $"偵測到以下 {updatableItems.Count} 個可透過 winget 升級的 Java 套件：\n\n{summaryLines}\n\n是否立即透過 winget 全部升級？");

            UiMessageLevel level = _runtimeHost.IsAnyRunning ? UiMessageLevel.Warning : UiMessageLevel.Question;
            if (await _dialogs.ConfirmAsync(confirmMessage, "發現 Java 可用更新", level))
            {
                await ExecuteWingetUpgradesAsync(updatableItems, token);
            }
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested)
        {
            Logger.Information("視窗已關閉，取消檢查 Java 更新");
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "檢查 Java 更新失敗");
            StatusMessage = $"檢查更新失敗：{ex.Message}";
            await _dialogs.ShowErrorAsync($"透過 winget 檢查 Java 更新失敗：\n{ex.Message}", "檢查 Java 更新失敗");
        }
        finally
        {
            EndBusy();
        }
    }

    [RelayCommand(CanExecute = nameof(CanUpgradeSelected))]
    public async Task UpgradeSelectedJavaAsync()
    {
        JavaItemViewModel? selected = SelectedJava;
        if (selected is null || !selected.HasUpdate || string.IsNullOrWhiteSpace(selected.WingetPackageId))
        {
            return;
        }

        CancellationToken token = LifetimeToken;
        BeginBusy();
        try
        {
            string confirmMessage = BuildUpgradeConfirmationMessage(
                $"即將透過 winget 升級所選 Java：\n\n• {selected.DisplayName}（{selected.Vendor}）：{selected.DetailedVersion} ➔ {selected.AvailableVersion ?? "最新版本"}\n• 套件識別碼：{selected.WingetPackageId}\n\n是否立即執行升級？");
            UiMessageLevel level = _runtimeHost.IsAnyRunning ? UiMessageLevel.Warning : UiMessageLevel.Question;
            if (!await _dialogs.ConfirmAsync(confirmMessage, "確認升級 Java", level))
            {
                return;
            }

            await ExecuteWingetUpgradesAsync((JavaItemViewModel[])[selected], token);
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested)
        {
            Logger.Information("視窗已關閉，取消升級 Java");
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Error(ex, "升級選取之 Java 失敗");
            StatusMessage = $"升級失敗：{ex.Message}";
            await _dialogs.ShowErrorAsync($"升級 Java 失敗：\n{ex.Message}", "Java 升級失敗");
        }
        finally
        {
            EndBusy();
        }
    }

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

    private async Task ExecuteWingetUpgradesAsync(IReadOnlyList<JavaItemViewModel> targets, CancellationToken token)
    {
        int succeeded = 0;
        var failures = new List<string>();
        string? preferredPath = SelectedJava?.ExecutablePath ?? ResultJavaPath;

        foreach (var item in targets)
        {
            token.ThrowIfCancellationRequested();
            if (string.IsNullOrWhiteSpace(item.WingetPackageId))
            {
                continue;
            }

            StatusMessage = $"正在透過 winget 升級 {item.WingetPackageId}，請在 UAC 提示時允許...";
            try
            {
                await _javaInstaller.UpgradeWithWingetAsync(item.WingetPackageId, token);
                succeeded++;
            }
            catch (Exception ex) when (ex is not OperationCanceledException)
            {
                Logger.Error(ex, "winget 升級套件 {PackageId} 失敗", item.WingetPackageId);
                failures.Add($"{item.WingetPackageId}：{ex.Message}");
            }
        }

        StatusMessage = "正在重新整理本機 Java 清單...";
        await LoadInstalledJavasAsync(preferredPath, forceRefresh: true);

        if (failures.Count == 0)
        {
            StatusMessage = $"已完成 {succeeded} 個 Java 套件升級並重新整理清單";
            _notifications.Notify($"已完成 {succeeded} 個 Java 套件升級，清單已更新。", "Java 升級完成", NotificationType.Success);
        }
        else
        {
            string failureDetails = string.Join("\n", failures);
            StatusMessage = $"升級完成 {succeeded} 個，失敗 {failures.Count} 個";
            await _dialogs.ShowErrorAsync($"部分 Java 套件升級失敗（成功 {succeeded} 個、失敗 {failures.Count} 個）：\n\n{failureDetails}", "Java 升級未完全成功");
        }
    }

    private string BuildUpgradeConfirmationMessage(string baseMessage)
    {
        if (!_runtimeHost.IsAnyRunning)
        {
            return baseMessage;
        }

        return $"【警告】目前有 Minecraft 伺服器正在執行中，升級 Java 可能因檔案鎖定而失敗，建議先停止所有伺服器再更新。\n\n{baseMessage}";
    }

    private static string FormatUpdateStatusText(JavaWingetUpdateState state, string? availableVersion) => state switch
    {
        JavaWingetUpdateState.UpdateAvailable => string.IsNullOrWhiteSpace(availableVersion)
            ? "有新版本"
            : $"有新版本 ({availableVersion})",
        JavaWingetUpdateState.UpToDate => "已是最新",
        JavaWingetUpdateState.NotManagedByWinget => "非 winget 管理",
        JavaWingetUpdateState.CheckFailed => "檢查失敗",
        _ => "尚未檢查",
    };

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
    private async Task LoadInstalledJavasAsync(string? preferredPath, bool forceRefresh = false)
    {
        if (IsDisposed)
        {
            return;
        }

        CancellationToken token = _listFetch.Next();
        BeginBusy();
        try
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
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested)
        {
            Logger.Information("Java 清單載入已由新的載入取代或視窗已關閉");
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "載入已安裝 Java 清單失敗");
            StatusMessage = $"載入 Java 清單失敗：{ex.Message}";
        }
        finally
        {
            EndBusy();
        }
    }

    protected override void OnDispose() => _listFetch.Dispose();
}
