using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;

namespace MinecraftServerManager.Core.Ports;

/// <summary>模組／外掛管理外觀服務介面</summary>
public interface IModManager
{
    /// <summary>取得指定伺服器的模組或外掛清單；僅顯示清單時 <paramref name="computeMissingHashes"/> 傳 false 略過冷掃描雜湊</summary>
    public Task<IReadOnlyList<LocalModInfo>> GetModsAsync(
        string serverDirectory,
        bool includeDisabled = true,
        LoaderKind loader = LoaderKind.Unknown,
        bool computeMissingHashes = true,
        CancellationToken cancellationToken = default);

    /// <summary>切換模組或外掛啟用或停用狀態</summary>
    public Task<LocalModMutationResult> SetModStateAsync(
        string serverDirectory,
        string modId,
        bool enable,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default);

    /// <summary>刪除指定模組或外掛</summary>
    public Task<LocalModMutationResult> DeleteModsAsync(
        string serverDirectory,
        IReadOnlyList<string> modIds,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default);

    /// <summary>匯入外部本機模組或外掛檔案</summary>
    public Task<LocalModMutationResult> ImportModAsync(
        string serverDirectory,
        string sourceFilePath,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default);

    /// <summary>下載並安裝線上模組或外掛</summary>
    public Task<ModFileOperationResult> InstallOnlineModAsync(
        string serverDirectory,
        string downloadUrl,
        string fileName,
        string? expectedHash = null,
        string? hashAlgorithm = null,
        IProgress<int>? progress = null,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default);
}
