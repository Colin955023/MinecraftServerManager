using System.ComponentModel;
using System.Diagnostics.CodeAnalysis;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.Collections;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>屬性編輯控制項型別</summary>
public enum PropertyEditorType
{
    Text,
    Boolean,
    Options
}

/// <summary>單項屬性編輯項目 ViewModel</summary>
public sealed partial class PropertyEditItem : ObservableObject
{
    public PropertyEditItem(
        string key,
        string value,
        string category,
        string description,
        string defaultValue,
        PropertyEditorType editorType,
        string[]? options = null)
    {
        ArgumentNullException.ThrowIfNull(key);
        Key = key;
        Category = category;
        Description = description;
        DefaultValue = defaultValue;
        EditorType = editorType;
        Options = options ?? [];

        if (editorType == PropertyEditorType.Boolean && string.IsNullOrWhiteSpace(value))
        {
            value = !string.IsNullOrWhiteSpace(defaultValue) ? defaultValue : "false";
        }

        InitialValue = value ?? string.Empty;
        Value = InitialValue;
        if (editorType == PropertyEditorType.Boolean)
        {
            BoolValue = bool.TryParse(InitialValue, out bool b) && b;
        }

        Validate();
    }

    public string Key { get; }
    public string Category { get; }
    public string Description { get; }
    public string DefaultValue { get; }
    public PropertyEditorType EditorType { get; }
    public string[] Options { get; }

    /// <summary>載入時的值，用於判斷是否已修改</summary>
    public string InitialValue { get; }

    /// <summary>
    /// 屬性值；null 一律於設值當下正規化為空字串，變更即重新驗證
    /// （不使用 [ObservableProperty]，以免 OnValueChanging 無法替換 null 而使通知期間出現 null）
    /// </summary>
    public string Value
    {
        get;
        set
        {
            if (SetProperty(ref field, value ?? string.Empty))
            {
                Validate();
            }
        }
    } = string.Empty;

    /// <summary>值與載入時不同（忽略前後空白）</summary>
    public bool IsChanged => !string.Equals(Value.Trim(), InitialValue.Trim(), StringComparison.Ordinal);

    [ObservableProperty]
    public partial bool BoolValue { get; set; }

    [ObservableProperty]
    public partial string? ErrorMessage { get; set; }

    public bool IsBoolean => EditorType == PropertyEditorType.Boolean;
    public bool IsOptions => EditorType == PropertyEditorType.Options;

    partial void OnBoolValueChanged(bool value) => Value = value ? "true" : "false";

    public bool Validate()
    {
        var (isValid, error) = ServerPropertiesValidator.ValidateProperty(Key, Value);
        ErrorMessage = isValid ? null : error;
        return isValid;
    }

    [RelayCommand]
    public void ResetToDefault()
    {
        Value = DefaultValue;
        if (IsBoolean)
        {
            BoolValue = bool.TryParse(DefaultValue, out bool b) && b;
        }
    }
}

