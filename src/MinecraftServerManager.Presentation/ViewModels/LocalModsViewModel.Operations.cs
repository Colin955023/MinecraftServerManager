using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

public sealed partial class LocalModsViewModel
{
    [RelayCommand]
    public async Task ToggleModAsync(LocalModRowItem? mod)
    {
        if (mod is null || !_context.TryRequireServer(_notifications, out var server))
        {
            return;
        }

        string lockKey = !string.IsNullOrWhiteSpace(mod.FileName) ? mod.FileName : mod.Id;
        if (!_togglingMods.Add(lockKey))
        {
            return;
        }

        try
        {
            if (await ToggleCoreAsync(server.Path, server.LoaderType, mod) is { } error)
            {
                _notifications.Notify($"切換{_context.ContentTerm}「{mod.Name}」狀態失敗：{error}", NotificationType.Error);
            }
        }
        finally
        {
            _togglingMods.Remove(lockKey);
        }
    }

    /// <summary>切換單一模組或外掛啟用狀態並同步列項檔名；成功回傳 null，失敗回傳原因</summary>
    private async Task<string?> ToggleCoreAsync(string serverPath, LoaderKind loader, LocalModRowItem mod)
    {
        bool newState = !mod.IsEnabled;
        try
        {
            // 優先以實際檔名定位，避免以模組 ID 前綴比對到其他模組
            string target = !string.IsNullOrEmpty(mod.FileName) ? mod.FileName : mod.Id;
            var result = await _modManager.SetModStateAsync(serverPath, target, newState, loader);
            if (!result.Completed)
            {
                Logger.Warning("切換模組／外掛「{Name}」狀態失敗：{Message}", mod.Name, result.Message);
                return result.Message;
            }

            mod.IsEnabled = newState;
            if (!string.IsNullOrEmpty(mod.FileName))
            {
                var stem = ModHelpers.ModFilenameStem(mod.FileName.AsSpan());
                mod.FileName = newState ? ModHelpers.ToEnabledModFileName(stem) : ModHelpers.ToDisabledModFileName(stem);
            }

            Logger.Information("已切換模組／外掛「{Name}」狀態為：{State}", mod.Name, newState ? "啟用" : "停用");
            return null;
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Error(ex, "切換模組／外掛「{Name}」狀態失敗", mod.Name);
            return ex.Message;
        }
    }

    [RelayCommand(CanExecute = nameof(CanBatchToggle))]
    public async Task BatchToggleAsync()
    {
        var targets = LocalMods.Where(static m => m.IsSelected).ToList();
        if (targets.Count < 2)
        {
            _notifications.Notify($"批次切換功能需選取至少 2 個{_context.ContentTerm}", NotificationType.Warning);
            return;
        }

        if (_context.Server is not { } server)
        {
            return;
        }

        List<string> failures = [];
        foreach (var mod in targets)
        {
            if (await ToggleCoreAsync(server.Path, server.LoaderType, mod) is { } error)
            {
                failures.Add($"{mod.Name}：{error}");
            }
        }

        Logger.Information("批次切換模組／外掛狀態完成，成功：{Count} / {Total}", targets.Count - failures.Count, targets.Count);
        ApplyLocalFilter();
        if (failures.Count > 0)
        {
            ModBatchOperations.NotifySummary(_notifications, "切換", targets.Count - failures.Count, failures, _context.ContentTerm);
        }
    }

