using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.Collections;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>模組頁：本地模組清單載入、篩選、啟用／停用、刪除、匯入與匯出</summary>
public sealed partial class LocalModsViewModel : ViewModelBase, IDisposable
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(LocalModsViewModel));
    private static readonly string[] LocalFilterOptionsValues = ["全部", "已啟用", "已停用"];

    private readonly IDialogService _dialogs;
    private readonly INotificationService _notifications;
    private readonly IPickerService _pickers;
    private readonly IUiDispatcher _dispatcher;
    private readonly ModsContext _context;
    private readonly IModManager _modManager;
    private readonly IModFileService _modFileService;
    private readonly IModListExporter _modListExporter;
    private readonly IExternalLauncher _launcher;
    private readonly List<LocalModRowItem> _allLocalMods = [];
    private readonly SerialCancellation _loadCancellation = new();
    private readonly HashSet<string> _togglingMods = new(StringComparer.OrdinalIgnoreCase);

    // 搜尋輸入停止 200 ms 後才篩選，免逐鍵重建清單
    private readonly IUiTimer _searchDebounceTimer;
    private int _loadGeneration;

    public LocalModsViewModel(
        ModsContext context,
        IModFileService modFileService,
        IModListExporter modListExporter,
        IDialogService dialogs,
        INotificationService notifications,
        IPickerService pickers,
        IUiDispatcher dispatcher,
        IModManager modManager,
        IExternalLauncher launcher)
    {
        ArgumentNullException.ThrowIfNull(context);
        ArgumentNullException.ThrowIfNull(modFileService);
        ArgumentNullException.ThrowIfNull(modListExporter);
        ArgumentNullException.ThrowIfNull(dialogs);
        ArgumentNullException.ThrowIfNull(notifications);
        ArgumentNullException.ThrowIfNull(pickers);
        ArgumentNullException.ThrowIfNull(dispatcher);
        ArgumentNullException.ThrowIfNull(modManager);
        ArgumentNullException.ThrowIfNull(launcher);

        _dialogs = dialogs;
        _notifications = notifications;
        _pickers = pickers;
        _dispatcher = dispatcher;
        _context = context;
        _modFileService = modFileService;
        _modListExporter = modListExporter;
        _modManager = modManager;
        _launcher = launcher;
        _searchDebounceTimer = _dispatcher.CreateUiTimer(TimeSpan.FromMilliseconds(200), OnSearchDebounceTick);
        _context.RegisterModsChangedHandler(LoadLocalModsAsync);
    }

    [ObservableProperty]
    public partial string LocalSearchText { get; set; } = string.Empty;

    [ObservableProperty]
    public partial string SelectedLocalFilter { get; set; } = "全部";

    [ObservableProperty]
    public partial LocalModRowItem? SelectedLocalMod { get; set; }

    [ObservableProperty]
    [NotifyCanExecuteChangedFor(nameof(BatchToggleCommand))]
    public partial bool CanBatchToggle { get; private set; }

    [ObservableProperty]
    public partial bool CanCheckUpdates { get; private set; }

    [ObservableProperty]
    [NotifyCanExecuteChangedFor(nameof(DeleteSelectedModCommand))]
    public partial bool CanDeleteMod { get; private set; }

    /// <summary>本地模組載入中（供空狀態判斷）</summary>
    [ObservableProperty]
    public partial bool IsLoading { get; private set; }

    public BulkObservableCollection<LocalModRowItem> LocalMods { get; } = [];

    public IReadOnlyList<string> LocalFilterOptions { get; } = LocalFilterOptionsValues;

    partial void OnLocalSearchTextChanged(string value)
    {
        _searchDebounceTimer.StopTimer();
        _searchDebounceTimer.StartTimer();
    }

    private void OnSearchDebounceTick()
    {
        _searchDebounceTimer.StopTimer();
        ApplyLocalFilter();
    }

    partial void OnSelectedLocalFilterChanged(string value) => ApplyLocalFilter();

    partial void OnSelectedLocalModChanged(LocalModRowItem? value) =>
        CanDeleteMod = value is not null || LocalMods.Any(static m => m.IsSelected);

    /// <summary>取得目前選取之模組（供更新檢查與批次切換使用）</summary>
    public IReadOnlyList<LocalModRowItem> GetCheckedMods() => LocalMods.Where(static m => m.IsSelected).ToList();

    [RelayCommand]
    public async Task RefreshLocalModsAsync()
    {
        await LoadLocalModsAsync();
        Logger.Information("已重新整理本地模組清單（伺服器：{Server}）", _context.Server?.Name.Value);
    }

    /// <summary>依目前伺服器快照重新載入本地模組</summary>
    public async Task LoadLocalModsAsync()
    {
        CancellationToken token = _loadCancellation.Next();
        int generation = ++_loadGeneration;
        IsLoading = true;
        try
        {
            _allLocalMods.Clear();
            LocalMods.Clear();
            SelectedLocalMod = null;
            UpdateSelectionState(0);

            if (_context.Server is not { } server)
            {
                return;
            }

            // 清單僅顯示，冷掃描不計算雜湊；檢查更新時再補齊
            var mods = await _modManager.GetModsAsync(server.Path, loader: server.LoaderType, computeMissingHashes: false, cancellationToken: token);
            token.ThrowIfCancellationRequested();
            if (generation != _loadGeneration)
            {
                return;
            }

            // 以檔名去重，杜絕重複列項
            var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (var mod in mods)
            {
                string dedupeKey = !string.IsNullOrWhiteSpace(mod.FileName) ? mod.FileName : mod.Id;
                if (seen.Add(dedupeKey))
                {
                    _allLocalMods.Add(LocalModRowMapper.ToRowItem(mod));
                }
            }

            Logger.Information("載入本地{Term}成功，共 {Count} 個（伺服器：{Server}）", _context.ContentTerm, _allLocalMods.Count, server.Name.Value);
            ApplyLocalFilter();
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested)
        {
            Logger.Information("載入本地模組／外掛已被較新的掃描要求取代");
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Error(ex, "載入本地模組／外掛失敗");
            _notifications.Notify($"載入{_context.ContentTerm}失敗：{ex.Message}", NotificationType.Error);
        }
        finally
        {
            if (generation == _loadGeneration)
            {
                IsLoading = false;
            }
        }
    }

    /// <summary>依搜尋文字與啟用狀態篩選本地模組</summary>
    public void ApplyLocalFilter()
    {
        string query = LocalSearchText.Trim();
        var filtered = new List<LocalModRowItem>(_allLocalMods.Count);

        foreach (var mod in _allLocalMods)
        {
            if ((SelectedLocalFilter == "已啟用" && !mod.IsEnabled) || (SelectedLocalFilter == "已停用" && mod.IsEnabled))
            {
                continue;
            }

            if (!string.IsNullOrEmpty(query) &&
                !mod.Name.Contains(query, StringComparison.OrdinalIgnoreCase) &&
                !mod.FileName.Contains(query, StringComparison.OrdinalIgnoreCase))
            {
                continue;
            }

            filtered.Add(mod);
        }

        // 清單重設後 ListView 的選取會一併清除，須同步清除各列旗標
        foreach (var mod in _allLocalMods)
        {
            mod.IsSelected = false;
        }

        LocalMods.ReplaceAll(filtered);
        UpdateSelectionState(0);
    }

    /// <summary>以清單目前的選取項目重建各列選取旗標並更新按鈕狀態（清單選取為唯一事實來源）</summary>
    public void SetSelectedMods(IEnumerable<LocalModRowItem> selected)
    {
        ArgumentNullException.ThrowIfNull(selected);
        HashSet<LocalModRowItem> selectedSet = [.. selected];
        foreach (var mod in LocalMods)
        {
            mod.IsSelected = selectedSet.Contains(mod);
        }

        UpdateSelectionState(selectedSet.Count);
    }

    public void UpdateSelectionState(int selectedCount)
    {
        CanBatchToggle = selectedCount >= 2;
        CanCheckUpdates = selectedCount >= 1;
        CanDeleteMod = selectedCount >= 1 || SelectedLocalMod is not null;
    }

    public void Dispose()
    {
        _searchDebounceTimer.Dispose();
        _loadCancellation.Dispose();
    }
}
