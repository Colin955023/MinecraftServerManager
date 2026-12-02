namespace MinecraftServerManager.Core.Ports;

/// <summary>單一 Java 執行環境之 winget 更新檢查狀態</summary>
public enum JavaWingetUpdateState
{
    NotChecked,
    NotManagedByWinget,
    UpToDate,
    UpdateAvailable,
    CheckFailed,
}

/// <summary>單一 Java 執行環境之 winget 更新檢查結果</summary>
public sealed record JavaUpdateCheckItem(
    string ExecutablePath,
    JavaWingetUpdateState State,
    string? WingetPackageId = null,
    string? InstalledWingetVersion = null,
    string? AvailableVersion = null,
    string? ErrorMessage = null);

/// <summary>Java 自動安裝器介面</summary>
public interface IJavaInstaller
{
    /// <summary>透過 winget 安裝指定主要版本的 Java</summary>
    public Task<ProcessExitResult> InstallWithWingetAsync(
        int majorVersion,
        CancellationToken cancellationToken = default);

    /// <summary>透過 winget 查詢指定 Java 清單是否有可用更新</summary>
    public Task<IReadOnlyList<JavaUpdateCheckItem>> CheckUpdatesWithWingetAsync(
        IReadOnlyList<JavaRuntimeInfo> runtimes,
        CancellationToken cancellationToken = default);

    /// <summary>透過 winget 升級指定套件識別碼之 JDK（winget upgrade --id {packageId}）</summary>
    public Task<ProcessExitResult> UpgradeWithWingetAsync(
        string packageId,
        CancellationToken cancellationToken = default);
}
