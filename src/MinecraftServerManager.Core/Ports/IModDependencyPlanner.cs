using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;

namespace MinecraftServerManager.Core.Ports;

/// <summary>模組版本相容性與相依性評估規劃介面</summary>
public interface IModDependencyPlanner
{
    /// <summary>僅評估伺服器端、載入器與 Minecraft 版本相容性，不檢查已安裝模組</summary>
    public IReadOnlyList<string> EvaluateEnvironment(
        OnlineModVersion targetVersion,
        string serverMinecraftVersion,
        LoaderKind serverLoader,
        string? serverSide = null);

    /// <summary>建立可供相容性評估與相依解析共用的唯讀已安裝模組快照</summary>
    public InstalledModSnapshot CreateInstalledSnapshot(IReadOnlyList<LocalModInfo> installedMods);

    /// <summary>評估目標模組版本在目前伺服器環境之相容性與相依性狀態</summary>
    public OnlineModCompatibilityReport EvaluateCompatibility(
        OnlineModVersion targetVersion,
        string serverMinecraftVersion,
        LoaderKind serverLoader,
        InstalledModSnapshot installedSnapshot,
        string? serverSide = null);

    /// <summary>遞迴解析必要相依（upgradeInstalled=false 時已安裝者不升級）；<paramref name="rootProjectId"/> 為發起解析的模組，避免循環相依回頭安裝自身</summary>
    public Task<IReadOnlyList<ModDependencyPlanItem>> ResolveDependenciesRecursivelyAsync(
        IReadOnlyList<OnlineModDependency> initialDependencies,
        string serverMinecraftVersion,
        LoaderKind serverLoader,
        InstalledModSnapshot installedSnapshot,
        string? rootProjectId = null,
        int maxDepth = 5,
        int maxItems = 20,
        bool upgradeInstalled = true,
        CancellationToken cancellationToken = default);
}
