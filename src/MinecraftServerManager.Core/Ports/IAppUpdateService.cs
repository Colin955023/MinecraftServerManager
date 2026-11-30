namespace MinecraftServerManager.Core.Ports;

/// <summary>已通過驗證的發布 ZIP 與其預期 SHA-256</summary>
public sealed record VerifiedUpdate(string FilePath, string Sha256);

/// <summary>應用程式更新安裝服務契約介面</summary>
public interface IAppUpdateService
{
    /// <summary>下載並驗證最新版 ZIP</summary>
    /// <param name="update">檢查更新結果資訊</param>
    /// <param name="progress">下載與驗證進度回報（百分比 0～100、狀態訊息）</param>
    /// <param name="cancellationToken">取消權杖</param>
    /// <returns>驗證通過的 ZIP</returns>
    public Task<VerifiedUpdate> DownloadAndVerifyUpdateAsync(
        UpdateCheckResult update,
        IProgress<(int Percentage, string StatusMessage)>? progress = null,
        CancellationToken cancellationToken = default);

    /// <summary>備份舊檔、解壓縮覆蓋並啟動新版；失敗時還原</summary>
    /// <param name="update">已驗證的 ZIP</param>
    /// <param name="launchReplacement">包裝啟動動作（如先釋放單一執行個體鎖、失敗時取回）</param>
    public void ApplyUpdateAndRestart(VerifiedUpdate update, Action<Action> launchReplacement);

    /// <summary>刪除前次更新的備份與暫存資料夾</summary>
    public void CleanupPreviousUpdateBackup();
}
