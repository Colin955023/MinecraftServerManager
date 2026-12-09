using System.Collections.Concurrent;
using System.Globalization;
using CommunityToolkit.Mvvm.Input;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

public sealed partial class ServerListViewModel
{
    private const int MaxConcurrentServerSnapshots = 4;

    [RelayCommand]
    public async Task DetectServersAsync()
    {
        try
        {
            var report = await _serverManager.ScanAndRegisterAsync();
            await RefreshServersAsync();
            _notifications.Notify(
                $"偵測完成：已管理 {report.AlreadyManaged} 個，新增 {report.NewlyAdded} 個，跳過 {report.Skipped} 個",
                NotificationType.Success);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Error(ex, "偵測現有伺服器失敗");
            _notifications.Notify($"偵測現有伺服器失敗：{ex.Message}", NotificationType.Error);
        }
    }

    [RelayCommand]
    public Task RefreshServersAsync() => RefreshCoreAsync(preferredSelection: null);

    /// <summary>重新整理伺服器清單並選取指定名稱之伺服器</summary>
    public Task RefreshAndSelectServerAsync(string serverName) => RefreshCoreAsync(serverName);

    /// <summary>重新載入清單；較新的重新整理會取消較舊者，避免舊結果覆寫新結果</summary>
    private async Task RefreshCoreAsync(string? preferredSelection)
    {
        CancellationToken token = _refresh.Next();
        IsBusy = true;
        BusyStatusText = "正在載入伺服器清單...";
        try
        {
            DetectPath = await ResolveServersDirectoryAsync(token);
            var serverEntries = await _serverManager.GetAllServersAsync(token);
            var running = new HashSet<string>(_runtimeHost.GetRunningServerNames(), StringComparer.OrdinalIgnoreCase);

            var snapshots = new ServerRowSnapshot[serverEntries.Count];
            await Parallel.ForEachAsync(
                Enumerable.Range(0, serverEntries.Count),
                new ParallelOptions { MaxDegreeOfParallelism = MaxConcurrentServerSnapshots, CancellationToken = token },
                async (index, cancellationToken) =>
                {
                    ServerConfig server = serverEntries[index];
                    snapshots[index] = await BuildServerSnapshotAsync(
                        server,
                        running.Contains(server.Name.Value),
                        cancellationToken).ConfigureAwait(false);
                }).ConfigureAwait(true);
            token.ThrowIfCancellationRequested();

            string? selectName = preferredSelection ?? SelectedServer?.Name;
            ReconcileRows(snapshots);

            var target = (selectName is null ? null : FindServer(selectName)) ?? Servers.FirstOrDefault();
            if (ReferenceEquals(SelectedServer, target))
            {
                // 同一物件不會觸發變更通知，手動同步詳細資訊
                UpdateSelectedServerDetails(target);
            }
            else
            {
                SelectedServer = target;
            }

            TriggerBackgroundSizeBackfill();
            Logger.Information("成功重新整理伺服器清單，共 {Count} 個伺服器，路徑：{Path}", Servers.Count, DetectPath);
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested)
        {
            Logger.Information("伺服器清單重新整理已被較新的要求取代");
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Error(ex, "載入伺服器清單失敗");
            _notifications.Notify($"載入伺服器清單失敗：{ex.Message}", NotificationType.Error);
        }
        finally
        {
            if (!token.IsCancellationRequested)
            {
                IsBusy = false;
                BusyStatusText = string.Empty;
            }
        }
    }

