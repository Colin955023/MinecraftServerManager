using MinecraftServerManager.Domain.Servers;

namespace MinecraftServerManager.Core.Ports;

/// <summary>呈現層使用之模組／外掛檔案路徑解析、暫存清理與下載來源判定介面</summary>
public interface IModFileService
{
    /// <summary>下載網址是否為官方 Modrinth CDN</summary>
    public bool IsOfficialModrinthSource(string? url);

    /// <summary>清理伺服器模組或外掛目錄下的安裝暫存資料</summary>
    public Task CleanupStagingDirectoryAsync(
        string serverPath,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default);

    /// <summary>確保伺服器模組或外掛目錄存在並回傳其路徑</summary>
    public Task<string> EnsureModsDirectoryAsync(
        string serverPath,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default);

    /// <summary>解析模組或外掛實體檔案路徑（含停用檔），找不到時回傳模組或外掛目錄</summary>
    public Task<string> ResolveModFilePathAsync(
        string serverPath,
        string fileName,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default);

    /// <summary>於伺服器目錄邊界內刪除指定模組或外掛檔案及其停用檔</summary>
    public Task DeleteModFileVariantsAsync(
        string serverPath,
        string fileName,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default);
}
