using System.Buffers;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>主控台日誌語意等級</summary>
public enum ConsoleLogLevel
{
    Info,
    Warn,
    Error,
    System,
}

/// <summary>主控台單行日誌項目（含語意等級與對應主題筆刷鍵）</summary>
public sealed record ConsoleLogEntry(string Text, ConsoleLogLevel Level)
{
    private static readonly SearchValues<string> ErrorMarkers =
        SearchValues.Create(["/ERROR]", " ERROR]", " ERROR ", "[STDERR]"], StringComparison.OrdinalIgnoreCase);

    private static readonly SearchValues<string> WarnMarkers =
        SearchValues.Create(["/WARN]", " WARN]", " WARN "], StringComparison.OrdinalIgnoreCase);

    private static readonly SearchValues<string> InfoMarkers =
        SearchValues.Create(["/INFO]", " INFO]"], StringComparison.OrdinalIgnoreCase);

    public string ForegroundResourceKey => Level switch
    {
        ConsoleLogLevel.System => "ConsoleSystemBrush",
        ConsoleLogLevel.Error => "ConsoleErrorBrush",
        ConsoleLogLevel.Warn => "ConsoleWarnBrush",
        _ => "ConsoleForegroundBrush",
    };

    public bool Contains(string value, StringComparison comparisonType) =>
        Text.Contains(value, comparisonType);

    public override string ToString() => Text;

    public static ConsoleLogEntry Parse(string? text)
    {
        string normalized = text ?? string.Empty;
        return new ConsoleLogEntry(normalized, DetectLevel(normalized.AsSpan()));
    }

    public static ConsoleLogLevel DetectLevel(ReadOnlySpan<char> line)
    {
        ReadOnlySpan<char> trimmed = line.TrimStart();
        if (trimmed.StartsWith("[系統]", StringComparison.Ordinal) ||
            trimmed.StartsWith(">>>", StringComparison.Ordinal))
        {
            return ConsoleLogLevel.System;
        }

        if (line.ContainsAny(ErrorMarkers))
        {
            return ConsoleLogLevel.Error;
        }

        // 無等級標記的例外行（堆疊追蹤）視為錯誤；已標示 INFO 的行（如玩家聊天）不因內容含 Exception: 而變色
        if (line.Contains("Exception:", StringComparison.Ordinal) && !line.ContainsAny(InfoMarkers))
        {
            return ConsoleLogLevel.Error;
        }

        if (line.ContainsAny(WarnMarkers))
        {
            return ConsoleLogLevel.Warn;
        }

        return ConsoleLogLevel.Info;
    }
}

public sealed partial class ServerMonitorViewModel
{
    private bool CanZoomInLogs => LogFontSize < MaxLogFontSize;

    private bool CanZoomOutLogs => LogFontSize > MinLogFontSize;

    private bool HasSelectedPlayer => !string.IsNullOrWhiteSpace(SelectedPlayer);

    private bool CanRunSelectedPlayerCommand => IsServerRunning && HasSelectedPlayer;

    [RelayCommand(CanExecute = nameof(CanZoomInLogs))]
    private void ZoomInLogs() => AdjustLogFontSize(1);

    [RelayCommand(CanExecute = nameof(CanZoomOutLogs))]
    private void ZoomOutLogs() => AdjustLogFontSize(-1);

    /// <summary>依增量調整日誌字型大小並限制於合法範圍內</summary>
    public void AdjustLogFontSize(double delta) =>
        LogFontSize = Math.Clamp(LogFontSize + delta, MinLogFontSize, MaxLogFontSize);

    /// <summary>背景偵測伺服器 crash-reports 目錄下最新的崩潰報告</summary>
    private async Task CheckLatestCrashReportAsync()
    {
        if (_disposed || string.IsNullOrWhiteSpace(_serverPath))
        {
            return;
        }

        string crashReportsDir = Path.Combine(_serverPath, ServerDefaults.CrashReportsDirectoryName);
        string? latest = await _fileSystem.GetLatestFilePathAsync(crashReportsDir);
        if (_disposed)
        {
            return;
        }

        RunOnUiIfAlive(() => LatestCrashReportPath = latest);
    }

