using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Mods;
using MinecraftServerManager.Infrastructure.Servers;
using MinecraftServerManager.Infrastructure.Settings;
using MinecraftServerManager.Presentation.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.TestSupport;

internal static class TestDependencies
{
    /// <summary>建立以 <paramref name="root"/> 為固定伺服器根目錄的設定</summary>
    public static SettingsManager CreateSettings(string root)
    {
        var settings = new SettingsManager(root);
        settings.SetExactServersRootAsync(root).GetAwaiter().GetResult();
        return settings;
    }

    public static PageServices Create(
        string root,
        NoOpUiService? uiService = null,
        IExternalLauncher? launcher = null,
        SettingsManager? settings = null,
        IServerRuntimeHost? runtimeHost = null,
        IRunningServerRegistry? runningServerRegistry = null,
        IJavaRuntimeDetector? javaDetector = null,
        IMinecraftJavaRequirementService? javaRequirementService = null,
        IScheduledBackupService? scheduledBackup = null,
        IServerUpgradeService? upgradeService = null,
        TimeProvider? timeProvider = null)
    {
        Directory.CreateDirectory(root);
        var inspector = new ServerInspector();
        var settingsManager = settings ?? new SettingsManager(root);
        var backupService = new ServerBackupService(root, static () => 10, TimeProvider.System);
        var propertiesStore = new ServerPropertiesStore(root);
        var host = runtimeHost ?? new FakeServerRuntimeHost();
        var ui = uiService ?? NoOpUiService.Instance;
        var liveBackup = TestStopCoordinators.CreateLiveBackup(ui, host, backupService);
        var serverManager = TestServerManagers.Create(root, inspector);
        var modrinthClient = NoOp.Create<IModrinthClient>();
        return new PageServices(
            SettingsManager: settingsManager,
            ServerManager: serverManager,
            BackupService: backupService,
            UpgradeService: upgradeService ?? NoOp.Create<IServerUpgradeService>(),
            RuntimeHost: host,
            StopCoordinator: TestStopCoordinators.Create(ui, host, liveBackup),
            LiveBackup: liveBackup,
            ScheduledBackup: scheduledBackup ?? NoOp.Create<IScheduledBackupService>(),
            StartPreflight: new ServerStartPreflight(ui, ui, ui, settingsManager, backupService, propertiesStore, host),
            RunningServerRegistry: runningServerRegistry ?? NoOp.Create<IRunningServerRegistry>(),
            ServerInspector: inspector,
            LaunchPlanner: new ServerLaunchPlanner(),
            PropertiesStore: propertiesStore,
            PlayerConfigStore: new ServerPlayerConfigStore(),
            DirectorySizeService: new ServerDirectorySizeService(TimeSpan.FromSeconds(60), TimeProvider.System),
            IntegrityService: new ServerIntegrityService(),
            DependencyPlanner: new ModDependencyPlanner(modrinthClient),
            ModListExporter: new ModListExporter(),
            FileSystem: new LocalFileSystem(),
            LogReader: new ServerLogReader(),
            ModFileService: new ModFileService(),
            ServersRootService: new ServersRootService(),
            Dialogs: ui,
            Notifications: ui,
            Pickers: ui,
            Progress: ui,
            Dispatcher: ui,
            JavaDetector: javaDetector ?? new FixedJavaRuntimeDetector(),
            LoaderCatalog: NoOp.Create<ILoaderCatalogService>(),
            ModManager: NoOp.Create<IModManager>(),
            ModrinthClient: modrinthClient,
            UpdateChecker: NoOp.Create<IUpdateCheckerService>(),
            Launcher: launcher ?? new RecordingLauncher(),
            JavaRequirementService: javaRequirementService ?? new FixedJavaRequirementService(),
            JavaInstaller: NoOp.Create<IJavaInstaller>(),
            AppUpdateService: NoOp.Create<IAppUpdateService>(),
            AccentColorService: NoOp.Create<IAccentColorService>(),
            TimeProvider: timeProvider ?? TimeProvider.System);
    }

    public static ManageServerViewModel CreateManagePage(PageServices services, Action<string>? navigate = null) =>
        new PageViewModelFactory(services).CreateManagePage(navigate ?? (static _ => { }));

    public static MainViewModel CreateMainViewModel(PageServices services) => new(
        services.Dialogs,
        services.Notifications,
        services.Dispatcher,
        services.SettingsManager,
        services.Launcher,
        services.FileSystem,
        services.RunningServerRegistry,
        new PageViewModelFactory(services));
}
