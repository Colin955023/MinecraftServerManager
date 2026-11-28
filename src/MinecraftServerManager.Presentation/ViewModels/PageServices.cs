using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.Settings;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>頁面組裝所需的服務集合，僅供組合根與 <see cref="PageViewModelFactory"/> 使用</summary>
public sealed record PageServices(
    ISettingsManager SettingsManager,
    IServerManager ServerManager,
    IServerBackupService BackupService,
    IServerUpgradeService UpgradeService,
    IServerRuntimeHost RuntimeHost,
    ServerStopCoordinator StopCoordinator,
    LiveBackupCoordinator LiveBackup,
    IScheduledBackupService ScheduledBackup,
    ServerStartPreflight StartPreflight,
    IRunningServerRegistry RunningServerRegistry,
    IServerInspector ServerInspector,
    IServerLaunchPlanner LaunchPlanner,
    IServerPropertiesStore PropertiesStore,
    IServerPlayerConfigStore PlayerConfigStore,
    IServerDirectorySizeService DirectorySizeService,
    IServerIntegrityService IntegrityService,
    IModDependencyPlanner DependencyPlanner,
    IModListExporter ModListExporter,
    ILocalFileSystem FileSystem,
    IServerLogReader LogReader,
    IModFileService ModFileService,
    IServersRootService ServersRootService,
    IDialogService Dialogs,
    INotificationService Notifications,
    IPickerService Pickers,
    IProgressService Progress,
    IUiDispatcher Dispatcher,
    IJavaRuntimeDetector JavaDetector,
    ILoaderCatalogService LoaderCatalog,
    IModManager ModManager,
    IModrinthClient ModrinthClient,
    IUpdateCheckerService UpdateChecker,
    IExternalLauncher Launcher,
    IMinecraftJavaRequirementService JavaRequirementService,
    IJavaInstaller JavaInstaller,
    IAppUpdateService AppUpdateService,
    IAccentColorService AccentColorService,
    TimeProvider TimeProvider);
