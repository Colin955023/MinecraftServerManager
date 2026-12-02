using System.Collections.Concurrent;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;

namespace MinecraftServerManager.Presentation.Services;

/// <summary>每台伺服器獨立計時的排程備份服務：僅於執行且就緒期間執行，結束或關閉管理器時取消</summary>
public sealed class ScheduledBackupService : IScheduledBackupService
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ScheduledBackupService));

    private readonly TimeProvider _timeProvider;
    private readonly IServerRuntimeHost _runtimeHost;
    private readonly LiveBackupCoordinator _liveBackup;
    private readonly IServerManager _serverManager;
    private readonly IServerBackupService _backupService;
    private readonly INotificationService _notifications;
    private readonly Lock _lock = new();
    private readonly Dictionary<string, ServerSchedule> _schedules = new(StringComparer.OrdinalIgnoreCase);
    private readonly Dictionary<string, long> _generations = new(StringComparer.OrdinalIgnoreCase);
    private readonly HashSet<Task> _pendingTasks = [];
    private readonly ConcurrentDictionary<string, byte> _missingPathWarned = new(StringComparer.OrdinalIgnoreCase);
    private int _disposed;

    public ScheduledBackupService(
        TimeProvider timeProvider,
        IServerRuntimeHost runtimeHost,
        LiveBackupCoordinator liveBackup,
        IServerManager serverManager,
        IServerBackupService backupService,
        INotificationService notifications)
    {
        ArgumentNullException.ThrowIfNull(timeProvider);
        ArgumentNullException.ThrowIfNull(runtimeHost);
        ArgumentNullException.ThrowIfNull(liveBackup);
        ArgumentNullException.ThrowIfNull(serverManager);
        ArgumentNullException.ThrowIfNull(backupService);
        ArgumentNullException.ThrowIfNull(notifications);

        _timeProvider = timeProvider;
        _runtimeHost = runtimeHost;
        _liveBackup = liveBackup;
        _serverManager = serverManager;
        _backupService = backupService;
        _notifications = notifications;

        _runtimeHost.ServerStateChanged += OnServerStateChanged;
    }

    public event Action<string, bool>? ScheduleChanged;

    public DateTimeOffset? GetNextScheduledBackupUtc(string serverName)
    {
        if (string.IsNullOrWhiteSpace(serverName))
        {
            return null;
        }

        lock (_lock)
        {
            return _schedules.TryGetValue(serverName, out var schedule) ? schedule.NextRunUtc : null;
        }
    }

    public async Task ReloadScheduleAsync(string serverName, CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);
        if (Volatile.Read(ref _disposed) != 0)
        {
            return;
        }

        _missingPathWarned.TryRemove(serverName, out _);
        long generation = CancelScheduleAndAdvanceGeneration(serverName, out var previous);
        if (previous is not null)
        {
            await WaitQuietlyAsync(previous).ConfigureAwait(false);
            previous.Release();
        }

        var runtime = _runtimeHost.GetRuntime(serverName);
        if (!runtime.IsRunning || !runtime.IsReady)
        {
            ScheduleChanged?.Invoke(serverName, false);
            return;
        }

        await StartScheduleIfConfiguredAsync(serverName, generation, cancellationToken).ConfigureAwait(false);
    }

    public async ValueTask DisposeAsync()
    {
        if (Interlocked.Exchange(ref _disposed, 1) != 0)
        {
            return;
        }

        _runtimeHost.ServerStateChanged -= OnServerStateChanged;

        ServerSchedule[] active;
        lock (_lock)
        {
            active = [.. _schedules.Values];
            _schedules.Clear();
            _generations.Clear();
        }

        foreach (var schedule in active)
        {
            await schedule.Cts.CancelAsync().ConfigureAwait(false);
        }

        foreach (var schedule in active)
        {
            await WaitQuietlyAsync(schedule).ConfigureAwait(false);
            schedule.Release();
        }

        while (true)
        {
            Task[] pending;
            lock (_lock)
            {
                if (_pendingTasks.Count == 0)
                {
                    break;
                }

                pending = [.. _pendingTasks];
            }

            foreach (var task in pending)
            {
                await WaitTaskQuietlyAsync(task).ConfigureAwait(false);
            }
        }
    }

    private void OnServerStateChanged(string serverName)
    {
        if (Volatile.Read(ref _disposed) != 0 || string.IsNullOrWhiteSpace(serverName))
        {
            return;
        }

        var runtime = _runtimeHost.GetRuntime(serverName);
        if (!runtime.IsRunning)
        {
            _missingPathWarned.TryRemove(serverName, out _);
            CancelScheduleAndAdvanceGeneration(serverName, out var previous);
            if (previous is not null)
            {
                TrackTask(DisposeStoppedScheduleAsync(previous));
                ScheduleChanged?.Invoke(serverName, false);
            }

            return;
        }

        if (!runtime.IsReady)
        {
            return;
        }

        long generation;
        lock (_lock)
        {
            if (Volatile.Read(ref _disposed) != 0 || _schedules.ContainsKey(serverName))
            {
                return;
            }

            generation = NextGenerationLocked(serverName);
        }

        TrackTask(Task.Run(() => StartScheduleForReadyEventAsync(serverName, generation)));
    }

    private async Task StartScheduleForReadyEventAsync(string serverName, long generation)
    {
        try
        {
            await StartScheduleIfConfiguredAsync(serverName, generation, CancellationToken.None).ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            Logger.Information("啟動伺服器「{Server}」排程備份已取消", serverName);
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "啟動伺服器「{Server}」排程備份失敗", serverName);
        }
    }

    private async Task StartScheduleIfConfiguredAsync(string serverName, long generation, CancellationToken cancellationToken)
    {
        ServerConfig? config = await _serverManager.GetServerAsync(serverName, cancellationToken).ConfigureAwait(false);
        if (config is null || config.BackupIntervalHours <= 0)
        {
            ScheduleChanged?.Invoke(serverName, false);
            return;
        }

        var runtime = _runtimeHost.GetRuntime(serverName);
        if (!runtime.IsRunning || !runtime.IsReady)
        {
            ScheduleChanged?.Invoke(serverName, false);
            return;
        }

        var period = TimeSpan.FromHours(config.BackupIntervalHours);
        ServerSchedule? schedule = new(period, _timeProvider.GetUtcNow() + period, _timeProvider);
        Task? trackedLoop = null;
        try
        {
            lock (_lock)
            {
                if (Volatile.Read(ref _disposed) != 0 ||
                    !_generations.TryGetValue(serverName, out long currentGen) ||
                    currentGen != generation)
                {
                    return;
                }

                _schedules[serverName] = schedule;
                Task loopTask = RunLoopAsync(serverName, schedule, schedule.Cts.Token);
                schedule.LoopTask = loopTask;
                if (!loopTask.IsCompleted)
                {
                    _pendingTasks.Add(loopTask);
                    trackedLoop = loopTask;
                }

                schedule = null;
            }
        }
        finally
        {
            schedule?.Release();
        }

        if (trackedLoop is not null)
        {
            AttachUntrackContinuation(trackedLoop);
        }

        Logger.Information("伺服器「{Server}」已啟動排程備份，每 {Hours} 小時執行一次", serverName, config.BackupIntervalHours);
        ScheduleChanged?.Invoke(serverName, false);
    }

    private async Task RunLoopAsync(string serverName, ServerSchedule schedule, CancellationToken cancellationToken)
    {
        try
        {
            using (schedule.Timer)
            {
                while (await schedule.Timer.WaitForNextTickAsync(cancellationToken).ConfigureAwait(false))
                {
                    lock (_lock)
                    {
                        schedule.NextRunUtc = _timeProvider.GetUtcNow() + schedule.Period;
                    }

                    ScheduleChanged?.Invoke(serverName, false);

                    bool keepRunning = await ExecuteScheduledBackupAsync(serverName, cancellationToken).ConfigureAwait(false);
                    if (!keepRunning)
                    {
                        break;
                    }
                }
            }
        }
        catch (OperationCanceledException) when (cancellationToken.IsCancellationRequested)
        {
            Logger.Information("伺服器「{Server}」排程備份已停止", serverName);
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "伺服器「{Server}」排程備份迴圈異常終止", serverName);
        }
        finally
        {
            bool removed = false;
            lock (_lock)
            {
                if (_schedules.TryGetValue(serverName, out var current) && ReferenceEquals(current, schedule))
                {
                    _schedules.Remove(serverName);
                    removed = true;
                }
            }

            if (removed)
            {
                schedule.Release();
                ScheduleChanged?.Invoke(serverName, false);
            }
        }
    }

    private async Task<bool> ExecuteScheduledBackupAsync(string serverName, CancellationToken cancellationToken)
    {
        var runtime = _runtimeHost.GetRuntime(serverName);
        if (!runtime.IsRunning || !runtime.IsReady)
        {
            return false;
        }

        ServerConfig? config = await _serverManager.GetServerAsync(serverName, cancellationToken).ConfigureAwait(false);
        if (config is null || config.BackupIntervalHours <= 0)
        {
            return false;
        }

        if (string.IsNullOrWhiteSpace(config.BackupPath))
        {
            if (_missingPathWarned.TryAdd(serverName, 0))
            {
                Logger.Warning("伺服器「{Server}」已啟用排程備份，但尚未設定外部備份資料夾，略過排程備份", serverName);
                _notifications.Notify($"伺服器「{serverName}」尚未設定外部備份資料夾，已略過排程備份", NotificationType.Warning);
            }

            return true;
        }

        if (await _backupService.ValidateBackupDestinationAsync(config.BackupPath, cancellationToken).ConfigureAwait(false) is { } violation)
        {
            Logger.Warning("伺服器「{Server}」排程備份路徑無效：{Reason}", serverName, violation);
            _notifications.Notify($"伺服器「{serverName}」排程備份失敗：{violation}", NotificationType.Warning);
            return true;
        }

        if (_liveBackup.IsBackingUp(serverName) || _liveBackup.IsStopping(serverName))
        {
            Logger.Information("伺服器「{Server}」正在備份或停止，略過本次排程備份", serverName);
            return true;
        }

        try
        {
            string destinationPath = await _backupService.PrepareBackupFilePathAsync(serverName, config.BackupPath, cancellationToken).ConfigureAwait(false);
            ServerBackupResult result = await _liveBackup.CreateBackupAsync(serverName, destinationPath, progress: null, cancellationToken: cancellationToken).ConfigureAwait(false);
            Logger.Information("伺服器「{Server}」排程備份成功：{File}", serverName, result.Backup.FileName);
            if (result.SkippedFiles.Count > 0)
            {
                Logger.Warning("伺服器「{Server}」排程備份略過 {Count} 個使用中的檔案：{Files}", serverName, result.SkippedFiles.Count, string.Join(", ", result.SkippedFiles));
                _notifications.Notify($"伺服器「{serverName}」排程備份已完成，但略過 {result.SkippedFiles.Count} 個使用中的檔案（清單見日誌）", NotificationType.Warning);
            }

            ScheduleChanged?.Invoke(serverName, true);
        }
        catch (OperationCanceledException) when (cancellationToken.IsCancellationRequested)
        {
            throw;
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "伺服器「{Server}」排程備份失敗", serverName);
            _notifications.Notify($"伺服器「{serverName}」排程備份失敗：{ex.Message}", NotificationType.Warning);
        }

        return true;
    }

    private long CancelScheduleAndAdvanceGeneration(string serverName, out ServerSchedule? previous)
    {
        long generation;
        lock (_lock)
        {
            generation = NextGenerationLocked(serverName);
            _schedules.Remove(serverName, out previous);
        }

        previous?.Cts.Cancel();
        return generation;
    }

    private void TrackTask(Task task)
    {
        if (task.IsCompleted)
        {
            return;
        }

        lock (_lock)
        {
            _pendingTasks.Add(task);
        }

        AttachUntrackContinuation(task);
    }

    private void AttachUntrackContinuation(Task task)
    {
        _ = task.ContinueWith(
            static (completed, state) => ((ScheduledBackupService)state!).UntrackTask(completed),
            this,
            CancellationToken.None,
            TaskContinuationOptions.ExecuteSynchronously,
            TaskScheduler.Default);
    }

    private void UntrackTask(Task task)
    {
        lock (_lock)
        {
            _pendingTasks.Remove(task);
        }
    }

    private long NextGenerationLocked(string serverName)
    {
        long next = _generations.TryGetValue(serverName, out long current) ? current + 1 : 1;
        _generations[serverName] = next;
        return next;
    }

    private static async Task DisposeStoppedScheduleAsync(ServerSchedule schedule)
    {
        await WaitQuietlyAsync(schedule).ConfigureAwait(false);
        schedule.Release();
    }

    private static Task WaitQuietlyAsync(ServerSchedule schedule) =>
        schedule.LoopTask is { } loop ? WaitTaskQuietlyAsync(loop) : Task.CompletedTask;

    private static async Task WaitTaskQuietlyAsync(Task task)
    {
        try
        {
            await task.ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            Logger.Information("等待已取消的排程備份工作結束");
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "等待排程備份工作結束時發生例外");
        }
    }

    private sealed class ServerSchedule(TimeSpan period, DateTimeOffset nextRunUtc, TimeProvider timeProvider)
    {
        private int _released;

        public TimeSpan Period { get; } = period;
        public DateTimeOffset NextRunUtc { get; set; } = nextRunUtc;
        public CancellationTokenSource Cts { get; } = new();
        public PeriodicTimer Timer { get; } = new(period, timeProvider);
        public Task? LoopTask { get; set; }

        public void Release()
        {
            if (Interlocked.Exchange(ref _released, 1) != 0)
            {
                return;
            }

            Timer.Dispose();
            Cts.Dispose();
        }
    }
}
