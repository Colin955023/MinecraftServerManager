using CommunityToolkit.Mvvm.ComponentModel;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;

namespace MinecraftServerManager.App.ViewModels;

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

    [ObservableProperty]
    public partial long RawSizeBytes { get; set; } = -1;

    private ServerBackupSummary? _backupSummary;

    /// <summary>備份狀態顯示文字，由 <see cref="SetBackupSummary"/> 與 <see cref="RefreshBackupStatus"/> 更新</summary>
    [ObservableProperty]
    public partial string BackupStatus { get; private set; } = string.Empty;

    [ObservableProperty]
    public partial string Path { get; set; } = string.Empty;

    [ObservableProperty]
    public partial string RelativePath { get; set; } = string.Empty;

    [ObservableProperty]
    public partial int MemoryMaxMb { get; set; } = ServerDefaults.DefaultMemoryMaxMb;

    [ObservableProperty]
    public partial int? MemoryMinMb { get; set; }

    [ObservableProperty]
    public partial string? BackupPath { get; set; }

    [ObservableProperty]
    public partial bool HasMissingFiles { get; set; }

    [ObservableProperty]
    public partial string LastModified { get; set; } = "-";

    [ObservableProperty]
    public partial long RawLastModifiedTicks { get; set; } = -1;

    /// <summary>行程執行中（含停止中）</summary>
    [ObservableProperty]
    public partial bool IsRunning { get; set; }

    /// <summary>正在執行平順停止流程</summary>
    [ObservableProperty]
    public partial bool IsStopping { get; set; }

    /// <summary>狀態探測序號，用於過濾慢速過期探測結果</summary>
    public long StatusProbeSequence { get; set; }

    /// <summary>套用備份摘要並依目前時間更新顯示文字</summary>
    public void SetBackupSummary(ServerBackupSummary summary, DateTimeOffset now)
    {
        _backupSummary = summary;
        RefreshBackupStatus(now);
    }

    /// <summary>依目前時間重算相對時間文字</summary>
    public void RefreshBackupStatus(DateTimeOffset now)
    {
        if (_backupSummary is { } summary)
        {
            BackupStatus = ServerStatusFormatter.FormatBackupStatus(summary, now);
        }
    }
}
