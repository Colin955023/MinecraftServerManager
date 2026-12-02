using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>伺服器管理頁：建立備份、還原備份與外部備份資料夾設定</summary>
public sealed partial class ServerBackupViewModel : ViewModelBase
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ServerBackupViewModel));

    private readonly IDialogService _dialogs;
    private readonly INotificationService _notifications;
    private readonly IPickerService _pickers;
    private readonly IProgressService _progress;
    private readonly IServerManager _serverManager;
    private readonly IServerBackupService _backupService;
    private readonly LiveBackupCoordinator _liveBackup;
    private readonly IScheduledBackupService _scheduledBackup;
    private readonly IServerRuntimeHost _runtimeHost;
    private readonly IServerIntegrityService _integrityService;
    private readonly ILocalFileSystem _fileSystem;
    private readonly IExternalLauncher _launcher;
    private readonly ServerListViewModel _list;

    public ServerBackupViewModel(
        IServerManager serverManager,
        IServerBackupService backupService,
        LiveBackupCoordinator liveBackup,
        IScheduledBackupService scheduledBackup,
        IServerRuntimeHost runtimeHost,
        IServerIntegrityService integrityService,
        ILocalFileSystem fileSystem,
        ServerListViewModel list,
        IDialogService dialogs,
        INotificationService notifications,
        IPickerService pickers,
        IProgressService progress,
        IExternalLauncher launcher)
    {
        ArgumentNullException.ThrowIfNull(launcher);
        ArgumentNullException.ThrowIfNull(dialogs);
        ArgumentNullException.ThrowIfNull(notifications);
        ArgumentNullException.ThrowIfNull(pickers);
        ArgumentNullException.ThrowIfNull(progress);
        ArgumentNullException.ThrowIfNull(serverManager);
        ArgumentNullException.ThrowIfNull(backupService);
        ArgumentNullException.ThrowIfNull(liveBackup);
        ArgumentNullException.ThrowIfNull(scheduledBackup);
        ArgumentNullException.ThrowIfNull(runtimeHost);
        ArgumentNullException.ThrowIfNull(integrityService);
        ArgumentNullException.ThrowIfNull(fileSystem);
        ArgumentNullException.ThrowIfNull(list);

        _dialogs = dialogs;
        _notifications = notifications;
        _pickers = pickers;
        _progress = progress;
        _serverManager = serverManager;
        _backupService = backupService;
        _liveBackup = liveBackup;
        _scheduledBackup = scheduledBackup;
        _runtimeHost = runtimeHost;
        _integrityService = integrityService;
        _fileSystem = fileSystem;
        _launcher = launcher;
        _list = list;
        _list.RegisterDependentCommands(BackupServerCommand, RestoreBackupCommand, OpenBackupFolderCommand, ConfigureBackupSettingsCommand);
    }

    private bool HasSelectedServer() => _list.HasSelectedServer;

    [RelayCommand(CanExecute = nameof(HasSelectedServer))]
    public Task BackupServerAsync() => _list.RunForSelectedServerAsync(async selected =>
    {
        string serverName = selected.Name;

        if (_liveBackup.IsBackingUp(serverName))
        {
            _notifications.Notify($"伺服器「{serverName}」正在備份中，請稍候", NotificationType.Info);
            return;
        }

        if (_runtimeHost.IsRunning(serverName) && !CanBackupWhileRunning(selected))
        {
            return;
        }

        if (string.IsNullOrWhiteSpace(selected.BackupPath))
        {
            _notifications.Notify("伺服器尚未設定外部備份資料夾，請先設定儲存位置", "請設定備份路徑", NotificationType.Warning);
            await ConfigureBackupSettingsAsync();
            selected = _list.SelectedServer ?? selected;
            if (string.IsNullOrWhiteSpace(selected.BackupPath))
            {
                return;
            }
        }

        string destinationDir = selected.BackupPath;
        if (await _backupService.ValidateBackupDestinationAsync(destinationDir) is { } boundaryViolation)
        {
            _notifications.Notify(boundaryViolation, "備份路徑無效，請重新設定", NotificationType.Warning);
            await ConfigureBackupSettingsAsync();
            selected = _list.SelectedServer ?? selected;
            if (string.IsNullOrWhiteSpace(selected.BackupPath) || await _backupService.ValidateBackupDestinationAsync(selected.BackupPath) is not null)
            {
                return;
            }

            destinationDir = selected.BackupPath;
        }

        string destinationPath;
        try
        {
            destinationPath = await _backupService.PrepareBackupFilePathAsync(serverName, destinationDir);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Error(ex, "建立備份目錄失敗");
            _notifications.Notify($"建立備份目錄失敗：{ex.Message}", NotificationType.Error);
            return;
        }

        if (_runtimeHost.IsRunning(serverName) &&
            !await _dialogs.ConfirmAsync(
                $"伺服器「{serverName}」執行中，將暫停自動存檔進行備份，完成後自動恢復。\n\n是否繼續？",
                "執行中備份"))
        {
            return;
        }

        LoaderKind loader = LoaderKinds.ParseOrDefault(selected.Loader);
        if (!string.IsNullOrWhiteSpace(selected.Path))
        {
            ServerIntegrityResult sourceIntegrity = await _integrityService.CheckImportantFilesAsync(selected.Path, loader);
            if (sourceIntegrity.HasMissing &&
                !await _dialogs.ConfirmAsync(
                    $"目前伺服器「{serverName}」缺少以下重要檔案或結構：\n{string.Join("、", sourceIntegrity.MissingFiles)}\n\n建立的備份也將不完整，是否仍要繼續建立備份？",
                    "伺服器結構不完整",
                    UiMessageLevel.Warning))
            {
                return;
            }
        }

        try
        {
            ServerBackupResult result;
            using (var progressDialog = _progress.ShowServerBackupProgress(serverName))
            {
                result = await _liveBackup.CreateBackupAsync(serverName, destinationPath, progressDialog.Progress);
            }

            ServerBackupInfo backup = result.Backup;
            Logger.Information("伺服器「{Name}」備份建立成功：{File}", serverName, backup.FullPath);
            if (result.SkippedFiles.Count == 0)
            {
                _notifications.Notify($"已成功建立伺服器「{serverName}」備份：{backup.FileName}", NotificationType.Success);
            }
            else
            {
                Logger.Warning("伺服器「{Name}」備份略過 {Count} 個使用中的檔案：{Files}", serverName, result.SkippedFiles.Count, string.Join(", ", result.SkippedFiles));
                ServerIntegrityResult archiveIntegrity = await _integrityService.CheckArchiveImportantFilesAsync(backup.FullPath, loader);
                if (archiveIntegrity.HasMissing)
                {
                    Logger.Warning("伺服器「{Name}」備份檔 {File} 缺少重要結構或檔案：{Missing}", serverName, backup.FileName, string.Join("、", archiveIntegrity.MissingFiles));
                    _notifications.Notify(
                        $"已建立伺服器「{serverName}」備份：{backup.FileName}，但有 {result.SkippedFiles.Count} 個使用中的檔案被略過，且備份缺少重要檔案：{string.Join("、", archiveIntegrity.MissingFiles)}",
                        "備份可能不完整",
                        NotificationType.Warning);
                }
                else
                {
                    _notifications.Notify($"已建立伺服器「{serverName}」備份：{backup.FileName}，已略過 {result.SkippedFiles.Count} 個使用中的檔案（清單見日誌）", NotificationType.Warning);
                }
            }

            await _list.RefreshServersAsync();
        }
        catch (OperationCanceledException)
        {
            Logger.Information("使用者取消了伺服器「{Name}」的備份操作", serverName);
            _notifications.Notify($"已取消備份「{serverName}」", NotificationType.Info);
        }
    }, "備份伺服器失敗", Logger);

    /// <summary>執行中備份前置條件：未在停止中且已就緒</summary>
    private bool CanBackupWhileRunning(ServerRowItem selected)
    {
        if (selected.IsStopping)
        {
            _notifications.Notify($"伺服器「{selected.Name}」正在停止，請待停止後再備份", NotificationType.Warning);
            return false;
        }

        if (!_runtimeHost.GetRuntime(selected.Name).IsReady)
        {
            _notifications.Notify($"伺服器「{selected.Name}」尚在啟動中，請待就緒後再備份", NotificationType.Warning);
            return false;
        }

        return true;
    }

    [RelayCommand(CanExecute = nameof(HasSelectedServer))]
    public Task RestoreBackupAsync() => _list.RunForSelectedServerAsync(async selected =>
    {
        string serverName = selected.Name;

        using var vm = new RestoreBackupViewModel(
            _backupService,
            _integrityService,
            serverName,
            LoaderKinds.ParseOrDefault(selected.Loader),
            _dialogs,
            _notifications,
            _progress,
            selected.BackupPath,
            // 每次還原前即時查詢，避免對話框開啟期間伺服器已啟動仍誤判為停止
            isServerRunningCheck: () => _runtimeHost.IsRunning(serverName));
        if (await _dialogs.ShowRestoreBackupAsync(vm) == true)
        {
            Logger.Information("伺服器「{Name}」備份已成功還原", serverName);
            await _list.RefreshAndSelectServerAsync(serverName);
        }
    }, "還原備份失敗", Logger);

    [RelayCommand(CanExecute = nameof(HasSelectedServer))]
    public Task OpenBackupFolderAsync() => _list.RunForSelectedServerAsync(async selected =>
    {
        string? backupFolder = selected.BackupPath;
        if (string.IsNullOrWhiteSpace(backupFolder) || !await _fileSystem.DirectoryExistsAsync(backupFolder))
        {
            bool isConfigured = !string.IsNullOrWhiteSpace(backupFolder);
            string message = isConfigured
                ? $"伺服器「{selected.Name}」的備份資料夾不存在：\n{backupFolder}\n\n是否要重新設定外部備份資料夾？"
                : $"伺服器「{selected.Name}」尚未設定自訂備份路徑。\n\n是否要立即設定外部備份資料夾？";
            if (await _dialogs.ConfirmAsync(message, isConfigured ? "備份資料夾不存在" : "尚未設定備份資料夾"))
            {
                await ConfigureBackupSettingsAsync();
            }

            return;
        }

        _notifications.OpenFolderOrWarn(_launcher, backupFolder);
    }, "開啟備份資料夾失敗", Logger);

    [RelayCommand(CanExecute = nameof(HasSelectedServer))]
    public Task ConfigureBackupSettingsAsync() => _list.RunForSelectedServerAsync(async selected =>
    {
        if (await _notifications.GetServerOrWarnAsync(_serverManager, selected.Name) is not { } config)
        {
            return;
        }

        var vm = new BackupSettingsViewModel(
            config,
            _backupService,
            _fileSystem,
            _pickers,
            async (backupPath, intervalHours) =>
            {
                var updated = config.WithBackupPath(backupPath).WithBackupInterval(intervalHours);
                var result = await _serverManager.UpdateServerAsync(updated);
                return result.Success;
            });

        if (await _dialogs.ShowBackupSettingsAsync(vm) == true)
        {
            await _scheduledBackup.ReloadScheduleAsync(selected.Name);
            _notifications.Notify($"已更新伺服器「{selected.Name}」備份設定", NotificationType.Success);
            await _list.RefreshAndSelectServerAsync(selected.Name);
        }
    }, "更新備份設定失敗", Logger);
}
