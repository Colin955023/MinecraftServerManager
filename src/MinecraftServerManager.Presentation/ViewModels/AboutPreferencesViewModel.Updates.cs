using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

public sealed partial class AboutPreferencesViewModel
{
    [RelayCommand]
    private async Task CheckForUpdatesAsync(CancellationToken cancellationToken = default)
    {
        try
        {
            var result = await _updateChecker.CheckForUpdateAsync(cancellationToken);
            if (result.HasUpdate)
            {
                await HandleUpdateResultAsync(result, cancellationToken);
            }
            else
            {
                _notifications.Notify($"目前已是最新版本（v{result.CurrentVersion}）", NotificationType.Info);
            }
        }
        catch (OperationCanceledException)
        {
            Logger.Information("檢查更新已取消");
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "檢查更新失敗");
            _notifications.Notify($"檢查更新失敗：{ex.Message}", NotificationType.Error);
        }
    }

    /// <summary>處理檢查更新結果：提示使用者更新，確認後下載 ZIP、停止伺服器、更新並重新啟動；同時僅允許一個更新流程</summary>
    public async Task HandleUpdateResultAsync(UpdateCheckResult result, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(result);
        if (Interlocked.Exchange(ref _updateInProgress, 1) == 1)
        {
            Logger.Information("更新流程進行中，忽略重複要求");
            return;
        }

        try
        {
            await RunUpdateAsync(result, cancellationToken);
        }
        finally
        {
            Volatile.Write(ref _updateInProgress, 0);
        }
    }

    private async Task RunUpdateAsync(UpdateCheckResult result, CancellationToken cancellationToken)
    {
        string cleanedNotes = CleanReleaseNotes(result.ReleaseNotes);
        bool confirm = await _dialogs.ConfirmAsync(
            $"發現新版本 {result.LatestVersion}（目前版本：{result.CurrentVersion}）！\n\n更新內容：\n{cleanedNotes}\n\n是否立即更新主程式？",
            "發現新版本",
            UiMessageLevel.Question);

        if (!confirm)
        {
            // 否：本次取消，下次重新啟動時仍會再次詢問
            return;
        }

        if (string.IsNullOrWhiteSpace(result.DownloadUrl))
        {
            bool openWeb = await _dialogs.ConfirmAsync(
                "目前發布版本不支援直接自動安裝，是否前往 GitHub 發布頁面手動下載？",
                "手動下載更新",
                UiMessageLevel.Information);
            if (openWeb)
            {
                OpenUrl(result.ReleasePageUrl);
            }

            return;
        }

        try
        {
            VerifiedUpdate verifiedUpdate;
            using (var progressDialog = _progress.ShowOperationProgress("主程式自動更新", "準備下載更新檔案..."))
            {
                var progress = progressDialog.CreateProgress();

                verifiedUpdate = await _appUpdateService.DownloadAndVerifyUpdateAsync(result, progress, cancellationToken);

                progressDialog.UpdateProgress(100, 100, "驗證成功，準備套用更新...");
            }

            if (!await _stopCoordinator.StopAllForShutdownAsync())
            {
                _notifications.Notify("已取消更新：伺服器仍在執行中", NotificationType.Info);
                return;
            }

            // 先儲存設定並於覆蓋安裝目錄檔案前先釋放單一執行個體鎖，避免替換 WindowsAppRuntime.dll 後呼叫 WinRT API 觸發 FastFail；失敗時於還原後取回鎖
            await FlushPendingSaveAsync();
            await _dispatcher.RunWithReleasedSingleInstanceAsync(
                () => Task.Run(() => _appUpdateService.ApplyUpdateAndRestart(verifiedUpdate), cancellationToken));
            _dispatcher.ShutdownApplication(0);
        }
        catch (OperationCanceledException)
        {
            Logger.Information("使用者取消主程式更新");
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "主程式更新流程失敗");
            bool fallback = await _dialogs.ConfirmAsync(
                $"更新主程式失敗：{ex.Message}\n\n是否改為前往 GitHub 手動下載最新版本？",
                "更新失敗",
                UiMessageLevel.Error);
            if (fallback)
            {
                OpenUrl(result.ReleasePageUrl);
            }
        }
    }

    public static string CleanReleaseNotes(string? notes)
    {
        if (string.IsNullOrWhiteSpace(notes))
        {
            return "（無更新紀錄）";
        }

        var keptLines = new List<string>();

        foreach (var lineSpan in notes.AsSpan().EnumerateLines())
        {
            var trimmed = lineSpan.Trim();
            if (trimmed.Contains("===", StringComparison.Ordinal))
            {
                continue;
            }

            keptLines.Add(lineSpan.ToString());
        }

        int start = 0;
        while (start < keptLines.Count && string.IsNullOrWhiteSpace(keptLines[start]))
        {
            start++;
        }

        int end = keptLines.Count - 1;
        while (end >= start && string.IsNullOrWhiteSpace(keptLines[end]))
        {
            end--;
        }

        if (start > end)
        {
            return "（無更新紀錄）";
        }

        var trimmedLines = keptLines.GetRange(start, Math.Min(end - start + 1, 15));
        if (end - start + 1 > 15)
        {
            trimmedLines.Add("...（完整內容請檢視發行頁面）");
        }

        return string.Join(Environment.NewLine, trimmedLines);
    }
}
