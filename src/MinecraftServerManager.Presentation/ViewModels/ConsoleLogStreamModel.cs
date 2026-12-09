using MinecraftServerManager.Presentation.Collections;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>主控台日誌串流模型：封裝背景緩衝、高低水位修剪、等級與關鍵字篩選</summary>
public sealed class ConsoleLogStreamModel
{
    private readonly int _highWatermark;
    private readonly int _lowWatermark;
    private readonly LogLineBuffer<ConsoleLogEntry> _logBuffer;
    private readonly List<ConsoleLogEntry> _allLogs = [];
    private readonly List<ConsoleLogEntry> _flushBatch = [];
    private readonly List<ConsoleLogEntry> _filteredBatch = [];

    private string _levelFilter = "全部";
    private string _searchQuery = string.Empty;

    public ConsoleLogStreamModel(
        BulkObservableCollection<ConsoleLogEntry> displayedLogs,
        int highWatermark = 2200,
        int lowWatermark = 1800)
    {
        ArgumentNullException.ThrowIfNull(displayedLogs);
        ArgumentOutOfRangeException.ThrowIfLessThan(highWatermark, 1);
        ArgumentOutOfRangeException.ThrowIfLessThan(lowWatermark, 1);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(lowWatermark, highWatermark);

        DisplayedLogs = displayedLogs;
        _highWatermark = highWatermark;
        _lowWatermark = lowWatermark;
        _logBuffer = new(highWatermark + 1);
    }

    public BulkObservableCollection<ConsoleLogEntry> DisplayedLogs { get; }

    public int PendingCount => _logBuffer.Count;

    public int TotalCount => _allLogs.Count;

    public bool IsFilterActive =>
        _searchQuery.Length > 0 || !string.Equals(_levelFilter, "全部", StringComparison.Ordinal);

    /// <summary>將已解析的日誌項目排入背景執行緒安全緩衝</summary>
    public void Post(ConsoleLogEntry entry) => _logBuffer.Post(entry);

    /// <summary>排出緩衝區內的待處理日誌並套用修剪與篩選；無新資料時回傳 false</summary>
    public bool FlushPending()
    {
        _flushBatch.Clear();
        if (_logBuffer.DrainLatest(_flushBatch, _highWatermark, _lowWatermark) == 0)
        {
            return false;
        }

        try
        {
            _filteredBatch.Clear();
            foreach (var entry in _flushBatch)
            {
                _allLogs.Add(entry);
                if (MatchesFilter(entry))
                {
                    _filteredBatch.Add(entry);
                }
            }

            if (_allLogs.Count > _highWatermark)
            {
                _allLogs.RemoveRange(0, _allLogs.Count - _lowWatermark);
                if (IsFilterActive)
                {
                    RebuildFiltered();
                }
                else
                {
                    DisplayedLogs.AppendAndTrim(_filteredBatch, _highWatermark, _lowWatermark);
                }
            }
            else if (_filteredBatch.Count > 0)
            {
                DisplayedLogs.AppendAndTrim(_filteredBatch, _highWatermark, _lowWatermark);
            }

            return true;
        }
        finally
        {
            _flushBatch.Clear();
            _filteredBatch.Clear();
        }
    }

    /// <summary>將歷史紀錄前置合併至目前日誌前端，超量時修剪至低水位並重建篩選</summary>
    public void PrependHistory(IReadOnlyList<string> history)
    {
        ArgumentNullException.ThrowIfNull(history);
        if (history.Count == 0)
        {
            return;
        }

        List<ConsoleLogEntry> combined = new(history.Count + _allLogs.Count);
        foreach (string line in history)
        {
            combined.Add(ConsoleLogEntry.Parse(line));
        }

        combined.AddRange(_allLogs);
        _allLogs.Clear();
        if (combined.Count > _highWatermark)
        {
            _allLogs.AddRange(combined.GetRange(combined.Count - _lowWatermark, _lowWatermark));
        }
        else
        {
            _allLogs.AddRange(combined);
        }

        RebuildFiltered();
    }

    /// <summary>更新等級或關鍵字篩選條件並重建顯示清單</summary>
    public void SetFilter(string levelFilter, string searchText)
    {
        _levelFilter = string.IsNullOrWhiteSpace(levelFilter) ? "全部" : levelFilter;
        _searchQuery = (searchText ?? string.Empty).Trim();
        RebuildFiltered();
    }

    /// <summary>清空完整日誌、緩衝與顯示清單</summary>
    public void Clear()
    {
        _logBuffer.Clear();
        _allLogs.Clear();
        DisplayedLogs.Clear();
    }

    /// <summary>僅清除未繫結的內部緩衝與集合，供 ViewModel 釋放時使用</summary>
    public void ClearInternalBuffers()
    {
        _logBuffer.Clear();
        _allLogs.Clear();
    }

    /// <summary>匯出目前保存的所有日誌純文字</summary>
    public string ExportAllText() =>
        _allLogs.Count == 0
            ? string.Empty
            : string.Join(Environment.NewLine, _allLogs.Select(static e => e.Text));

    private void RebuildFiltered()
    {
        if (!IsFilterActive)
        {
            DisplayedLogs.ReplaceAll(_allLogs);
            return;
        }

        DisplayedLogs.ReplaceAll(_allLogs.Where(MatchesFilter));
    }

    private bool MatchesFilter(ConsoleLogEntry entry)
    {
        bool levelMatches = _levelFilter switch
        {
            "資訊" => entry.Level == ConsoleLogLevel.Info,
            "警告" => entry.Level == ConsoleLogLevel.Warn,
            "錯誤" => entry.Level == ConsoleLogLevel.Error,
            _ => true,
        };
        if (!levelMatches)
        {
            return false;
        }

        return _searchQuery.Length == 0 || entry.Text.Contains(_searchQuery, StringComparison.OrdinalIgnoreCase);
    }
}
