using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

public sealed partial class ManageJavaViewModel
{
    [RelayCommand(CanExecute = nameof(CanInstall))]
    public Task InstallWithWingetAsync()
    {
        int targetMajor = SelectedInstallMajor;
        if (targetMajor <= 0)
        {
            StatusMessage = "請先選擇要安裝的 Java 版本";
            return Task.CompletedTask;
        }

        return RunBusyAsync(
            initialStatus: "正在檢查本機 Java 候選版本...",
            cancelLog: $"視窗已關閉，取消安裝 Java {targetMajor}",
            failureStatusPrefix: "安裝失敗",
            failureLog: $"winget 安裝 Java {targetMajor} 失敗",
            async token =>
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
            },
            errorDialogTitle: "Java 安裝失敗",
            errorDialogPrefix: $"安裝 Java {targetMajor} 失敗或被拒絕",
            logErrorLevel: true);
    }

    [RelayCommand(CanExecute = nameof(IsIdle))]
    public Task CheckUpdatesAsync()
    {
        if (InstalledJavas.Count == 0)
        {
            StatusMessage = "目前清單中沒有可檢查更新的 Java";
            return Task.CompletedTask;
        }

        return RunBusyAsync(
            initialStatus: "正在透過 winget 檢查 Java 更新...",
            cancelLog: "視窗已關閉，取消檢查 Java 更新",
            failureStatusPrefix: "檢查更新失敗",
            failureLog: "檢查 Java 更新失敗",
            async token =>
            {
                var detected = await _javaDetector.DetectAsync(forceRefresh: false, token);
                var runtimeByPath = detected.ToDictionary(static r => r.ExecutablePath, StringComparer.OrdinalIgnoreCase);

                var runtimesToCheck = new List<JavaRuntimeInfo>();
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
                        item.UpdateState = JavaWingetUpdateState.NotManagedByWinget;
                        item.WingetPackageId = null;
                        item.AvailableVersion = null;
                        item.UpdateStatusText = "非 winget 管理";
                    }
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
            },
            errorDialogTitle: "檢查 Java 更新失敗",
            errorDialogPrefix: "透過 winget 檢查 Java 更新失敗");
    }

    [RelayCommand(CanExecute = nameof(CanUpgradeSelected))]
    public Task UpgradeSelectedJavaAsync()
    {
        JavaItemViewModel? selected = SelectedJava;
        if (selected is null || !selected.HasUpdate || string.IsNullOrWhiteSpace(selected.WingetPackageId))
        {
            return Task.CompletedTask;
        }

        return RunBusyAsync(
            initialStatus: null,
            cancelLog: "視窗已關閉，取消升級 Java",
            failureStatusPrefix: "升級失敗",
            failureLog: "升級選取之 Java 失敗",
            async token =>
            {
                string confirmMessage = BuildUpgradeConfirmationMessage(
                    $"即將透過 winget 升級所選 Java：\n\n• {selected.DisplayName}（{selected.Vendor}）：{selected.DetailedVersion} ➔ {selected.AvailableVersion ?? "最新版本"}\n• 套件識別碼：{selected.WingetPackageId}\n\n是否立即執行升級？");
                UiMessageLevel level = _runtimeHost.IsAnyRunning ? UiMessageLevel.Warning : UiMessageLevel.Question;
                if (!await _dialogs.ConfirmAsync(confirmMessage, "確認升級 Java", level))
                {
                    return;
                }

                await ExecuteWingetUpgradesAsync((JavaItemViewModel[])[selected], token);
            },
            errorDialogTitle: "Java 升級失敗",
            errorDialogPrefix: "升級 Java 失敗",
            logErrorLevel: true);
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
}
