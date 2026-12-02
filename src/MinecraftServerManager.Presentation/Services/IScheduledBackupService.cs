namespace MinecraftServerManager.Presentation.Services;

/// <summary>伺服器排程定時備份服務（僅於伺服器執行且就緒期間計時）</summary>
public interface IScheduledBackupService : IAsyncDisposable
{
    /// <summary>任一伺服器的排程狀態變更或完成排程備份時觸發，參數為伺服器名稱與是否剛完成備份（可能於背景執行緒觸發）</summary>
    public event Action<string, bool>? ScheduleChanged;

    /// <summary>取得指定伺服器下一次排程備份的 UTC 時間；未排程時回傳 null</summary>
    public DateTimeOffset? GetNextScheduledBackupUtc(string serverName);

    /// <summary>依最新伺服器設定重新載入指定伺服器的排程狀態</summary>
    public Task ReloadScheduleAsync(string serverName, CancellationToken cancellationToken = default);
}
