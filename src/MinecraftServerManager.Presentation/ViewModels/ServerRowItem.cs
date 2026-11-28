using CommunityToolkit.Mvvm.ComponentModel;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>伺服器清單項目展示模型</summary>
public sealed partial class ServerRowItem : ObservableObject
{
    public string Name { get; init; } = string.Empty;

    [ObservableProperty]
    public partial string Version { get; set; } = string.Empty;

    [ObservableProperty]
    public partial string Loader { get; set; } = string.Empty;

    [ObservableProperty]
    public partial string Status { get; set; } = string.Empty;

    [ObservableProperty]
    public partial string Size { get; set; } = "-";

    public long RawSizeBytes { get; set; } = -1;

    private ServerBackupSummary? _backupSummary;
    private DateTimeOffset? _nextScheduledBackupUtc;

    /// <summary>備份狀態顯示文字，由 <see cref="SetBackupSummary"/>、<see cref="SetNextScheduledBackup"/> 與 <see cref="RefreshBackupStatus"/> 更新</summary>
    [ObservableProperty]
    public partial string BackupStatus { get; private set; } = string.Empty;

    [ObservableProperty]
    public partial string Path { get; set; } = string.Empty;

    [ObservableProperty]
    public partial string RelativePath { get; set; } = string.Empty;

    public int MemoryMaxMb { get; set; } = ServerDefaults.DefaultMemoryMaxMb;

    public int? MemoryMinMb { get; set; }

    public string? BackupPath { get; set; }

    public int BackupIntervalHours { get; set; }

    [ObservableProperty]
    public partial bool HasMissingFiles { get; set; }

    [ObservableProperty]
    public partial string LastModified { get; set; } = "-";

    public long RawLastModifiedTicks { get; set; } = -1;

    /// <summary>行程執行中（含停止中）</summary>
    [ObservableProperty]
    public partial bool IsRunning { get; set; }

    /// <summary>正在執行平順停止流程</summary>
    public bool IsStopping { get; set; }

    /// <summary>狀態探測序號，用於過濾慢速過期探測結果</summary>
    public long StatusProbeSequence { get; set; }

    /// <summary>套用備份摘要並依目前時間更新顯示文字</summary>
    public void SetBackupSummary(ServerBackupSummary summary, DateTimeOffset now, DateTimeOffset? nextScheduledBackupUtc = null)
    {
        _backupSummary = summary;
        _nextScheduledBackupUtc = nextScheduledBackupUtc;
        RefreshBackupStatus(now);
    }

    /// <summary>更新下次排程備份時間並重算顯示文字</summary>
    public void SetNextScheduledBackup(DateTimeOffset? nextScheduledBackupUtc, DateTimeOffset now)
    {
        _nextScheduledBackupUtc = nextScheduledBackupUtc;
        RefreshBackupStatus(now);
    }

    /// <summary>依目前時間重算相對時間與下次排程文字</summary>
    public void RefreshBackupStatus(DateTimeOffset now)
    {
        if (_backupSummary is { } summary)
        {
            BackupStatus = ServerStatusFormatter.FormatBackupStatus(summary, now, _nextScheduledBackupUtc);
        }
    }
}
