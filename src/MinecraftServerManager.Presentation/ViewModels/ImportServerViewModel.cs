using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.Collections;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>Modrinth 模組包（.mrpack）可選下載項目</summary>
public sealed partial class MrpackOptionalFileItem : ObservableObject
{
    public MrpackOptionalFileItem(MrpackFileEntry entry)
    {
        ArgumentNullException.ThrowIfNull(entry);
        RelativePath = entry.RelativePath;
        SizeText = UnitFormatter.FormatBytes(entry.FileSize);
    }

    public string RelativePath { get; }

    public string SizeText { get; }

    /// <summary>預設不勾選</summary>
    [ObservableProperty]
    public partial bool IsSelected { get; set; }
}

/// <summary>匯入伺服器對話方塊 ViewModel</summary>
public sealed partial class ImportServerViewModel : ViewModelBase
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ImportServerViewModel));

    private readonly IServerManager _serverManager;
    private readonly IDialogService _dialogs;
    private readonly IPickerService _pickers;
    private readonly IProgressService _progress;

    public ImportServerViewModel(
        IServerManager serverManager,
        IDialogService dialogs,
        IPickerService pickers,
        IProgressService progress)
    {
        ArgumentNullException.ThrowIfNull(serverManager);
        ArgumentNullException.ThrowIfNull(dialogs);
        ArgumentNullException.ThrowIfNull(pickers);
        ArgumentNullException.ThrowIfNull(progress);

        _serverManager = serverManager;
        _dialogs = dialogs;
        _pickers = pickers;
        _progress = progress;
    }

    [ObservableProperty]
    public partial string SourcePath { get; set; } = string.Empty;

    [ObservableProperty]
    public partial string ServerName { get; set; } = string.Empty;

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(IsCopyMode))]
    [NotifyPropertyChangedFor(nameof(IsMoveMode))]
    public partial ImportTransferMode TransferMode { get; set; } = ImportTransferMode.Copy;

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(IsStandardImportMode))]
    public partial bool IsMrpackMode { get; set; }

    [ObservableProperty]
    public partial string MrpackSummary { get; set; } = string.Empty;

    [ObservableProperty]
    public partial bool HasOptionalFiles { get; set; }

    [ObservableProperty]
    public partial string StatusMessage { get; set; } = string.Empty;

    public bool IsStandardImportMode => !IsMrpackMode;

    public BulkObservableCollection<MrpackOptionalFileItem> OptionalFiles { get; } = [];

    public bool IsCopyMode
    {
        get => TransferMode == ImportTransferMode.Copy;
        set
        {
            if (value)
            {
                TransferMode = ImportTransferMode.Copy;
            }
        }
    }

    public bool IsMoveMode
    {
        get => TransferMode == ImportTransferMode.Move;
        set
        {
            if (value)
            {
                TransferMode = ImportTransferMode.Move;
            }
        }
    }

    public string? ImportedServerName { get; private set; }

    partial void OnSourcePathChanged(string value)
    {
        bool looksLikeMrpack = !string.IsNullOrWhiteSpace(value)
            && value.Trim().EndsWith(FileTypeChoice.Mrpack.Extension, StringComparison.OrdinalIgnoreCase);
        if (!looksLikeMrpack && IsMrpackMode)
        {
            ClearMrpackState();
        }
    }

    private void ClearMrpackState()
    {
        IsMrpackMode = false;
        MrpackSummary = string.Empty;
        OptionalFiles.Clear();
        HasOptionalFiles = false;
    }

    [RelayCommand]
    public async Task BrowseZipAsync()
    {
        if (await _pickers.PickFilesAsync("選取 Minecraft 伺服器 ZIP 壓縮檔", FileTypeChoice.Zip) is { Count: > 0 } picked)
        {
            ClearMrpackState();
            SourcePath = picked[0];
            ServerName = Path.GetFileNameWithoutExtension(picked[0]);
        }
    }

    [RelayCommand]
    public async Task BrowseFolderAsync()
    {
        if (await _pickers.PickFolderAsync("選取 Minecraft 伺服器目錄") is { } folder)
        {
            ClearMrpackState();
            SourcePath = Path.TrimEndingDirectorySeparator(folder);
            ServerName = Path.GetFileName(SourcePath);
        }
    }

    [RelayCommand]
    public async Task BrowseMrpackAsync()
    {
        if (await _pickers.PickFilesAsync("選取 Modrinth 模組包 (.mrpack)", FileTypeChoice.Mrpack) is not { Count: > 0 } picked)
        {
            return;
        }

        await LoadMrpackAsync(picked[0]);
    }

    /// <summary>載入並預覽指定的 .mrpack 檔案（列出可選檔案，預設不勾選）</summary>
    public async Task LoadMrpackAsync(string path)
    {
        StatusMessage = string.Empty;
        ClearMrpackState();
        SourcePath = path;
        ServerName = Path.GetFileNameWithoutExtension(path);

        MrpackInspectResult inspect = await _serverManager.InspectMrpackAsync(path);
        if (!inspect.Success || inspect.Manifest is null)
        {
            StatusMessage = inspect.Message;
            return;
        }

        MrpackManifest manifest = inspect.Manifest;
        IsMrpackMode = true;
        if (!string.IsNullOrWhiteSpace(manifest.Name))
        {
            ServerName = manifest.Name;
        }

        int requiredCount = manifest.Files.Count(static f => !f.IsOptional);
        var optionalItems = manifest.Files
            .Where(static f => f.IsOptional)
            .Select(static f => new MrpackOptionalFileItem(f))
            .ToList();
        OptionalFiles.ReplaceAll(optionalItems);
        HasOptionalFiles = optionalItems.Count > 0;
        MrpackSummary = $"{manifest.Name}（Minecraft {manifest.MinecraftVersion.Value} ／ {manifest.LoaderType} {manifest.LoaderVersion}，必要檔案 {requiredCount} 個、可選檔案 {optionalItems.Count} 個）";
    }

    /// <summary>驗證輸入欄位是否合法有效</summary>
    public bool ValidateInputs()
    {
        if (string.IsNullOrWhiteSpace(SourcePath))
        {
            StatusMessage = "請先選取來源目錄、ZIP 或 .mrpack 模組包";
            return false;
        }

        if (string.IsNullOrWhiteSpace(ServerName))
        {
            StatusMessage = "請輸入匯入後的伺服器名稱";
            return false;
        }

        StatusMessage = string.Empty;
        return true;
    }

    /// <summary>執行伺服器匯入核心流程並顯示獨立進度視窗</summary>
    public async Task<bool> ExecuteImportAsync()
    {
        if (!ValidateInputs())
        {
            return false;
        }

        string targetName = ServerName.Trim();
        string source = Path.TrimEndingDirectorySeparator(SourcePath.Trim());
        bool useMrpack = IsMrpackMode || source.EndsWith(FileTypeChoice.Mrpack.Extension, StringComparison.OrdinalIgnoreCase);

        if (!useMrpack && TransferMode == ImportTransferMode.Move)
        {
            bool confirmed = await _dialogs.ConfirmAsync(
                $"您選擇了「遷移」模式，匯入完成後將會移除原始來源：\n{source}\n\n確定要繼續遷移匯入嗎？",
                "確認遷移匯入",
                UiMessageLevel.Warning);
            if (!confirmed)
            {
                return false;
            }
        }

        StatusMessage = string.Empty;

        try
        {
            ServerImportResult result;
            using (var progressDialog = _progress.ShowServerImportProgress(targetName))
            {
                if (useMrpack)
                {
                    var selectedOptional = OptionalFiles
                        .Where(static item => item.IsSelected)
                        .Select(static item => item.RelativePath)
                        .ToHashSet(StringComparer.OrdinalIgnoreCase);
                    result = await _serverManager.ImportMrpackAsync(
                        source,
                        targetName,
                        selectedOptional,
                        progressDialog.Progress);
                }
                else
                {
                    result = await _serverManager.ImportServerAsync(
                        source,
                        targetName,
                        TransferMode,
                        progressDialog.Progress);
                }
            }

            if (result.Completed)
            {
                ImportedServerName = targetName;
                return true;
            }
            else
            {
                StatusMessage = $"匯入失敗：{result.Message}";
                await _dialogs.ShowErrorAsync($"匯入伺服器被拒絕或失敗：\n{result.Message}", "匯入伺服器失敗");
                return false;
            }
        }
        catch (OperationCanceledException)
        {
            Logger.Information("伺服器「{Name}」匯入已取消", targetName);
            StatusMessage = "匯入已取消";
            return false;
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "匯入伺服器失敗");
            StatusMessage = $"匯入失敗：{ex.Message}";
            await _dialogs.ShowErrorAsync($"匯入伺服器時發生錯誤：\n{ex.Message}", "匯入伺服器失敗");
            return false;
        }
    }
}
