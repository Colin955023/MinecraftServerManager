using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>排程備份間隔下拉選項</summary>
public sealed record BackupIntervalOption(int Hours, string Label)
{
    public override string ToString() => Label;
}

/// <summary>伺服器備份設定對話方塊 ViewModel（外部備份資料夾與排程間隔）</summary>
public sealed partial class BackupSettingsViewModel : ViewModelBase
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(BackupSettingsViewModel));

    private static readonly BackupIntervalOption[] IntervalOptionsList =
    [
        .. ServerConfig.AllowedBackupIntervals.Select(static h => new BackupIntervalOption(h, h == 0 ? "關閉" : $"每 {h} 小時")),
    ];

    private readonly ServerConfig _config;
    private readonly IServerBackupService _backupService;
    private readonly ILocalFileSystem _fileSystem;
    private readonly IPickerService _pickers;
    private readonly Func<string, int, Task<bool>> _saveCallback;

    public BackupSettingsViewModel(
        ServerConfig config,
        IServerBackupService backupService,
        ILocalFileSystem fileSystem,
        IPickerService pickers,
        Func<string, int, Task<bool>> saveCallback)
    {
        ArgumentNullException.ThrowIfNull(config);
        ArgumentNullException.ThrowIfNull(backupService);
        ArgumentNullException.ThrowIfNull(fileSystem);
        ArgumentNullException.ThrowIfNull(pickers);
        ArgumentNullException.ThrowIfNull(saveCallback);

        _config = config;
        _backupService = backupService;
        _fileSystem = fileSystem;
        _pickers = pickers;
        _saveCallback = saveCallback;

        BackupPath = config.BackupPath;
        SelectedInterval = IntervalOptionsList.FirstOrDefault(o => o.Hours == config.BackupIntervalHours) ?? IntervalOptionsList[0];
    }

    public string ServerDetails => $"伺服器：{_config.Name.Value}";

    // 具體陣列型別讓 CsWinRT 產生封送碼；介面型別在 NativeAOT 下 set_ItemsSource 會失敗
    public BackupIntervalOption[] IntervalOptions { get; } = IntervalOptionsList;

    [ObservableProperty]
    public partial string BackupPath { get; set; } = string.Empty;

    [ObservableProperty]
    public partial BackupIntervalOption SelectedInterval { get; set; }

    [ObservableProperty]
    public partial string ErrorMessage { get; set; } = string.Empty;

    [RelayCommand]
    public async Task BrowseBackupPathAsync()
    {
        ErrorMessage = string.Empty;
        string? initialFolder = !string.IsNullOrWhiteSpace(BackupPath) && await _fileSystem.DirectoryExistsAsync(BackupPath)
            ? BackupPath
            : null;
        string? folder = await _pickers.PickFolderAsync($"選擇伺服器「{_config.Name.Value}」的外部備份資料夾", initialFolder);
        if (string.IsNullOrWhiteSpace(folder))
        {
            return;
        }

        string chosen = folder.Trim();
        if (await _backupService.ValidateBackupDestinationAsync(chosen) is { } invalidReason)
        {
            ErrorMessage = invalidReason;
            return;
        }

        BackupPath = chosen;
    }

    /// <summary>驗證並儲存備份設定；回傳 true 時對話框才關閉</summary>
    public async Task<bool> SaveAsync()
    {
        ErrorMessage = string.Empty;
        string path = BackupPath.Trim();
        int intervalHours = SelectedInterval?.Hours ?? 0;

        if (!string.IsNullOrWhiteSpace(path))
        {
            if (await _backupService.ValidateBackupDestinationAsync(path) is { } invalidReason)
            {
                ErrorMessage = invalidReason;
                return false;
            }
        }

        try
        {
            if (await _saveCallback(path, intervalHours))
            {
                return true;
            }

            ErrorMessage = "儲存備份設定失敗，請確認伺服器設定檔是否具備寫入權限";
        }
        catch (OperationCanceledException)
        {
            Logger.Information("備份設定操作已取消");
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "儲存備份設定失敗");
            ErrorMessage = $"儲存備份設定時發生錯誤：{ex.Message}";
        }

        return false;
    }
}