    /// <summary>更新指定伺服器的執行與檔案狀態，不重新計算目錄大小</summary>
    public async Task UpdateServerStatusInPlaceAsync(string serverName)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);
        long probeSequence = Interlocked.Increment(ref _statusProbeSequence);
        try
        {
            var running = new HashSet<string>(_runtimeHost.GetRunningServerNames(), StringComparer.OrdinalIgnoreCase);
            var targets = Servers
                .Where(s => string.Equals(s.Name, serverName, StringComparison.OrdinalIgnoreCase))
                .Select(s => (Row: s, s.Path, s.Loader, s.Name))
                .ToList();

            var probes = await Task.WhenAll(targets
                .Select(t => ProbeServerStatusAsync(
                    t.Path,
                    LoaderKinds.ParseOrDefault(t.Loader),
                    running.Contains(t.Name),
                    _stopCoordinator.IsStopping(t.Name))));

            for (int i = 0; i < targets.Count; i++)
            {
                ServerRowItem row = targets[i].Row;
                if (probeSequence < row.StatusProbeSequence)
                {
                    continue;
                }

                row.StatusProbeSequence = probeSequence;
                row.Status = probes[i].Status;
                row.IsRunning = probes[i].IsRunning;
                row.IsStopping = probes[i].IsStopping;
                row.HasMissingFiles = probes[i].HasMissingFiles;
                if (probes[i].LastModified is { } lastModified)
                {
                    row.LastModified = lastModified.ToString(ServerStatusFormatter.DisplayDateTimeFormat, CultureInfo.InvariantCulture);
                    row.RawLastModifiedTicks = lastModified.Ticks;
                }
            }

            if (SelectedServer is not null)
            {
                UpdateSelectedServerDetails(SelectedServer);
            }
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "即時更新伺服器狀態失敗");
        }
    }

    /// <summary>於 UI 執行緒排入伺服器狀態更新（不阻塞呼叫端）；指定名稱時僅更新該列</summary>
    public void RequestStatusRefresh(string serverName)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);
        _dispatcher.PostToUi(() => { _ = RunSafeAsync(() => UpdateServerStatusInPlaceAsync(serverName), "更新伺服器就緒狀態", Logger); });
    }

    private void OnServerStateChanged(string serverName) => RequestStatusRefresh(serverName);

    /// <summary>增量對齊清單，保留既有物件與選取狀態</summary>
    private void ReconcileRows(IReadOnlyList<ServerRowSnapshot> snapshots)
    {
        var existingByName = Servers.ToDictionary(static s => s.Name, StringComparer.OrdinalIgnoreCase);
        var newNames = new HashSet<string>(snapshots.Count, StringComparer.OrdinalIgnoreCase);

        // 首次載入全為新列：以單次 Reset 加入，免逐列觸發 N 次通知；已有列時逐筆新增以保留捲動與選取
        List<ServerRowItem>? initialRows = Servers.Count == 0 ? new(snapshots.Count) : null;

        foreach (var snapshot in snapshots)
        {
            string name = snapshot.Config.Name.Value;
            newNames.Add(name);

            if (existingByName.TryGetValue(name, out var row))
            {
                ApplySnapshot(row, snapshot, DetectPath);
            }
            else
            {
                var newRow = new ServerRowItem { Name = name };
                ApplySnapshot(newRow, snapshot, DetectPath);
                if (initialRows is not null)
                {
                    initialRows.Add(newRow);
                }
                else
                {
                    Servers.Add(newRow);
                }
            }
        }

        if (initialRows is not null)
        {
            Servers.ReplaceAll(initialRows);
            return;
        }

        for (int i = Servers.Count - 1; i >= 0; i--)
        {
            if (!newNames.Contains(Servers[i].Name))
            {
                Servers.RemoveAt(i);
            }
        }
    }

    // 背景大小計算結果先排入佇列，由單一 UI 派送批次套用
    private readonly ConcurrentQueue<(ServerRowItem Row, long Bytes, string Formatted, CancellationToken Token)> _pendingSizes = new();
    private int _sizeApplyScheduled;

    private void ApplyPendingSizes()
    {
        Volatile.Write(ref _sizeApplyScheduled, 0);
        if (Volatile.Read(ref _disposed) != 0)
        {
            _pendingSizes.Clear();
            return;
        }

        while (_pendingSizes.TryDequeue(out var item))
        {
            if (item.Token.IsCancellationRequested)
            {
                continue;
            }

            // 大小只顯示於清單列，不需重算選取詳情
            item.Row.RawSizeBytes = item.Bytes;
            item.Row.Size = item.Formatted;
        }
    }

    private void TriggerBackgroundSizeBackfill()
    {
        var token = _sizeCalculation.Next();

        var targets = Servers.Select(s => (Row: s, s.Path)).ToList();

        _ = RunSafeAsync(() => Task.Run(async () =>
        {
            try
            {
                // 最多同時計算 2 個伺服器目錄，避免磁碟 I/O 壅塞
                await Parallel.ForEachAsync(targets, new ParallelOptions { MaxDegreeOfParallelism = 2, CancellationToken = token }, async (target, ct) =>
                {
                    try
                    {
                        long bytes = await _directorySizeService.CalculateServerSizeAsync(target.Path, ct).ConfigureAwait(false);
                        string formatted = bytes <= 0 ? "-" : UnitFormatter.FormatBytes(bytes);

                        _pendingSizes.Enqueue((target.Row, bytes, formatted, token));
                        if (Interlocked.Exchange(ref _sizeApplyScheduled, 1) == 0)
                        {
                            _dispatcher.PostToUi(ApplyPendingSizes);
                        }
                    }
                    catch (Exception ex) when (ex is not OperationCanceledException)
                    {
                        Logger.Warning(ex, "非同步計算伺服器目錄大小失敗（{Path}）", target.Path);
                    }
                }).ConfigureAwait(false);
            }
            catch (OperationCanceledException)
            {
                Logger.Information("伺服器目錄大小背景計算已取消");
            }
        }, token), "伺服器目錄大小背景計算", Logger);
    }
}
