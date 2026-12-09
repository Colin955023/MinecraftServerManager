using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>伺服器管理與建立流程所開啟之子對話方塊 ViewModel 工廠介面</summary>
public interface IServerDialogFactory
{
    public ServerPropertiesViewModel CreateProperties(string serverName);

    public PlayerManagementViewModel CreatePlayerManagement(string serverName, string serverPath);

    public UpgradeServerViewModel CreateUpgrade(ServerConfig config);

    public ManageJavaViewModel CreateManageJava(string currentJavaPath = "", string minecraftVersion = "");

    public ServerMonitorViewModel CreateMonitor(
        IServerRuntime runtime,
        string serverName,
        string serverPath,
        string mcVersion,
        Func<Task> startRequestHandler);

    public ServerInitializationViewModel CreateInitialization(
        IServerRuntime runtime,
        ServerConfig config,
        string javaExecutablePath,
        InitializationPurpose purpose = InitializationPurpose.InitialSetup);

    public BackupSettingsViewModel CreateBackupSettings(ServerConfig config, Func<string, int, Task<bool>> saveCallback);

    public RestoreBackupViewModel CreateRestoreBackup(
        string serverName,
        LoaderKind loaderType,
        string? backupDirectory,
        Func<bool> isServerRunningCheck);

    public ImportServerViewModel CreateImportServer();

    public ServerMemoryViewModel CreateServerMemory(
        ServerConfig config,
        Func<int, int?, Task<bool>> saveCallback,
        long systemMemoryMb);

    public JvmArgsViewModel CreateJvmArgs(
        int? javaMajor,
        int memoryMaxMb,
        LoaderKind loaderType = LoaderKind.Unknown,
        IEnumerable<string>? existingArgs = null);
}
