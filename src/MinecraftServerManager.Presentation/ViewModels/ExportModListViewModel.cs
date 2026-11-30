using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>模組或外掛清單匯出流程：選擇位置、匯出並詢問是否開啟</summary>
public sealed class ExportModListViewModel
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ExportModListViewModel));
    private readonly string _serverName;
    private readonly IReadOnlyList<ModListExportRow> _rows;
    private readonly LoaderKind _loader;
    private readonly string _term;
    private readonly IModListExporter _exporter;
    private readonly IExternalLauncher _launcher;
    private readonly IDialogService _dialogs;
    private readonly INotificationService _notifications;
    private readonly IPickerService _pickers;

    public ExportModListViewModel(
        string serverName,
        IReadOnlyList<ModListExportRow> rows,
        LoaderKind loader,
        IModListExporter exporter,
        IExternalLauncher launcher,
        IDialogService dialogs,
        INotificationService notifications,
        IPickerService pickers)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);
        ArgumentNullException.ThrowIfNull(rows);
        ArgumentNullException.ThrowIfNull(exporter);
        ArgumentNullException.ThrowIfNull(launcher);
        ArgumentNullException.ThrowIfNull(dialogs);
        ArgumentNullException.ThrowIfNull(notifications);
        ArgumentNullException.ThrowIfNull(pickers);

        _serverName = serverName;
        _rows = rows;
        _loader = loader;
        _term = LoaderKinds.ContentTerm(loader);
        _exporter = exporter;
        _launcher = launcher;
        _dialogs = dialogs;
        _notifications = notifications;
        _pickers = pickers;
    }

    /// <summary>顯示格式選擇對話方塊並執行匯出；取消儲存或匯出失敗時重新顯示格式選擇</summary>
    public async Task RunAsync()
    {
        while (await _dialogs.ShowExportModListAsync(_term) is { } format)
        {
            if (await ExportAsync(format))
            {
                break;
            }
        }
    }

    /// <summary>依指定格式匯出；使用者取消或匯出失敗時回傳 false</summary>
    public async Task<bool> ExportAsync(ModListExportFormat format)
    {
        FileTypeChoice fileType = Describe(format);
        string? path = await _pickers.PickSaveFileAsync($"儲存{_term}清單", $"{_serverName}_{_term}清單{fileType.Extension}", fileType);
        if (string.IsNullOrWhiteSpace(path))
        {
            return false;
        }

        try
        {
            await _exporter.ExportAsync(_rows, format, path, _loader);
        }
        catch (OperationCanceledException)
        {
            Logger.Information("{Term}清單匯出已取消", _term);
            return false;
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "{Term}清單匯出失敗", _term);
            await _dialogs.ShowErrorAsync($"匯出失敗：{ex.Message}", "匯出失敗");
            return false;
        }

        Logger.Information("{Term}清單已匯出：{Path}", _term, path);

        // 匯出已成功；後續開啟確認若失敗只提示，不得誤報為匯出失敗
        try
        {
            if (await _dialogs.ConfirmAsync($"已儲存：\n{path}\n\n是否要立即開啟匯出的檔案？", "匯出成功", UiMessageLevel.Information))
            {
                // 匯出檔案為程式內建產出內容，不需判斷是否拒絕開啟
                _notifications.OpenFileOrWarn(_launcher, path, isTrusted: true, title: "開啟失敗");
            }
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "開啟匯出檔案流程失敗");
            _notifications.Notify($"檔案已匯出，但開啟時發生錯誤：{ex.Message}", "開啟失敗", NotificationType.Warning);
        }

        return true;
    }

    private static FileTypeChoice Describe(ModListExportFormat format) => format switch
    {
        ModListExportFormat.Json => FileTypeChoice.Json,
        ModListExportFormat.Html => FileTypeChoice.Html,
        ModListExportFormat.Xlsx => FileTypeChoice.Xlsx,
        _ => FileTypeChoice.Text,
    };
}