    [RelayCommand(CanExecute = nameof(HasCrashReport))]
    private void OpenCrashReport()
    {
        if (!string.IsNullOrWhiteSpace(LatestCrashReportPath))
        {
            _notifications.OpenFileOrWarn(_launcher, LatestCrashReportPath);
        }
    }

    /// <summary>背景讀取 latest.log 尾端並合併至主控台</summary>
    private async Task LoadLatestLogHistoryAsync()
    {
        if (string.IsNullOrWhiteSpace(_serverPath))
        {
            return;
        }

        int currentSession = _logSessionId;
        IReadOnlyList<string> history = await _logReader.ReadLatestLogTailAsync(_serverPath);
        if (_disposed || history.Count == 0)
        {
            return;
        }

        RunOnUiIfAlive(() =>
        {
            if (currentSession != _logSessionId || IsServerRunning)
            {
                // 載入期間伺服器已啟動或日誌已清除時，丟棄舊歷史
                return;
            }

            List<ConsoleLogEntry> combined = new(history.Count + _allLogs.Count);
            foreach (string line in history)
            {
                combined.Add(ConsoleLogEntry.Parse(line));
            }

            combined.AddRange(_allLogs);
            _allLogs.Clear();
            if (combined.Count > DisplayedLogsHighWatermark)
            {
                _allLogs.AddRange(combined.GetRange(combined.Count - DisplayedLogsLowWatermark, DisplayedLogsLowWatermark));
            }
            else
            {
                _allLogs.AddRange(combined);
            }

            RebuildFilteredLogs();
            Logger.Information("已載入歷史 latest.log，共 {Count} 行", _allLogs.Count);
        });
    }

    /// <summary>複製主控台全部紀錄至系統剪貼簿</summary>
    [RelayCommand]
    private void CopyAllLogs()
    {
        if (_allLogs.Count > 0)
        {
            _dispatcher.CopyToClipboard(string.Join(Environment.NewLine, _allLogs.Select(static e => e.Text)));
            Logger.Information("已將主控台全部紀錄複製至剪貼簿");
        }
    }

    [RelayCommand]
    public void ClearLogs()
    {
        Interlocked.Increment(ref _logSessionId);
        _logBuffer.Clear();
        _allLogs.Clear();
        Logs.Clear();
    }

    /// <summary>於背景執行緒接收輸出；不讀取 UI 屬性，改以執行階段狀態判斷</summary>
    private void OnOutputLineReceived(string rawLine)
    {
        if (_disposed)
        {
            return;
        }

        string cleaned = ModHelpers.StripColorAndFormattingCodes(rawLine).TrimEnd('\r', '\n');
        ProcessPlayerEvents(cleaned);
        _logBuffer.Post(ConsoleLogEntry.Parse(cleaned));

        // 停止瞬間的尾端日誌也走節流派送，不逐行排入 UI 佇列
        EnsureFlushTimerRunning();
    }

