using MinecraftServerManager.Domain.Mods;

namespace MinecraftServerManager.Core.Ports;

/// <summary>本機模組目錄掃描與 JAR 詮釋資料抽取介面</summary>
public interface ILocalModScanner
{
    /// <summary>掃描指定目錄下之所有 .jar 與 .jar.disabled 檔案；<paramref name="computeMissingHashes"/> 為 false 時索引未命中者不計算雜湊（索引命中仍帶出）</summary>
    public Task<IReadOnlyList<LocalModInfo>> ScanModsAsync(string modsDirectory, bool computeMissingHashes = true, CancellationToken cancellationToken = default);
}
