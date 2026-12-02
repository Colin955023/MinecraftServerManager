using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Servers;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>管理伺服器頁面：組合清單、生命週期、備份與存放目錄子 ViewModel</summary>
public sealed partial class ManageServerViewModel : PageViewModel
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ManageServerViewModel));

    private readonly IDialogService _dialogs;
    private readonly INotificationService _notifications;
    private readonly IPickerService _pickers;
    private readonly IProgressService _progress;
    private readonly IUiDispatcher _dispatcher;
    private readonly IServerManager _serverManager;
    private readonly IServerBackupService _backupService;
    private readonly IServerUpgradeService _upgradeService;
    private readonly ILoaderCatalogService _loaderCatalog;
    private readonly IServerPropertiesStore _propertiesStore;
    private readonly IServerPlayerConfigStore _playerConfigStore;
    private readonly IServerInspector _serverInspector;
    private readonly IServerRuntimeHost _runtimeHost;
    private readonly ILocalFileSystem _fileSystem;
    private readonly IExternalLauncher _launcher;
    private readonly IJavaRuntimeDetector _javaDetector;
    private readonly IMinecraftJavaRequirementService _javaRequirementService;
    private readonly IJavaInstaller _javaInstaller;
    private readonly Func<IServerRuntime, ServerInitializationWorkflow> _createInitializationWorkflow;
    private readonly Action<string> _navigateCallback;

    public ManageServerViewModel(
        ServerListViewModel list,
        ServerLifecycleViewModel lifecycle,
        ServerBackupViewModel backup,
        ServersRootViewModel serversRoot,
        IServerManager serverManager,
        IServerBackupService backupService,
        IServerUpgradeService upgradeService,
        ILoaderCatalogService loaderCatalog,
        IServerPropertiesStore propertiesStore,
        IServerPlayerConfigStore playerConfigStore,
        IServerInspector serverInspector,
        IServerRuntimeHost runtimeHost,
        ILocalFileSystem fileSystem,
        IExternalLauncher launcher,
        IDialogService dialogs,
        INotificationService notifications,
        IPickerService pickers,
        IProgressService progress,
        IUiDispatcher dispatcher,
        IJavaRuntimeDetector javaDetector,
        IMinecraftJavaRequirementService javaRequirementService,
        IJavaInstaller javaInstaller,
        Func<IServerRuntime, ServerInitializationWorkflow> createInitializationWorkflow,
        Action<string> navigateCallback)
        : base("管理現有伺服器")
    {
        ArgumentNullException.ThrowIfNull(list);
        ArgumentNullException.ThrowIfNull(lifecycle);
        ArgumentNullException.ThrowIfNull(backup);
        ArgumentNullException.ThrowIfNull(serversRoot);
        ArgumentNullException.ThrowIfNull(serverManager);
        ArgumentNullException.ThrowIfNull(backupService);
        ArgumentNullException.ThrowIfNull(upgradeService);
        ArgumentNullException.ThrowIfNull(loaderCatalog);
        ArgumentNullException.ThrowIfNull(propertiesStore);
        ArgumentNullException.ThrowIfNull(playerConfigStore);
        ArgumentNullException.ThrowIfNull(serverInspector);
        ArgumentNullException.ThrowIfNull(runtimeHost);
        ArgumentNullException.ThrowIfNull(fileSystem);
        ArgumentNullException.ThrowIfNull(launcher);
        ArgumentNullException.ThrowIfNull(dialogs);
        ArgumentNullException.ThrowIfNull(notifications);
        ArgumentNullException.ThrowIfNull(pickers);
        ArgumentNullException.ThrowIfNull(progress);
        ArgumentNullException.ThrowIfNull(dispatcher);
        ArgumentNullException.ThrowIfNull(javaDetector);
        ArgumentNullException.ThrowIfNull(javaRequirementService);
        ArgumentNullException.ThrowIfNull(javaInstaller);
        ArgumentNullException.ThrowIfNull(createInitializationWorkflow);
        ArgumentNullException.ThrowIfNull(navigateCallback);

        List = list;
        Lifecycle = lifecycle;
        Backup = backup;
        ServersRoot = serversRoot;
        _serverManager = serverManager;
        _backupService = backupService;
        _upgradeService = upgradeService;
        _loaderCatalog = loaderCatalog;
        _propertiesStore = propertiesStore;
        _playerConfigStore = playerConfigStore;
        _serverInspector = serverInspector;
        _runtimeHost = runtimeHost;
        _fileSystem = fileSystem;
        _launcher = launcher;
        _dialogs = dialogs;
        _notifications = notifications;
        _pickers = pickers;
        _progress = progress;
        _dispatcher = dispatcher;
        _javaDetector = javaDetector;
        _javaRequirementService = javaRequirementService;
        _javaInstaller = javaInstaller;
        _createInitializationWorkflow = createInitializationWorkflow;
        _navigateCallback = navigateCallback;

        List.RegisterDependentCommands(
            ConfigureServerCommand,
            ManagePlayersCommand,
            OpenServerFolderCommand,
            DeleteServerCommand,
            EditServerMemoryCommand,
            UpgradeServerCommand,
            ChangeServerJavaCommand,
            ResetServerJavaCommand,
            RecheckServerCommand);
    }

    /// <summary>伺服器清單與選取狀態</summary>
    public ServerListViewModel List { get; }

    /// <summary>伺服器啟動、停止與監控</summary>
    public ServerLifecycleViewModel Lifecycle { get; }

    /// <summary>伺服器備份與還原</summary>
    public ServerBackupViewModel Backup { get; }

    /// <summary>伺服器存放根目錄變更與遷移</summary>
    public ServersRootViewModel ServersRoot { get; }

    protected override void OnDispose()
    {
        Lifecycle.Dispose();
        List.Dispose();
    }

    private bool HasSelectedServer() => List.HasSelectedServer;

    private bool CanManagePlayers() => List.CanManagePlayers;

    [RelayCommand(CanExecute = nameof(HasSelectedServer))]
    public Task ConfigureServerAsync() => List.RunForSelectedServerAsync(async selected =>
    {
        using var vm = new ServerPropertiesViewModel(_propertiesStore, selected.Name, dialogs: _dialogs);
        if (await _dialogs.ShowServerPropertiesAsync(vm) == true)
        {
            _notifications.Notify($"伺服器「{selected.Name}」屬性設定已更新", NotificationType.Success);
        }
    }, "開啟屬性設定失敗", Logger);

    [RelayCommand(CanExecute = nameof(CanManagePlayers))]
    public Task ManagePlayersAsync() => List.RunForSelectedServerAsync(async selected =>
    {
        if (!_notifications.EnsureServerStopped(List.IsSelectedServerActive, "伺服器正在執行中，請先停止伺服器後再管理玩家設定"))
        {
            return;
        }

        using var vm = new PlayerManagementViewModel(
            serverName: selected.Name,
            serverPath: selected.Path,
            configStore: _playerConfigStore,
            dialogs: _dialogs,
            dispatcher: _dispatcher);

        if (await _dialogs.ShowPlayerManagementAsync(vm) == true)
        {
            _notifications.Notify($"伺服器「{selected.Name}」名單設定已更新", NotificationType.Success);
        }
    }, "開啟玩家名單失敗", Logger);

    [RelayCommand(CanExecute = nameof(HasSelectedServer))]
    public Task OpenServerFolderAsync() => List.RunForSelectedServerAsync(async selected =>
    {
        if (!await _fileSystem.DirectoryExistsAsync(selected.Path))
        {
            _notifications.Notify($"資料夾不存在：{selected.Path}", NotificationType.Warning);
            return;
        }

        _notifications.OpenFolderOrWarn(_launcher, selected.Path);
    }, "開啟資料夾失敗", Logger);

    [RelayCommand(CanExecute = nameof(HasSelectedServer))]
    public Task DeleteServerAsync() => List.RunForSelectedServerAsync(async currentServer =>
    {
        string name = currentServer.Name;
        if (!_notifications.EnsureServerStopped(_runtimeHost, name, "刪除"))
        {
            return;
        }

        string? backupPath = currentServer.BackupPath;

        IReadOnlyList<ServerBackupInfo> backupsToDelete = [];
        if (!string.IsNullOrWhiteSpace(backupPath))
        {
            try
            {
                backupsToDelete = await _backupService.ListBackupsAsync(name, backupPath);
            }
            catch (Exception ex) when (ex is not OperationCanceledException)
            {
                Logger.Warning(ex, "取得伺服器「{Name}」關聯備份清單失敗", name);
            }
        }

        ServerDeleteDecision decision = await _dialogs.ShowServerDeleteConfirmationAsync(name, backupsToDelete.Count);
        if (decision == ServerDeleteDecision.Cancel)
        {
            return;
        }

        // 確認期間伺服器可能已被啟動
        if (!_notifications.EnsureServerStopped(_runtimeHost, name, "刪除"))
        {
            return;
        }

        var result = await _serverManager.DeleteServerAsync(name);
        if (result.Success)
        {
            // 伺服器刪除成功後才刪備份，失敗時保留備份供還原
            int backupFailures = decision == ServerDeleteDecision.DeleteServerAndBackups && backupsToDelete.Count > 0
                ? await DeleteBackupsAsync(name, backupPath!, backupsToDelete)
                : 0;
            if (backupFailures > 0)
            {
                _notifications.Notify($"有 {backupFailures} 個備份檔案無法刪除，請至備份資料夾手動清除", NotificationType.Warning);
            }

            await _runtimeHost.ReleaseIdleRuntimeAsync(name);
            List.RemoveServer(currentServer);
            Logger.Information("伺服器「{Name}」已成功刪除", name);
            _notifications.Notify($"已成功刪除伺服器「{name}」", NotificationType.Success);
        }
        else
        {
            Logger.Warning("刪除伺服器「{Name}」失敗：{Message}", name, result.Message);
            _notifications.Notify($"刪除伺服器失敗：{result.Message}", NotificationType.Error);
        }
    }, "刪除伺服器失敗", Logger);

    /// <summary>逐一刪除備份並回傳失敗數量；超過 3 份時顯示進度</summary>
    private async Task<int> DeleteBackupsAsync(string serverName, string backupPath, IReadOnlyList<ServerBackupInfo> backups)
    {
        const int ProgressThreshold = 3;
        int failures = 0;
        using IOperationProgress? progress = backups.Count > ProgressThreshold
            ? _progress.ShowOperationProgress("刪除備份", $"正在刪除 {backups.Count} 個備份...")
            : null;
        for (int i = 0; i < backups.Count; i++)
        {
            var backup = backups[i];
            progress?.UpdateProgress(i, backups.Count, $"正在刪除備份 {i + 1}／{backups.Count}：{backup.FileName}");
            try
            {
                if (!await _backupService.DeleteBackupAsync(serverName, backup.FileName, backupPath))
                {
                    failures++;
                }
            }
            catch (Exception ex) when (ex is not OperationCanceledException)
            {
                failures++;
                Logger.Warning(ex, "刪除伺服器「{Name}」的備份檔案「{File}」失敗", serverName, backup.FileName);
            }
        }

        Logger.Information("伺服器「{Name}」一併刪除備份：成功 {Succeeded} 個、失敗 {Failed} 個", serverName, backups.Count - failures, failures);
        return failures;
    }

    [RelayCommand(CanExecute = nameof(HasSelectedServer))]
    public Task EditServerMemoryAsync() => List.RunForSelectedServerAsync(async selected =>
    {
        if (await _notifications.GetServerOrWarnAsync(_serverManager, selected.Name) is not { } config)
        {
            return;
        }

        var serverManager = _serverManager;
        var vm = new ServerMemoryViewModel(config, async (max, min) =>
        {
            var res = await serverManager.UpdateServerAsync(config.WithMemory(max, min));
            return res.Success;
        }, notifications: _notifications, systemMemoryMb: Core.Utilities.MemoryHelpers.GetTotalSystemMemoryMb());

        if (await _dialogs.ShowServerMemoryAsync(vm) == true)
        {
            _notifications.Notify($"已更新伺服器「{selected.Name}」記憶體設定", NotificationType.Success);
            await List.RefreshAndSelectServerAsync(selected.Name);
        }
    }, "編輯伺服器記憶體失敗", Logger);

    [RelayCommand(CanExecute = nameof(HasSelectedServer))]
    public Task UpgradeServerAsync() => List.RunForSelectedServerAsync(async selected =>
    {
        if (!_notifications.EnsureServerStopped(_runtimeHost, selected.Name, "升級核心"))
        {
            return;
        }

        if (await _notifications.GetServerOrWarnAsync(_serverManager, selected.Name) is not { } config)
        {
            return;
        }

        if (config.LoaderType is LoaderKind.Unknown)
        {
            _notifications.Notify("無法辨識此伺服器的載入器類型，請先執行「重新偵測伺服器」", NotificationType.Warning);
            return;
        }

        if (string.IsNullOrWhiteSpace(config.BackupPath))
        {
            _notifications.Notify("升級核心前必須先建立安全備份，請先設定外部備份資料夾", "請先設定備份路徑", NotificationType.Warning);
            await Backup.ConfigureBackupSettingsAsync();
            config = await _serverManager.GetServerAsync(selected.Name) ?? config;
            if (string.IsNullOrWhiteSpace(config.BackupPath))
            {
                return;
            }
        }

        using var vm = new UpgradeServerViewModel(
            config,
            _upgradeService,
            _backupService,
            _loaderCatalog,
            _javaRequirementService,
            _javaDetector,
            _runtimeHost,
            _createInitializationWorkflow,
            _dialogs,
            _notifications,
            _progress,
            _dispatcher);

        if (await _dialogs.ShowUpgradeServerAsync(vm) == true && vm.UpgradeSucceeded)
        {
            _notifications.Notify($"伺服器「{selected.Name}」核心升級完成", NotificationType.Success);
            await List.RefreshAndSelectServerAsync(selected.Name);
            if (vm.SupportsModsOrPlugins &&
                await _dialogs.ConfirmAsync(
                    $"伺服器「{selected.Name}」核心升級已完成。\n\n建議前往「模組／外掛」頁面檢查與更新相容版本，是否立即前往？",
                    "前往檢查模組／外掛更新"))
            {
                _navigateCallback(PageKeys.Mods);
            }
        }
    }, "升級伺服器核心失敗", Logger);

    [RelayCommand(CanExecute = nameof(HasSelectedServer))]
    public Task ChangeServerJavaAsync() => List.RunForSelectedServerAsync(async selected =>
    {
        if (!_notifications.EnsureServerStopped(_runtimeHost, selected.Name, "變更 Java 環境"))
        {
            return;
        }

        if (await _notifications.GetServerOrWarnAsync(_serverManager, selected.Name) is not { } config)
        {
            return;
        }

        using var vm = new ManageJavaViewModel(
            _javaDetector,
            _javaRequirementService,
            _javaInstaller,
            config.JavaPath,
            config.MinecraftVersion.Value,
            _fileSystem,
            _dialogs,
            _notifications,
            _pickers,
            _runtimeHost);

        if (await _dialogs.ShowManageJavaAsync(vm) != true || string.IsNullOrWhiteSpace(vm.ResultJavaPath))
        {
            return;
        }

        if (!_notifications.EnsureServerStopped(_runtimeHost, selected.Name, "變更 Java 環境"))
        {
            return;
        }

        var result = await _serverManager.UpdateServerJavaPathAsync(selected.Name, vm.ResultJavaPath);
        if (result.Success)
        {
            Logger.Information("伺服器「{Name}」已變更自訂 Java 路徑：{Path}", selected.Name, vm.ResultJavaPath);
            _notifications.Notify($"已更新伺服器「{selected.Name}」Java 環境", NotificationType.Success);
            await List.RefreshAndSelectServerAsync(selected.Name);
        }
        else
        {
            Logger.Warning("變更伺服器「{Name}」Java 環境失敗：{Message}", selected.Name, result.Message);
            _notifications.Notify($"變更 Java 環境失敗：{result.Message}", NotificationType.Error);
        }
    }, "變更伺服器 Java 環境失敗", Logger);

    [RelayCommand(CanExecute = nameof(HasSelectedServer))]
    public Task ResetServerJavaAsync() => List.RunForSelectedServerAsync(async selected =>
    {
        if (!_notifications.EnsureServerStopped(_runtimeHost, selected.Name, "還原自動偵測 Java"))
        {
            return;
        }

        var result = await _serverManager.UpdateServerJavaPathAsync(selected.Name, string.Empty);
        if (result.Success)
        {
            Logger.Information("伺服器「{Name}」已還原為自動偵測 Java 環境", selected.Name);
            _notifications.Notify($"已將伺服器「{selected.Name}」還原為自動偵測 Java 環境", NotificationType.Success);
            await List.RefreshAndSelectServerAsync(selected.Name);
        }
        else
        {
            Logger.Warning("還原伺服器「{Name}」自動偵測 Java 失敗：{Message}", selected.Name, result.Message);
            _notifications.Notify($"還原自動偵測 Java 失敗：{result.Message}", NotificationType.Error);
        }
    }, "還原伺服器 Java 環境失敗", Logger);

    [RelayCommand(CanExecute = nameof(HasSelectedServer))]
    public Task RecheckServerAsync() => List.RunForSelectedServerAsync(async selected =>
    {
        if (await _notifications.GetServerOrWarnAsync(_serverManager, selected.Name) is not { } config)
        {
            return;
        }

        var inspection = await _serverInspector.InspectAsync(selected.Path);
        if (!inspection.IsCandidate)
        {
            _notifications.Notify("重新偵測失敗：目錄不包含有效的 Minecraft 伺服器檔案", NotificationType.Error);
            return;
        }

        var lk = inspection.LoaderType is LoaderKind.Unknown ? config.LoaderType : inspection.LoaderType;
        var mv = inspection.MinecraftVersion ?? config.MinecraftVersion;
        var updated = config.WithLoader(mv, lk, inspection.LoaderVersion ?? ServerDefaults.UnknownLoaderVersion);

        bool saved = await List.UpdateSelectedServerConfigAsync(
            _ => updated,
            successMessage: string.Empty,
            failureTitle: "重新偵測完成，但更新設定失敗",
            logger: Logger);
        if (!saved)
        {
            return;
        }

        _notifications.Notify($"已重新偵測伺服器：{config.Name.Value}\nMinecraft 版本：{mv.Value}\n載入器類型：{lk}\n載入器版本：{updated.LoaderVersion}", "重新偵測完成", NotificationType.Success);
    }, "伺服器重新偵測失敗", Logger);
}
