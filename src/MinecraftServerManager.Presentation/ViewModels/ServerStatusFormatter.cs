using MinecraftServerManager.Core.Ports;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>伺服器清單的備份狀態、相對時間與記憶體顯示文字</summary>
internal static class ServerStatusFormatter
{
    /// <summary>清單「最後修改」欄的日期時間格式</summary>
    public const string DisplayDateTimeFormat = "yyyy/MM/dd HH:mm";

    /// <summary>將備份摘要與下次排程時間格式化為清單顯示文字</summary>
    public static string FormatBackupStatus(ServerBackupSummary summary, DateTimeOffset now, DateTimeOffset? nextScheduledBackup = null)
    {
        ArgumentNullException.ThrowIfNull(summary);
        string baseText = summary.Status switch
        {
            ServerBackupSummaryStatus.NotConfigured => "未設定外部備份",
            ServerBackupSummaryStatus.DirectoryMissing => "備份資料夾不存在",
            ServerBackupSummaryStatus.NoBackups => "尚無備份",
            ServerBackupSummaryStatus.HasBackups when summary.LatestWriteTime is { } latest =>
                $"{summary.Count} 個備份（{FormatRelativeTime(latest, now)}）",
            ServerBackupSummaryStatus.HasBackups => $"{summary.Count} 個備份",
            _ => "讀取備份失敗",
        };

        if (nextScheduledBackup is { } next)
        {
            return $"{baseText} · {FormatNextBackupCountdown(next, now)}";
        }

        return baseText;
    }

    /// <summary>將下次排程時間格式化為倒數描述</summary>
    public static string FormatNextBackupCountdown(DateTimeOffset nextTime, DateTimeOffset now)
    {
        var remaining = nextTime - now;
        if (remaining <= TimeSpan.FromMinutes(1))
        {
            return "即將排程備份";
        }

        if (remaining.TotalHours < 1)
        {
            return $"{(int)Math.Ceiling(remaining.TotalMinutes)} 分鐘後備份";
        }

        return $"{(int)Math.Round(remaining.TotalHours, MidpointRounding.AwayFromZero)} 小時後備份";
    }

    /// <summary>將時間格式化為相對時間描述</summary>
    public static string FormatRelativeTime(DateTimeOffset timestamp, DateTimeOffset now)
    {
        var span = now - timestamp;
        if (span < TimeSpan.Zero)
        {
            span = TimeSpan.Zero;
        }

        return span.TotalMinutes switch
        {
            < 1 => "剛剛",
            < 60 => $"{(int)span.TotalMinutes} 分鐘前",
            _ => span.TotalHours < 24
                ? $"{(int)span.TotalHours} 小時前"
                : $"{(int)span.TotalDays} 天前"
        };
    }

    internal static string FormatMemoryDisplay(int? minMb, int maxMb) =>
        minMb is { } min && min > 0
            ? $"{min} MB ~ {maxMb} MB"
            : $"{maxMb} MB";
}
