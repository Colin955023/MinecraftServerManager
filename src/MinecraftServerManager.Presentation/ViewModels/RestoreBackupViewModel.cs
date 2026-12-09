using System.Globalization;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.Collections;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>備份項目展示模型</summary>
public sealed class BackupDisplayItem(string fileName, long sizeBytes, DateTimeOffset createdAt)
{
    public string FileName { get; } = fileName;
    public long SizeBytes { get; } = sizeBytes;
    public long CreatedAtTicks { get; } = createdAt.UtcTicks;
    public string SizeFormatted { get; } = Core.Utilities.UnitFormatter.FormatBytes(sizeBytes);
    public string CreatedAtFormatted { get; } = createdAt.ToLocalTime().ToString("yyyy-MM-dd HH:mm:ss", CultureInfo.InvariantCulture);
}

/// <summary>備份還原與管理對話方塊 ViewModel</summary>
public sealed partial class RestoreBackupViewModel : DialogViewModelBase
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(RestoreBackupViewModel));

    private readonly IDialogService _dialogs;
    private readonly INotificationService _notifications;
    private readonly IProgressService _progress;
    private readonly IServerBackupService _backupService;
    private readonly IServerIntegrityService _integrityService;
    private readonly string _serverName;
    private readonly LoaderKind _loaderType;
    private readonly string _backupDirectory;
    private readonly Func<bool> _isServerRunningCheck;

    public RestoreBackupViewModel(
        IServerBackupService backupService,
        IServerIntegrityService integrityService,
        string serverName,
        LoaderKind loaderType,
        IDialogService dialogs,
        INotificationService notifications,
        IProgressService progress,
        string? backupDirectory,
        Func<bool> isServerRunningCheck)
    {
        ArgumentNullException.ThrowIfNull(backupService);
        ArgumentNullException.ThrowIfNull(integrityService);
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);
        ArgumentNullException.ThrowIfNull(dialogs);
        ArgumentNullException.ThrowIfNull(notifications);
        ArgumentNullException.ThrowIfNull(progress);
        ArgumentNullException.ThrowIfNull(isServerRunningCheck);
        _dialogs = dialogs;
        _notifications = notifications;
        _progress = progress;
        _backupService = backupService;
        _integrityService = integrityService;
        _serverName = serverName;
        _loaderType = loaderType;
        _backupDirectory = backupDirectory ?? string.Empty;
        _isServerRunningCheck = isServerRunningCheck;
        Backups = [];

        _ = RunSafeAsync(RefreshBackupsAsync, "重新整理備份清單", Logger);
    }

    [ObservableProperty]
    [NotifyCanExecuteChangedFor(nameof(RestoreCommand), nameof(DeleteCommand))]
    public partial BackupDisplayItem? SelectedBackup { get; set; }

    /// <summary>還原或刪除進行中；期間鎖定操作避免重複執行</summary>
    [ObservableProperty]
    [NotifyCanExecuteChangedFor(nameof(RestoreCommand), nameof(DeleteCommand), nameof(CancelCommand))]
    public partial bool IsOperating { get; private set; }

    [ObservableProperty]
    public partial string StatusMessage { get; set; } = string.Empty;

    public BulkObservableCollection<BackupDisplayItem> Backups { get; }

    private bool CanOperate => !IsOperating && SelectedBackup is not null;

    private bool CanCancel => !IsOperating;

    public async Task RefreshBackupsAsync()
    {
        StatusMessage = "正在讀取備份清單...";
        try
        {
            var list = await _backupService.ListBackupsAsync(_serverName, _backupDirectory, LifetimeToken);
            if (IsDisposed)
            {
                return;
            }

            var displayItems = list.Select(static b => new BackupDisplayItem(b.FileName, b.SizeBytes, b.CreatedAt));
            Backups.ReplaceAll(displayItems);

            SelectedBackup = Backups.FirstOrDefault();
            StatusMessage = Backups.Count > 0
                ? $"共找到 {Backups.Count} 份備份"
                : "此伺服器目前尚無任何備份檔案";
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "讀取備份清單失敗");
            StatusMessage = $"讀取備份失敗：{ex.Message}";
        }
    }

    [RelayCommand(CanExecute = nameof(CanOperate))]
    public async Task RestoreAsync()
    {
        if (IsOperating)
        {
            return;
        }

        // 取快照：確認對話框期間使用者可能變更選取
        if (SelectedBackup is not { } target)
        {
            StatusMessage = "請先選擇要還原的備份檔案";
            return;
        }

        if (!EnsureStoppedForRestore())
        {
            return;
        }

        IsOperating = true;
        try
        {
            string archivePath = Path.Combine(_backupDirectory, target.FileName);
            ServerIntegrityResult archiveIntegrity = await _integrityService.CheckArchiveImportantFilesAsync(archivePath, _loaderType);
            string confirmMessage = archiveIntegrity.HasMissing
                ? $"警告：備份檔案「{target.FileName}」缺少以下重要伺服器結構或檔案：\n{string.Join("、", archiveIntegrity.MissingFiles)}\n\n還原此備份後伺服器可能無法啟動！仍確定要覆蓋現有伺服器檔案並還原嗎？"
                : $"確定要將備份「{target.FileName}」還原至伺服器「{_serverName}」嗎？\n\n此操作將以備份內容覆蓋現有伺服器檔案，且無法復原。";
            string confirmTitle = archiveIntegrity.HasMissing ? "備份可能缺少重要檔案" : "確認還原備份";

            if (!await _dialogs.ConfirmAsync(
                confirmMessage,
                confirmTitle,
                UiMessageLevel.Warning))
            {
                return;
            }

            // 確認期間伺服器可能已被啟動，送出前再檢查一次
            if (!EnsureStoppedForRestore())
            {
                return;
            }

            await RestoreCoreAsync(target);
        }
        finally
        {
            IsOperating = false;
        }
    }

    [RelayCommand(CanExecute = nameof(CanOperate))]
    public async Task DeleteAsync()
    {
        if (IsOperating)
        {
            return;
        }

        if (SelectedBackup is not { } toDelete)
        {
            StatusMessage = "請先選擇要刪除的備份檔案";
            return;
        }

        IsOperating = true;
        try
        {
            if (await _dialogs.ConfirmAsync(
                $"確定要永久刪除備份檔案「{toDelete.FileName}」嗎？\n此操作無法復原。",
                "確認刪除備份",
                UiMessageLevel.Warning))
            {
                await DeleteCoreAsync(toDelete);
            }
        }
        finally
        {
            IsOperating = false;
        }
    }

    [RelayCommand(CanExecute = nameof(CanCancel))]
    public void Cancel() => Close(false);

    private bool EnsureStoppedForRestore()
    {
        if (_notifications.EnsureServerStopped(_isServerRunningCheck(), "伺服器正在執行中，請先停止伺服器後再還原備份。", "無法還原"))
        {
            return true;
        }

        StatusMessage = "伺服器正在執行中，無法還原備份！請先停止伺服器。";
        return false;
    }

    private async Task RestoreCoreAsync(BackupDisplayItem target)
    {
        StatusMessage = $"正在還原備份「{target.FileName}」...";

        try
        {
            bool success;
            using (var progressDialog = _progress.ShowServerBackupProgress(_serverName, isRestore: true))
            {
                success = await _backupService.RestoreBackupAsync(
                    _serverName,
                    target.FileName,
                    _backupDirectory,
                    progressDialog.Progress);
            }

            if (success)
            {
                _notifications.Notify($"伺服器「{_serverName}」已成功還原備份「{target.FileName}」！", "還原完成", NotificationType.Success);
                Close(true);
            }
            else
            {
                StatusMessage = "還原失敗，伺服器資料未變更";
                await _dialogs.ShowErrorAsync("還原失敗，伺服器檔案未變更。", "還原失敗");
            }
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Error(ex, "還原備份失敗");
            StatusMessage = $"還原失敗：{ex.Message}";
            await _dialogs.ShowErrorAsync($"還原過程發生未預期例外：{ex.Message}", "還原失敗");
        }
    }

    private async Task DeleteCoreAsync(BackupDisplayItem toDelete)
    {
        try
        {
            bool success = await _backupService.DeleteBackupAsync(_serverName, toDelete.FileName, _backupDirectory);
            if (success)
            {
                Backups.Remove(toDelete);
                SelectedBackup = Backups.FirstOrDefault();
                StatusMessage = $"已成功刪除備份：{toDelete.FileName}";
            }
            else
            {
                StatusMessage = "刪除備份失敗";
                _notifications.Notify($"無法刪除備份檔案「{toDelete.FileName}」", "刪除失敗", NotificationType.Warning);
            }
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Error(ex, "刪除備份失敗");
            StatusMessage = $"刪除失敗：{ex.Message}";
            await _dialogs.ShowErrorAsync($"刪除備份失敗：{ex.Message}", "刪除失敗");
        }
    }
}
