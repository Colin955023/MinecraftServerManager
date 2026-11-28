using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Servers;

/// <summary>執行中伺服器行程登記，以 PID 與啟動時間辨識遺留行程</summary>
public sealed class RunningServerRegistry : IRunningServerRegistry
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(RunningServerRegistry));
    private static readonly TimeSpan StartTimeTolerance = TimeSpan.FromSeconds(1);

    private readonly string _filePath;
    private readonly IProcessInspector _inspector;
    private readonly Dictionary<string, TrackedServerProcess> _session = new(StringComparer.OrdinalIgnoreCase);
    private readonly HashSet<string> _removed = new(StringComparer.OrdinalIgnoreCase);
    private readonly Lock _lock = new();

    // 以單一鏈式工作序列化背景寫入，確保最後寫入者為最新狀態
    private Task _writeChain = Task.CompletedTask;

    // 已排入但尚未開始的一般寫入；開始時才擷取快照，故可合併後續變更
    private bool _plainWriteQueued;

    public RunningServerRegistry(string userDataDirectory, IProcessInspector inspector)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(userDataDirectory);
        ArgumentNullException.ThrowIfNull(inspector);
        _filePath = Path.Combine(userDataDirectory, "running_servers.json");
        _inspector = inspector;
    }

    public void Record(string serverName, int pid)
    {
        ProcessStartTime query = _inspector.QueryStartTime(pid);
        if (query is not { Status: ProcessStartTimeStatus.Found, Value: { } startTime })
        {
            Logger.Warning("無法取得伺服器「{Server}」行程 (PID: {Pid}) 的啟動時間（{Status}），略過登記", serverName, pid, query.Status);
            return;
        }

        lock (_lock)
        {
            _session[serverName] = new TrackedServerProcess(serverName, pid, startTime.UtcTicks, LiveBackupActive: false);
            _removed.Remove(serverName);
            QueueWriteLockedAsync();
        }
    }

    public Task SetLiveBackupActiveAsync(string serverName, bool active)
    {
        lock (_lock)
        {
            if (!_session.TryGetValue(serverName, out var entry) || entry.LiveBackupActive == active)
            {
                return Task.CompletedTask;
            }

            _session[serverName] = entry with { LiveBackupActive = active };
            return QueueWriteLockedAsync();
        }
    }

    public void Remove(string serverName)
    {
        lock (_lock)
        {
            _session.Remove(serverName);
            _removed.Add(serverName);
            QueueWriteLockedAsync();
        }
    }

    public Task<IReadOnlyList<TrackedServerProcess>> FindOrphansAsync(CancellationToken cancellationToken = default) =>
        Task.Run<IReadOnlyList<TrackedServerProcess>>(async () =>
        {
            var tracked = ReadFile();
            if (tracked.Count == 0)
            {
                return [];
            }

            HashSet<string> sessionNames;
            lock (_lock)
            {
                sessionNames = new HashSet<string>(_session.Keys, StringComparer.OrdinalIgnoreCase);
            }

            // 查詢作業系統行程資訊較慢，於鎖外進行
            // 拒絕存取時無法確認身分，保留紀錄交由使用者決定
            var survivors = tracked.Where(e => !sessionNames.Contains(e.ServerName) && MatchProcess(e) is not ProcessMatch.Gone).ToList();
            if (survivors.Count != tracked.Count)
            {
                var dead = tracked.Except(survivors).ToHashSet();
                Task write;
                lock (_lock)
                {
                    write = QueueWriteLockedAsync(dead.Contains);
                }

                await write.ConfigureAwait(false);
            }

            return survivors;
        }, cancellationToken);

    public Task<bool> TerminateAsync(TrackedServerProcess process, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(process);
        return Task.Run(async () =>
        {
            bool success = MatchProcess(process) is ProcessMatch.Gone || _inspector.KillProcessTree(process.Pid, new DateTimeOffset(process.StartTimeUtcTicks, TimeSpan.Zero), StartTimeTolerance);
            if (!success)
            {
                Logger.Warning("無法終止遺留伺服器「{Server}」行程 (PID: {Pid})", process.ServerName, process.Pid);
            }

            if (success)
            {
                Task write;
                lock (_lock)
                {
                    write = QueueWriteLockedAsync(e => string.Equals(e.ServerName, process.ServerName, StringComparison.OrdinalIgnoreCase) && e.Pid == process.Pid);
                }

                await write.ConfigureAwait(false);
            }

            return success;
        }, cancellationToken);
    }

    public Task FlushAsync()
    {
        lock (_lock)
        {
            return _writeChain;
        }
    }

    private enum ProcessMatch
    {
        Same,
        Gone,
        Unknown,
    }

    private ProcessMatch MatchProcess(TrackedServerProcess entry)
    {
        ProcessStartTime query = _inspector.QueryStartTime(entry.Pid);
        switch (query.Status)
        {
            case ProcessStartTimeStatus.Found:
                return Math.Abs(query.Value!.Value.UtcTicks - entry.StartTimeUtcTicks) <= StartTimeTolerance.Ticks ? ProcessMatch.Same : ProcessMatch.Gone;
            case ProcessStartTimeStatus.AccessDenied:
                Logger.Warning("無權限查詢伺服器「{Server}」行程 (PID: {Pid})，保留登記紀錄", entry.ServerName, entry.Pid);
                return ProcessMatch.Unknown;
            default:
                return ProcessMatch.Gone;
        }
    }

    private List<TrackedServerProcess> ReadFile() =>
        JsonCodec.TryReadFile<List<TrackedServerProcess>>(_filePath) ?? [];

    private bool Persist(List<TrackedServerProcess> entries)
    {
        if (AtomicFileWriter.WriteJson(_filePath, entries, durable: true))
        {
            return true;
        }

        Logger.Warning("寫入伺服器行程登記檔失敗: {Path}", _filePath);
        return false;
    }

    /// <summary>排入背景寫入：鎖內擷取目前工作階段快照，鎖外由寫入鏈序列化讀寫，避免磁碟 I/O 阻塞呼叫端；呼叫端須已持有 _lock</summary>
    private Task QueueWriteLockedAsync(Func<TrackedServerProcess, bool>? discard = null)
    {
        if (discard is null)
        {
            if (_plainWriteQueued)
            {
                return _writeChain;
            }

            _plainWriteQueued = true;
        }

        _writeChain = _writeChain.ContinueWith(
            _ =>
            {
                try
                {
                    List<TrackedServerProcess> sessionSnapshot;
                    HashSet<string> removedSnapshot;
                    lock (_lock)
                    {
                        if (discard is null)
                        {
                            _plainWriteQueued = false;
                        }

                        sessionSnapshot = [.. _session.Values];
                        removedSnapshot = new HashSet<string>(_removed, StringComparer.OrdinalIgnoreCase);
                    }

                    var sessionNames = sessionSnapshot.Select(static e => e.ServerName).ToHashSet(StringComparer.OrdinalIgnoreCase);
                    var merged = ReadFile()
                        .Where(e => !sessionNames.Contains(e.ServerName) && !removedSnapshot.Contains(e.ServerName) && discard?.Invoke(e) != true)
                        .Concat(sessionSnapshot)
                        .ToList();
                    if (Persist(merged))
                    {
                        // 已自檔案移除者不必再追蹤；期間重新登記者已不在 _removed 內
                        lock (_lock)
                        {
                            _removed.ExceptWith(removedSnapshot);
                        }
                    }
                }
                catch (Exception ex)
                {
                    // 寫入鏈須持續可用，失敗記錄後不中斷後續寫入
                    Logger.Warning(ex, "更新伺服器行程登記檔失敗: {Path}", _filePath);
                }
            },
            CancellationToken.None,
            TaskContinuationOptions.None,
            TaskScheduler.Default);
        return _writeChain;
    }
}
