using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Servers;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>子對話方塊 ViewModel 具象工廠；由組合／頁面工廠展開個別服務注入（不持有 PageServices，遵守 A31）</summary>
public sealed class ServerDialogFactory : IServerDialogFactory
{
    private readonly IServerManager _serverManager;
    private readonly IServerBackupService _backupService;
    private readonly IServerUpgradeService _upgradeService;
    private readonly IServerIntegrityService _integrityService;
    private readonly ILoaderCatalogService _loaderCatalog;
    private readonly IServerPropertiesStore _propertiesStore;
    private readonly IServerPlayerConfigStore _playerConfigStore;
    private readonly IServerLogReader _logReader;
    private readonly IServerRuntimeHost _runtimeHost;
    private readonly ServerStopCoordinator _stopCoordinator;
    private readonly ILocalFileSystem _fileSystem;
    private readonly IExternalLauncher _launcher;
    private readonly IJavaRuntimeDetector _javaDetector;
    private readonly IMinecraftJavaRequirementService _javaRequirementService;
    private readonly IJavaInstaller _javaInstaller;
    private readonly IDialogService _dialogs;
    private readonly INotificationService _notifications;
    private readonly IPickerService _pickers;
    private readonly IProgressService _progress;
    private readonly IUiDispatcher _dispatcher;
    private readonly Func<IServerRuntime, ServerInitializationWorkflow> _createInitializationWorkflow;

    public ServerDialogFactory(
        IServerManager serverManager,
        IServerBackupService backupService,
        IServerUpgradeService upgradeService,
        IServerIntegrityService integrityService,
        ILoaderCatalogService loaderCatalog,
        IServerPropertiesStore propertiesStore,
        IServerPlayerConfigStore playerConfigStore,
        IServerLogReader logReader,
        IServerRuntimeHost runtimeHost,
        ServerStopCoordinator stopCoordinator,
        ILocalFileSystem fileSystem,
        IExternalLauncher launcher,
        IJavaRuntimeDetector javaDetector,
        IMinecraftJavaRequirementService javaRequirementService,
        IJavaInstaller javaInstaller,
        IDialogService dialogs,
        INotificationService notifications,
        IPickerService pickers,
        IProgressService progress,
        IUiDispatcher dispatcher,
        Func<IServerRuntime, ServerInitializationWorkflow> createInitializationWorkflow)
    {
        ArgumentNullException.ThrowIfNull(serverManager);
        ArgumentNullException.ThrowIfNull(backupService);
        ArgumentNullException.ThrowIfNull(upgradeService);
        ArgumentNullException.ThrowIfNull(integrityService);
        ArgumentNullException.ThrowIfNull(loaderCatalog);
        ArgumentNullException.ThrowIfNull(propertiesStore);
        ArgumentNullException.ThrowIfNull(playerConfigStore);
        ArgumentNullException.ThrowIfNull(logReader);
        ArgumentNullException.ThrowIfNull(runtimeHost);
        ArgumentNullException.ThrowIfNull(stopCoordinator);
        ArgumentNullException.ThrowIfNull(fileSystem);
        ArgumentNullException.ThrowIfNull(launcher);
        ArgumentNullException.ThrowIfNull(javaDetector);
        ArgumentNullException.ThrowIfNull(javaRequirementService);
        ArgumentNullException.ThrowIfNull(javaInstaller);
        ArgumentNullException.ThrowIfNull(dialogs);
        ArgumentNullException.ThrowIfNull(notifications);
        ArgumentNullException.ThrowIfNull(pickers);
        ArgumentNullException.ThrowIfNull(progress);
        ArgumentNullException.ThrowIfNull(dispatcher);
        ArgumentNullException.ThrowIfNull(createInitializationWorkflow);

        _serverManager = serverManager;
        _backupService = backupService;
        _upgradeService = upgradeService;
        _integrityService = integrityService;
        _loaderCatalog = loaderCatalog;
        _propertiesStore = propertiesStore;
        _playerConfigStore = playerConfigStore;
        _logReader = logReader;
        _runtimeHost = runtimeHost;
        _stopCoordinator = stopCoordinator;
        _fileSystem = fileSystem;
        _launcher = launcher;
        _javaDetector = javaDetector;
        _javaRequirementService = javaRequirementService;
        _javaInstaller = javaInstaller;
        _dialogs = dialogs;
        _notifications = notifications;
        _pickers = pickers;
        _progress = progress;
        _dispatcher = dispatcher;
        _createInitializationWorkflow = createInitializationWorkflow;
    }

    public ServerPropertiesViewModel CreateProperties(string serverName) =>
        new(_propertiesStore, serverName, _dialogs, _dispatcher);

    public PlayerManagementViewModel CreatePlayerManagement(string serverName, string serverPath) =>
        new(serverName, serverPath, _playerConfigStore, _dialogs, _dispatcher);

    public UpgradeServerViewModel CreateUpgrade(ServerConfig config) =>
        new(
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

    public ManageJavaViewModel CreateManageJava(string currentJavaPath = "", string minecraftVersion = "") =>
        new(
            _javaDetector,
            _javaRequirementService,
            _javaInstaller,
            currentJavaPath,
            minecraftVersion,
            _fileSystem,
            _dialogs,
            _notifications,
            _pickers,
            _runtimeHost);

    public ServerMonitorViewModel CreateMonitor(
        IServerRuntime runtime,
        string serverName,
        string serverPath,
        string mcVersion,
        Func<Task> startRequestHandler) =>
        new(
            runtime,
            _logReader,
            _propertiesStore,
            serverName,
            _dialogs,
            _notifications,
            _dispatcher,
            serverPath,
            mcVersion,
            _stopCoordinator,
            startRequestHandler,
            _fileSystem,
            _launcher);

    public ServerInitializationViewModel CreateInitialization(
        IServerRuntime runtime,
        ServerConfig config,
        string javaExecutablePath,
        InitializationPurpose purpose = InitializationPurpose.InitialSetup) =>
        new(
            runtime,
            _createInitializationWorkflow(runtime),
            config,
            javaExecutablePath,
            _dispatcher,
            purpose);

    public BackupSettingsViewModel CreateBackupSettings(ServerConfig config, Func<string, int, Task<bool>> saveCallback) =>
        new(config, _backupService, _fileSystem, _pickers, saveCallback);

    public RestoreBackupViewModel CreateRestoreBackup(
        string serverName,
        LoaderKind loaderType,
        string? backupDirectory,
        Func<bool> isServerRunningCheck) =>
        new(
            _backupService,
            _integrityService,
            serverName,
            loaderType,
            _dialogs,
            _notifications,
            _progress,
            backupDirectory,
            isServerRunningCheck);

    public ImportServerViewModel CreateImportServer() =>
        new(_serverManager, _dialogs, _pickers, _progress);

    public ServerMemoryViewModel CreateServerMemory(
        ServerConfig config,
        Func<int, int?, Task<bool>> saveCallback,
        long systemMemoryMb) =>
        new(config, saveCallback, _notifications, systemMemoryMb);

    public JvmArgsViewModel CreateJvmArgs(
        int? javaMajor,
        int memoryMaxMb,
        LoaderKind loaderType = LoaderKind.Unknown,
        IEnumerable<string>? existingArgs = null) =>
        new(javaMajor, memoryMaxMb, loaderType, existingArgs);
}
