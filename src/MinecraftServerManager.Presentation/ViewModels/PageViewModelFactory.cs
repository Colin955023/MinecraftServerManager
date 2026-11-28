using MinecraftServerManager.Core.Ports;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>頁面 ViewModel 工廠</summary>
public sealed class PageViewModelFactory
{
    private readonly PageServices services;

    public PageViewModelFactory(PageServices services)
    {
        ArgumentNullException.ThrowIfNull(services);
        this.services = services;
    }

    /// <summary>公開伺服器執行時期主機，供主導覽列監聽執行中台數</summary>
    public IServerRuntimeHost RuntimeHost => services.RuntimeHost;

    /// <summary>公開更新檢查服務，供啟動時檢查更新而不必建立「關於與設定」頁</summary>
    public IUpdateCheckerService UpdateChecker => services.UpdateChecker;

    /// <summary>建立「建立新伺服器」頁面</summary>
    public CreateServerViewModel CreateCreatePage(Action<string, string?> navigate) => new(
        services.FileSystem,
        services.Dialogs,
        services.Notifications,
        services.Pickers,
        services.Progress,
        services.Dispatcher,
        services.JavaDetector,
        services.ServerManager,
        services.LoaderCatalog,
        systemMemoryMb: Core.Utilities.MemoryHelpers.GetTotalSystemMemoryMb(),
        launcher: services.Launcher,
        navigateCallback: navigate,
        javaRequirementService: services.JavaRequirementService,
        javaInstaller: services.JavaInstaller,
        runtimeHost: services.RuntimeHost,
        createInitializationWorkflow: runtime => new Infrastructure.Servers.ServerInitializationWorkflow(runtime, services.LaunchPlanner));

    /// <summary>建立「管理現有伺服器」頁面及其四個子 ViewModel</summary>
    public ManageServerViewModel CreateManagePage(Action<string> navigate)
    {
        var list = new ServerListViewModel(
            services.SettingsManager,
            services.ServerManager,
            services.BackupService,
            services.ScheduledBackup,
            services.RuntimeHost,
            services.StopCoordinator,
            services.IntegrityService,
            services.DirectorySizeService,
            services.FileSystem,
            services.TimeProvider,
            services.Notifications,
            services.Dispatcher,
            navigate);

        var lifecycle = new ServerLifecycleViewModel(
            services.ServerManager,
            services.RuntimeHost,
            services.StopCoordinator,
            services.StartPreflight,
            services.ServerInspector,
            services.LaunchPlanner,
            services.LogReader,
            services.PropertiesStore,
            services.FileSystem,
            list,
            services.Dialogs,
            services.Notifications,
            services.Dispatcher,
            services.JavaDetector,
            services.JavaRequirementService,
            services.Launcher);

        var backup = new ServerBackupViewModel(
            services.ServerManager,
            services.BackupService,
            services.LiveBackup,
            services.ScheduledBackup,
            services.RuntimeHost,
            services.FileSystem,
            list,
            services.Dialogs,
            services.Notifications,
            services.Pickers,
            services.Progress,
            services.Launcher);

        var serversRoot = new ServersRootViewModel(
            services.SettingsManager,
            services.ServersRootService,
            services.RuntimeHost,
            services.FileSystem,
            list,
            services.Dialogs,
            services.Notifications,
            services.Pickers,
            services.Progress,
            services.Dispatcher);

        return new ManageServerViewModel(
            list,
            lifecycle,
            backup,
            serversRoot,
            services.ServerManager,
            services.BackupService,
            services.UpgradeService,
            services.LoaderCatalog,
            services.PropertiesStore,
            services.PlayerConfigStore,
            services.ServerInspector,
            services.RuntimeHost,
            services.FileSystem,
            services.Launcher,
            services.Dialogs,
            services.Notifications,
            services.Pickers,
            services.Progress,
            services.Dispatcher,
            services.JavaDetector,
            services.JavaRequirementService,
            services.JavaInstaller,
            navigate);
    }

    /// <summary>建立「模組管理」頁面及其共用同一 <see cref="ModsContext"/> 的四個子 ViewModel</summary>
    public ModsViewModel CreateModsPage()
    {
        var context = new ModsContext();
        return new ModsViewModel(
            context,
            new LocalModsViewModel(context, services.ModFileService, services.ModListExporter, services.Dialogs, services.Notifications, services.Pickers, services.Dispatcher, services.ModManager, services.Launcher),
            new OnlineModSearchViewModel(context, services.Notifications, services.ModrinthClient, services.Launcher),
            new ModInstallQueueViewModel(context, services.DependencyPlanner, services.ModFileService, services.Dialogs, services.Notifications, services.Progress, services.ModManager, services.ModrinthClient, services.RuntimeHost),
            new ModUpdateViewModel(context, services.DependencyPlanner, services.ModFileService, services.Dialogs, services.Notifications, services.Progress, services.ModManager, services.ModrinthClient, services.RuntimeHost),
            services.ServerManager,
            services.Notifications);
    }

    /// <summary>建立「關於與設定」頁面</summary>
    public AboutPreferencesViewModel CreateAboutPage(Action<string> onThemeModeChanged, Action onResetWindowSizeRequested) => new(
        services.Dialogs,
        services.Notifications,
        services.Progress,
        services.Dispatcher,
        services.SettingsManager,
        services.StopCoordinator,
        services.UpdateChecker,
        onThemeModeChanged,
        onResetWindowSizeRequested,
        services.Launcher,
        services.AppUpdateService,
        services.AccentColorService);

    /// <summary>建立「管理 Java 環境」對話視窗 ViewModel</summary>
    public ManageJavaViewModel CreateManageJavaViewModel(string currentJavaPath, string minecraftVersion) => new(
        services.JavaDetector,
        services.JavaRequirementService,
        services.JavaInstaller,
        currentJavaPath,
        minecraftVersion,
        services.FileSystem,
        services.Dialogs,
        services.Notifications,
        services.Pickers,
        services.RuntimeHost);

    /// <summary>建立匯入伺服器對話方塊 ViewModel</summary>
    public ImportServerViewModel CreateImportServerDialog() => new(services.ServerManager, services.Dialogs, services.Pickers, services.Progress);
}