/// <summary>伺服器屬性設定對話方塊 ViewModel</summary>
public sealed partial class ServerPropertiesViewModel : DialogViewModelBase, IUnsavedChangesPrompt
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ServerPropertiesViewModel));
    private static readonly string[] CategoriesCache =
    [
        "全部",
        "基本設定",
        "遊戲設定",
        "世界設定",
        "網路與安全",
        "遠端與進階",
        "自訂屬性"
    ];

    private const int MinimumRconPasswordLength = 8;
    private const string EnableRconKey = "enable-rcon";
    private const string RconPasswordKey = "rcon.password";
    private const string OnlineModeKey = "online-mode";
    private const string RconWeakPasswordWarning = "已啟用 RCON 但密碼過短或未設定，可能造成遠端未授權存取風險";
    private const string OfflineModeWarning = "已關閉正版驗證（online-mode=false），請務必搭配白名單或防火牆防護";

    private readonly IDialogService _dialogs;
    private readonly IServerPropertiesStore _propertiesStore;
    private readonly string _serverName;
    private readonly UiDebouncer _searchDebouncer;
    private readonly List<PropertyEditItem> _allItems = [];
    private ServerPropertiesSnapshot? _snapshot;
    private PropertyEditItem? _enableRconItem;
    private PropertyEditItem? _rconPasswordItem;
    private PropertyEditItem? _onlineModeItem;

    public ServerPropertiesViewModel(
        IServerPropertiesStore propertiesStore,
        string serverName,
        IDialogService dialogs,
        IUiDispatcher dispatcher)
    {
        ArgumentNullException.ThrowIfNull(propertiesStore);
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);
        ArgumentNullException.ThrowIfNull(dialogs);
        ArgumentNullException.ThrowIfNull(dispatcher);
        _dialogs = dialogs;
        _propertiesStore = propertiesStore;
        _serverName = serverName;
        _searchDebouncer = new(dispatcher, TimeSpan.FromMilliseconds(180), ApplyFilter);

        _ = RunSafeAsync(LoadPropertiesAsync, "載入伺服器屬性設定", Logger);
    }

    /// <summary>屬性已載入；載入前停用儲存與還原預設</summary>
    [ObservableProperty]
    [NotifyCanExecuteChangedFor(nameof(SaveCommand), nameof(ResetAllToDefaultCommand))]
    public partial bool IsLoaded { get; private set; }

    [ObservableProperty]
    public partial string SearchText { get; set; } = string.Empty;

    [ObservableProperty]
    public partial string SelectedCategory { get; set; } = "全部";

    [ObservableProperty]
    public partial string StatusMessage { get; set; } = string.Empty;

    /// <summary>狀態訊息是否為錯誤（決定 InfoBar 嚴重性）</summary>
    [ObservableProperty]
    public partial bool IsStatusError { get; set; }

    /// <summary>高風險安全設定警示訊息（空字串代表無警示）</summary>
    [ObservableProperty]
    public partial string SecurityWarningMessage { get; private set; } = string.Empty;

    /// <summary>已載入屬性但篩選後無符合項目</summary>
    [ObservableProperty]
    public partial bool HasNoMatches { get; set; }

    public BulkObservableCollection<PropertyEditItem> DisplayItems { get; } = [];

    [SuppressMessage("Performance", "CA1822:Mark members as static", Justification = "x:Bind 靜態路徑在 SelectedCategory 之後才更新，ItemsSource 為空時 SelectedItem 會被回寫為 null")]
    public string[] Categories => CategoriesCache;

    public bool HasUnsavedChanges => _allItems.Exists(static item => item.IsChanged);

    partial void OnSearchTextChanged(string value)
    {
        if (!IsDisposed)
        {
            _searchDebouncer.Schedule();
        }
    }

    partial void OnSelectedCategoryChanged(string value)
    {
        // ItemsSource 重設時 ComboBox 可能回寫 null，改回「全部」避免清單被清空
        if (value is null)
        {
            SelectedCategory = "全部";
            return;
        }

        _searchDebouncer.Stop();
        ApplyFilter();
    }

    public async Task LoadPropertiesAsync()
    {
        try
        {
            _snapshot = await _propertiesStore.ReadAsync(_serverName, LifetimeToken);
            if (IsDisposed)
            {
                return;
            }

            var props = _snapshot.Properties;

            DetachSecurityPropertyListeners();
            _allItems.Clear();

            // 收集所有已知的 key 與實際存在的 key
            HashSet<string> allKeys = new(StringComparer.OrdinalIgnoreCase);
            foreach (string key in ServerPropertiesMetadata.KnownKeys)
            {
                allKeys.Add(key);
            }
            foreach (string key in props.Keys)
            {
                allKeys.Add(key);
            }

            foreach (string key in allKeys.OrderBy(static k => ServerPropertiesMetadata.GetCategory(k)).ThenBy(static k => k, StringComparer.OrdinalIgnoreCase))
            {
                string category = ServerPropertiesMetadata.GetCategory(key);
                string description = ServerPropertiesMetadata.GetDescription(key);
                string defaultValue = ServerPropertiesMetadata.GetDefault(key, string.Empty);
                string currentValue = props.TryGetValue(key, out string? v) ? v : defaultValue;

                PropertyEditorType editorType;
                string[]? options = null;

                if (ServerPropertiesMetadata.IsBoolean(key))
                {
                    editorType = PropertyEditorType.Boolean;
                }
                else
                {
                    IReadOnlyList<string>? opt = ServerPropertiesMetadata.GetOptions(key);
                    if (opt is not null)
                    {
                        editorType = PropertyEditorType.Options;
                        // ItemsSource 經 WinRT 封送，NativeAOT 僅能處理具體陣列（不可為 ImmutableArray 或集合運算式合成型別）
                        options = [.. opt];
                    }
                    else
                    {
                        editorType = PropertyEditorType.Text;
                    }
                }

                PropertyEditItem item = new(key, currentValue, category, description, defaultValue, editorType, options);
                AttachSecurityPropertyListener(item);
                _allItems.Add(item);
            }

            ApplyFilter();
            UpdateSecurityWarning();
            IsLoaded = true;
        }
        catch (OperationCanceledException)
        {
            Logger.Information("伺服器屬性讀取操作已取消");
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "讀取伺服器屬性失敗");
            SetStatus($"讀取屬性失敗：{ex.Message}", isError: true);
        }
    }

    private void ApplyFilter()
    {
        string query = SearchText.Trim();
        bool matchCategory = !string.Equals(SelectedCategory, "全部", StringComparison.OrdinalIgnoreCase);

        var filtered = _allItems.Where(item =>
        {
            if (matchCategory && !string.Equals(item.Category, SelectedCategory, StringComparison.OrdinalIgnoreCase))
            {
                return false;
            }

            if (!string.IsNullOrEmpty(query))
            {
                bool keyMatch = item.Key.Contains(query, StringComparison.OrdinalIgnoreCase);
                bool descMatch = item.Description.Contains(query, StringComparison.OrdinalIgnoreCase);
                if (!keyMatch && !descMatch)
                {
                    return false;
                }
            }

            return true;
        });

        DisplayItems.ReplaceAll(filtered);
        HasNoMatches = DisplayItems.Count == 0 && _allItems.Count > 0;
    }

    [RelayCommand(CanExecute = nameof(IsLoaded))]
    public async Task ResetAllToDefaultAsync()
    {
        if (!await _dialogs.ConfirmAsync("確定要將所有伺服器設定屬性還原為預設值嗎？", "確認還原預設", UiMessageLevel.Warning))
        {
            return;
        }

        foreach (var item in _allItems)
        {
            item.ResetToDefault();
        }
        SetStatus("已將所有屬性還原為官方預設值", isError: false);
    }

    /// <summary>還原單一屬性為預設值</summary>
    public static void ResetItem(PropertyEditItem? item) => item?.ResetToDefault();

    [RelayCommand(CanExecute = nameof(IsLoaded))]
    public async Task SaveAsync()
    {
        if (_snapshot is null)
        {
            return;
        }

        // 儲存前先對所有屬性進行嚴格驗證
        foreach (var item in _allItems)
        {
            if (!item.Validate())
            {
                SetStatus($"「{item.Key}」設定值無效：{item.ErrorMessage}", isError: true);
                return;
            }
        }

        try
        {
            // 僅篩選出有修改之差異項進行儲存，加速寫入效率
            var patches = _allItems.Where(static item => item.IsChanged).ToDictionary(static item => item.Key, static item => item.Value.Trim(), StringComparer.OrdinalIgnoreCase);

            // 若沒有任何屬性被修改，無需執行磁碟 I/O，直接成功關閉
            if (patches.Count == 0)
            {
                Close(true);
                return;
            }

            var result = await _propertiesStore.UpdateAsync(_serverName, patches, _snapshot.Revision);
            if (result.Success)
            {
                Close(true);
            }
            else
            {
                SetStatus($"儲存失敗：{result.Message}", isError: true);
            }
        }
        catch (OperationCanceledException)
        {
            Logger.Information("伺服器屬性儲存操作已取消");
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "儲存伺服器屬性失敗");
            SetStatus($"儲存失敗：{ex.Message}", isError: true);
        }
    }

    public Task<bool> ConfirmDiscardAsync() =>
        ConfirmDiscardChangesAsync(_dialogs, HasUnsavedChanges, "有尚未儲存的伺服器屬性變更，確定要捨棄變更並關閉嗎？");

    [RelayCommand]
    public async Task CancelAsync()
    {
        if (await ConfirmDiscardAsync())
        {
            Close(false);
        }
    }

    private void SetStatus(string message, bool isError)
    {
        IsStatusError = isError;
        StatusMessage = message;
    }

    private void AttachSecurityPropertyListener(PropertyEditItem item)
    {
        if (string.Equals(item.Key, EnableRconKey, StringComparison.OrdinalIgnoreCase))
        {
            _enableRconItem = item;
            item.PropertyChanged += OnSecurityPropertyChanged;
        }
        else if (string.Equals(item.Key, RconPasswordKey, StringComparison.OrdinalIgnoreCase))
        {
            _rconPasswordItem = item;
            item.PropertyChanged += OnSecurityPropertyChanged;
        }
        else if (string.Equals(item.Key, OnlineModeKey, StringComparison.OrdinalIgnoreCase))
        {
            _onlineModeItem = item;
            item.PropertyChanged += OnSecurityPropertyChanged;
        }
    }

    /// <summary>退訂安全性屬性監聽並釋放屬性清單</summary>
    protected override void OnDispose()
    {
        _searchDebouncer.Dispose();
        DetachSecurityPropertyListeners();
        _allItems.Clear();
        DisplayItems.Clear();
    }

    private void DetachSecurityPropertyListeners()
    {
        _enableRconItem?.PropertyChanged -= OnSecurityPropertyChanged;
        _enableRconItem = null;
        _rconPasswordItem?.PropertyChanged -= OnSecurityPropertyChanged;
        _rconPasswordItem = null;
        _onlineModeItem?.PropertyChanged -= OnSecurityPropertyChanged;
        _onlineModeItem = null;
    }

    private void OnSecurityPropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName is nameof(PropertyEditItem.Value) or null or "")
        {
            UpdateSecurityWarning();
        }
    }

    private void UpdateSecurityWarning()
    {
        bool rconEnabled = bool.TryParse((_enableRconItem?.Value).AsSpan().Trim(), out bool rcon) && rcon;
        int rconPasswordLength = (_rconPasswordItem?.Value).AsSpan().Trim().Length;
        bool onlineModeDisabled = bool.TryParse((_onlineModeItem?.Value).AsSpan().Trim(), out bool onlineMode) && !onlineMode;

        string? rconWarning = rconEnabled && rconPasswordLength < MinimumRconPasswordLength
            ? RconWeakPasswordWarning
            : null;
        string? onlineWarning = onlineModeDisabled
            ? OfflineModeWarning
            : null;

        SecurityWarningMessage = (rconWarning, onlineWarning) switch
        {
            (not null, not null) => $"{rconWarning}；{onlineWarning}",
            (not null, null) => rconWarning,
            (null, not null) => onlineWarning,
            _ => string.Empty,
        };
    }
}