    [RelayCommand]
    public void CopyModInfo(LocalModRowItem? item)
    {
        var target = item ?? SelectedLocalMod;
        if (target is null)
        {
            return;
        }

        try
        {
            _dispatcher.CopyToClipboard(LocalModRowMapper.BuildModInfoText(target, _context.ContentTerm));
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "複製模組資訊至剪貼簿失敗");
        }
    }

    [RelayCommand]
    public async Task OpenModsFolderAsync()
    {
        if (_context.Server is not { } server)
        {
            _notifications.Notify("請先選擇伺服器", NotificationType.Warning);
            return;
        }

        string term = _context.ContentTerm;
        string modsDir;
        try
        {
            modsDir = await _modFileService.EnsureModsDirectoryAsync(server.Path, server.LoaderType);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Error(ex, "建立{Term}資料夾失敗", term);
            _notifications.Notify($"無法建立{term}資料夾：{ex.Message}", NotificationType.Error);
            return;
        }

        Logger.Information("開啟{Term}資料夾：{Path}", term, modsDir);
        _notifications.OpenFolderOrWarn(_launcher, modsDir);
    }

    [RelayCommand]
    public async Task ShowInFolderAsync(LocalModRowItem? mod)
    {
        var targetMod = mod ?? SelectedLocalMod;
        if (targetMod is null || _context.Server is not { } server)
        {
            return;
        }

        string filePath;
        try
        {
            filePath = await _modFileService.ResolveModFilePathAsync(server.Path, targetMod.FileName, server.LoaderType);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "解析模組／外掛「{File}」路徑失敗", targetMod.FileName);
            _notifications.Notify($"無法定位{_context.ContentTerm}檔案：{ex.Message}", NotificationType.Warning);
            return;
        }

        _notifications.ShowInFolderOrWarn(_launcher, filePath);
    }

    [RelayCommand]
    public async Task ImportModsAsync()
    {
        if (_context.Server is not { } server)
        {
            _notifications.Notify($"請先選擇伺服器以匯入{_context.ContentTerm}", NotificationType.Warning);
            return;
        }

        string term = _context.ContentTerm;
        if (await _pickers.PickFilesAsync($"選取要匯入的 Minecraft {term}檔案（.jar）", FileTypeChoice.Jar, multiselect: true) is not { Count: > 0 } files)
        {
            return;
        }

        List<string> failures = [];
        foreach (string file in files)
        {
            string fileName = Path.GetFileName(file);
            try
            {
                var result = await _modManager.ImportModAsync(server.Path, file, server.LoaderType);
                if (!result.Completed)
                {
                    failures.Add($"{fileName}：{result.Message}");
                }
            }
            catch (Exception ex) when (ex is not OperationCanceledException)
            {
                Logger.Error(ex, "匯入{Term}「{File}」失敗", term, fileName);
                failures.Add($"{fileName}：{ex.Message}");
            }
        }

        int count = files.Count - failures.Count;
        Logger.Information("已成功匯入 {Count} 個{Term}檔案至「{Server}」", count, term, server.Name.Value);
        await LoadLocalModsAsync();
        ModBatchOperations.NotifySummary(_notifications, "匯入", count, failures, term);
    }

    [RelayCommand(CanExecute = nameof(CanDeleteMod))]
    public async Task DeleteSelectedModAsync()
    {
        string term = _context.ContentTerm;
        var targets = LocalMods.Where(static m => m.IsSelected).ToList();
        if (targets.Count == 0 && SelectedLocalMod is not null)
        {
            targets = [SelectedLocalMod];
        }

        if (targets.Count == 0)
        {
            _notifications.Notify($"請先選取要刪除的{term}", NotificationType.Warning);
            return;
        }

        if (_context.Server is not { } server)
        {
            return;
        }

        string confirmMsg = targets.Count == 1
            ? $"確定要刪除{term}「{targets[0].Name}」嗎？\n此操作將永久刪除對應檔案，無法復原。"
            : $"確定要刪除選取的 {targets.Count} 個{term}嗎？\n此操作將永久刪除對應檔案，無法復原。";

        if (!await _dialogs.ConfirmAsync(confirmMsg, $"確認刪除{term}", UiMessageLevel.Warning))
        {
            return;
        }

        var idsToDelete = targets
            .Select(static m => !string.IsNullOrEmpty(m.FileName) ? m.FileName : m.Id)
            .Distinct(StringComparer.OrdinalIgnoreCase)
            .ToList();

        try
        {
            var result = await _modManager.DeleteModsAsync(server.Path, idsToDelete, server.LoaderType);
            if (result.Completed)
            {
                foreach (var mod in targets)
                {
                    _allLocalMods.Remove(mod);
                    LocalMods.Remove(mod);
                }

                SelectedLocalMod = null;
                UpdateSelectionState(0);

                string successMsg = targets.Count == 1
                    ? $"已成功刪除{term}「{targets[0].Name}」"
                    : $"已成功刪除 {targets.Count} 個{term}";
                Logger.Information("刪除{Term}成功，共 {Count} 個", term, targets.Count);
                _notifications.Notify(successMsg, NotificationType.Success);
            }
            else
            {
                Logger.Warning("刪除{Term}失敗：{Message}", term, result.Message);
                _notifications.Notify($"刪除失敗：{result.Message}", NotificationType.Error);
            }
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Error(ex, "刪除{Term}失敗", term);
            _notifications.Notify($"刪除{term}失敗：{ex.Message}", NotificationType.Error);
        }
    }

    [RelayCommand]
    public async Task ExportModListAsync()
    {
        if (_context.Server is not { } server || _allLocalMods.Count == 0)
        {
            _notifications.Notify($"目前伺服器沒有可匯出的本地{_context.ContentTerm}", NotificationType.Warning);
            return;
        }

        var rows = _allLocalMods.Select(LocalModRowMapper.ToExportRow).ToList();
        var vm = new ExportModListViewModel(server.Name.Value, rows, server.LoaderType, _modListExporter, _launcher, _dialogs, _notifications, _pickers);
        await vm.RunAsync();
    }
}
