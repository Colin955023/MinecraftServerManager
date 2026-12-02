using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;

namespace MinecraftServerManager.Core.Ports;

/// <summary>核心升級進度回報</summary>
public sealed record ServerUpgradeProgressReport(int Percentage, string StageText);

/// <summary>核心升級結果；失敗時若已完成升級前備份，會附帶 <see cref="PreUpgradeBackup"/> 供使用者選擇還原</summary>
public sealed record ServerUpgradeResult(
    bool Success,
    string Message,
    ServerConfig? UpdatedConfig = null,
    ServerBackupInfo? PreUpgradeBackup = null);

/// <summary>同載入器伺服器核心一鍵升級服務</summary>
public interface IServerUpgradeService
{
    /// <summary>將已停止的伺服器升級至指定的 Minecraft 與載入器版本（升級前強制備份，安裝後驗證結構與啟動成功才算完成，失敗自動回復舊核心）</summary>
    public Task<ServerUpgradeResult> UpgradeServerAsync(
        string serverName,
        MinecraftVersion targetMinecraftVersion,
        string targetLoaderVersion,
        Func<ServerConfig, string, CancellationToken, Task<bool>> verifyStartupAsync,
        IProgress<ServerUpgradeProgressReport>? progress = null,
        CancellationToken cancellationToken = default);
}
