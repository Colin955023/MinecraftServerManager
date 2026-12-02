using MinecraftServerManager.Domain.Servers;

namespace MinecraftServerManager.Core.Ports;

/// <summary>伺服器完整性檢驗結果</summary>
public sealed record ServerIntegrityResult(bool HasMissing, IReadOnlyList<string> MissingFiles);

/// <summary>伺服器關鍵檔案與結構完整性檢驗服務合約</summary>
public interface IServerIntegrityService
{
    /// <summary>檢查伺服器目錄所有重要結構與檔案是否完整</summary>
    public Task<ServerIntegrityResult> CheckImportantFilesAsync(string serverPath, LoaderKind loader, CancellationToken cancellationToken = default);

    /// <summary>檢查備份壓縮檔內是否包含該載入器所有重要伺服器結構與檔案</summary>
    public Task<ServerIntegrityResult> CheckArchiveImportantFilesAsync(string archivePath, LoaderKind loader, CancellationToken cancellationToken = default);
}
