using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;

namespace MinecraftServerManager.Core.Ports;

/// <summary>模組清單匯出服務契約</summary>
public interface IModListExporter
{
    /// <summary>依指定格式將模組清單寫入檔案；<paramref name="loader"/> 為 Paper 時標題與欄名改用「外掛」</summary>
    public Task ExportAsync(
        IReadOnlyList<ModListExportRow> rows,
        ModListExportFormat format,
        string filePath,
        LoaderKind loader,
        CancellationToken cancellationToken = default);
}