    private void OnFlushTimerTick()
    {
        if (_disposed)
        {
            return;
        }

        _flushBatch.Clear();
        if (_logBuffer.DrainLatest(_flushBatch, DisplayedLogsHighWatermark, DisplayedLogsLowWatermark) == 0)
        {
            StopFlushTimers();
            // 停表瞬間若有新日誌進入，立即重啟避免遺漏
            if (IsServerRunning && _logBuffer.Count > 0)
            {
                StartActiveFlushTimer();
            }

            return;
        }

        try
        {
            _filteredBatch.Clear();
            foreach (var entry in _flushBatch)
            {
                _allLogs.Add(entry);
                if (MatchesLogFilter(entry))
                {
                    _filteredBatch.Add(entry);
                }
            }

            if (_allLogs.Count > DisplayedLogsHighWatermark)
            {
                _allLogs.RemoveRange(0, _allLogs.Count - DisplayedLogsLowWatermark);

                // 未篩選時顯示清單與完整日誌相同，直接追加並修剪即可，免重建整份清單
                if (IsLogFilterActive)
                {
                    RebuildFilteredLogs();
                }
                else
                {
                    Logs.AppendAndTrim(_filteredBatch, DisplayedLogsHighWatermark, DisplayedLogsLowWatermark);
                }
            }
            else if (_filteredBatch.Count > 0)
            {
                Logs.AppendAndTrim(_filteredBatch, DisplayedLogsHighWatermark, DisplayedLogsLowWatermark);
            }
        }
        finally
        {
            _flushBatch.Clear();
            _filteredBatch.Clear();
        }
    }

    private bool IsLogFilterActive =>
        _logQuery.Length > 0 || !string.Equals(SelectedLogLevelFilter, "全部", StringComparison.Ordinal);

    private void RebuildFilteredLogs()
    {
        _logQuery = LogSearchText.Trim();
        if (!IsLogFilterActive)
        {
            Logs.ReplaceAll(_allLogs);
            return;
        }

        Logs.ReplaceAll(_allLogs.Where(MatchesLogFilter));
    }

    private bool MatchesLogFilter(ConsoleLogEntry entry)
    {
        bool levelMatches = SelectedLogLevelFilter switch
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

        return _logQuery.Length == 0 || entry.Text.Contains(_logQuery, StringComparison.OrdinalIgnoreCase);
    }

    private void AddLogLine(string line)
    {
        _logBuffer.Post(ConsoleLogEntry.Parse(line));
        if (IsServerRunning)
        {
            StartActiveFlushTimer();
        }
        else
        {
            OnFlushTimerTick();
        }
    }

    [RelayCommand(CanExecute = nameof(IsServerRunning))]
    public async Task SendCommandAsync()
    {
        if (string.IsNullOrWhiteSpace(CommandText))
        {
            return;
        }

        string cmd = CommandText.Trim();
        CommandText = string.Empty;
        await SendRawCommandAsync(cmd, recordHistory: true);
    }

    [RelayCommand(CanExecute = nameof(IsServerRunning))]
    public async Task ExecuteQuickCommandAsync(string? command)
    {
        if (!IsServerRunning || string.IsNullOrWhiteSpace(command))
        {
            return;
        }

        await SendRawCommandAsync(command.Trim(), recordHistory: false);
    }

    private async Task SendRawCommandAsync(string cmd, bool recordHistory)
    {
        if (recordHistory)
        {
            _commandHistory.Add(cmd);
        }

        AddLogLine($"> {cmd}");
        try
        {
            await _serverRuntime.SendCommandAsync(cmd);
        }
        catch (Exception ex) when (ProcessControlExceptions.IsExpected(ex))
        {
            Logger.Warning(ex, "傳送主控台指令失敗");
            AddLogLine($"[系統] 指令傳送失敗：{ex.Message}");
        }
    }

    /// <summary>瀏覽已傳送的指令；離開歷史時還原草稿，無歷史回傳 null</summary>
    public string? NavigateHistory(bool previous)
    {
        if (_commandHistory.Navigate(previous, CommandText) is not { } text)
        {
            return null;
        }

        CommandText = text;
        return text;
    }

    /// <summary>複製線上玩家名稱至系統剪貼簿</summary>
    [RelayCommand]
    private void CopyPlayerName(string? playerName)
    {
        if (string.IsNullOrWhiteSpace(playerName))
        {
            return;
        }

        string name = playerName.Trim();
        _dispatcher.CopyToClipboard(name);
        AddLogLine($"[系統] 已複製玩家名稱「{name}」至剪貼簿");
        Logger.Information("已複製玩家名稱至剪貼簿");
    }

    [RelayCommand(CanExecute = nameof(HasSelectedPlayer))]
    private void CopySelectedPlayerName() => CopyPlayerName(SelectedPlayer);

    [RelayCommand(CanExecute = nameof(CanRunSelectedPlayerCommand))]
    private Task OpSelectedPlayerAsync() => ExecuteSelectedPlayerCommandAsync("op", confirmRequired: false, confirmMessage: string.Empty, confirmTitle: string.Empty);

    [RelayCommand(CanExecute = nameof(CanRunSelectedPlayerCommand))]
    private Task DeopSelectedPlayerAsync() => ExecuteSelectedPlayerCommandAsync("deop", confirmRequired: false, confirmMessage: string.Empty, confirmTitle: string.Empty);

    [RelayCommand(CanExecute = nameof(CanRunSelectedPlayerCommand))]
    private Task KickSelectedPlayerAsync() =>
        ExecuteSelectedPlayerCommandAsync(
            "kick",
            confirmRequired: true,
            confirmMessage: $"確定要將玩家「{SelectedPlayer?.Trim()}」踢出伺服器嗎？",
            confirmTitle: "確認踢出玩家");

    [RelayCommand(CanExecute = nameof(CanRunSelectedPlayerCommand))]
    private Task BanSelectedPlayerAsync() =>
        ExecuteSelectedPlayerCommandAsync(
            "ban",
            confirmRequired: true,
            confirmMessage: $"確定要封鎖玩家「{SelectedPlayer?.Trim()}」嗎？封鎖後該玩家將無法再次加入伺服器。",
            confirmTitle: "確認封鎖玩家");

    private async Task ExecuteSelectedPlayerCommandAsync(string verb, bool confirmRequired, string confirmMessage, string confirmTitle)
    {
        if (!IsServerRunning || string.IsNullOrWhiteSpace(SelectedPlayer))
        {
            return;
        }

        string player = SelectedPlayer.Trim();
        if (confirmRequired && !await _dialogs.ConfirmAsync(confirmMessage, confirmTitle, UiMessageLevel.Warning))
        {
            return;
        }

        await SendRawCommandAsync($"{verb} {player}", recordHistory: false);
    }

    private void ProcessPlayerEvents(string line)
    {
        if (ServerPlayerLogParser.TryParsePlayerList(line) is { } list)
        {
            RunOnUiIfAlive(() =>
            {
                if (list.MaxPlayers is int value)
                {
                    _maxPlayers = value;
                }

                OnlinePlayersText = $"{list.OnlineCount} / {_maxPlayers}";
                OnlinePlayers.ReplaceAll(list.Players);
            });
        }
        else if (ServerPlayerLogParser.TryParseJoin(line) is { } player)
        {
            RunOnUiIfAlive(() =>
            {
                if (IndexOfPlayer(player) < 0)
                {
                    OnlinePlayers.Add(player);
                    UpdateOnlinePlayersText();
                }
            });
        }
        else if (ServerPlayerLogParser.TryParseLeave(line) is { } leftPlayer)
        {
            RunOnUiIfAlive(() =>
            {
                int index = IndexOfPlayer(leftPlayer);
                if (index >= 0)
                {
                    OnlinePlayers.RemoveAt(index);
                    UpdateOnlinePlayersText();
                }
            });
        }
    }

    /// <summary>玩家名稱不分大小寫比對</summary>
    private int IndexOfPlayer(string player)
    {
        for (int i = 0; i < OnlinePlayers.Count; i++)
        {
            if (string.Equals(OnlinePlayers[i], player, StringComparison.OrdinalIgnoreCase))
            {
                return i;
            }
        }

        return -1;
    }

    private void UpdateOnlinePlayersText() => OnlinePlayersText = $"{OnlinePlayers.Count} / {_maxPlayers}";
}
