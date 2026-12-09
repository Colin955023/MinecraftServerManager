using System.Buffers;
using System.Collections.Concurrent;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.Logging;

namespace MinecraftServerManager.Presentation.Services;

/// <summary>建立備份：伺服器執行中時先暫停自動存檔並強制寫入世界，備份結束一定恢復自動存檔</summary>
public sealed partial class LiveBackupCoordinator
{
    /// <summary>等待伺服器完成存檔的上限</summary>
    public static readonly TimeSpan SaveTimeout = TimeSpan.FromSeconds(60);

    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(LiveBackupCoordinator));

    // 1.13 起為「Saved the game」，更舊版本為「Saved the world」
    private static readonly SearchValues<string> SavedMarkers =
        SearchValues.Create(["Saved the game", "Saved the world"], StringComparison.OrdinalIgnoreCase);

    private static readonly SearchValues<string> UnknownCommandMarkers =
        SearchValues.Create(["Unknown or incomplete command", "Unknown command"], StringComparison.OrdinalIgnoreCase);

    private readonly INotificationService _notifications;
    private readonly IServerBackupService _backupService;
    private readonly IServerRuntimeHost _runtimeHost;
    private readonly IRunningServerRegistry _registry;
    private readonly TimeProvider _timeProvider;
    private readonly ConcurrentDictionary<string, TaskCompletionSource> _active = new(StringComparer.OrdinalIgnoreCase);
    private readonly ConcurrentDictionary<string, byte> _stopping = new(StringComparer.OrdinalIgnoreCase);

    public LiveBackupCoordinator(
        INotificationService notifications,
        IServerBackupService backupService,
        IServerRuntimeHost runtimeHost,
        IRunningServerRegistry registry,
        TimeProvider timeProvider)
    {
        ArgumentNullException.ThrowIfNull(notifications);
        ArgumentNullException.ThrowIfNull(backupService);
        ArgumentNullException.ThrowIfNull(runtimeHost);
        ArgumentNullException.ThrowIfNull(registry);
        ArgumentNullException.ThrowIfNull(timeProvider);

        _notifications = notifications;
        _backupService = backupService;
        _runtimeHost = runtimeHost;
        _registry = registry;
        _timeProvider = timeProvider;
    }

    private enum SaveOutcome
    {
        Saved,
        UnknownCommand,
    }

    /// <summary>指定伺服器是否正在備份</summary>
    public bool IsBackingUp(string serverName) => _active.ContainsKey(serverName);

    /// <summary>指定伺服器是否正在停止（停止期間不接受新備份）</summary>
    public bool IsStopping(string serverName) => _stopping.ContainsKey(serverName);

    /// <summary>登記伺服器停止中，釋放前拒絕新備份；須先登記再檢查 <see cref="IsBackingUp"/>，備份端則先登記再檢查停止中，兩者不會同時通過</summary>
    public IDisposable BeginStopping(string serverName)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);
        return _stopping.TryAdd(serverName, 0) ? new StoppingScope(_stopping, serverName) : NoOpScope.Instance;
    }

    /// <summary>等待指定伺服器進行中的備份（含恢復自動存檔）結束；沒有備份時立即完成</summary>
    public Task WaitForIdleAsync(string serverName) =>
        _active.TryGetValue(serverName, out var done) ? done.Task : Task.CompletedTask;

    /// <summary>建立備份；伺服器停止時離線備份，執行中則暫停自動存檔後備份</summary>
    public async Task<ServerBackupResult> CreateBackupAsync(
        string serverName,
        string destinationPath,
        IProgress<ServerBackupProgressReport>? progress = null,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverName);
        var done = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        if (!_active.TryAdd(serverName, done))
        {
            throw new InvalidOperationException($"伺服器「{serverName}」正在備份中");
        }

        try
        {
            if (IsStopping(serverName))
            {
                throw new InvalidOperationException($"伺服器「{serverName}」正在停止，無法備份");
            }

            var runtime = _runtimeHost.GetRuntime(serverName);
            if (!runtime.IsRunning)
            {
                return await _backupService.CreateBackupAsync(serverName, BackupMode.Offline, destinationPath, progress: progress, cancellationToken: cancellationToken).ConfigureAwait(false);
            }

            if (!runtime.IsReady)
            {
                throw new InvalidOperationException($"伺服器「{serverName}」尚在啟動中，請待就緒後再備份");
            }

            return await CreateLiveBackupAsync(serverName, runtime, destinationPath, progress, cancellationToken).ConfigureAwait(false);
        }
        finally
        {
            _active.TryRemove(serverName, out _);
            done.SetResult();
        }
    }

    private async Task<ServerBackupResult> CreateLiveBackupAsync(
        string serverName,
        IServerRuntime runtime,
        string destinationPath,
        IProgress<ServerBackupProgressReport>? progress,
        CancellationToken cancellationToken)
    {
        // 先寫入登記檔：管理器若在備份途中結束，下次啟動可提醒自動存檔可能仍關閉
        await _registry.SetLiveBackupActiveAsync(serverName, true).ConfigureAwait(false);
        try
        {
            await FlushWorldAsync(runtime, cancellationToken).ConfigureAwait(false);
            Logger.Information("伺服器「{Server}」已暫停自動存檔，開始執行中備份", serverName);
            return await _backupService.CreateBackupAsync(serverName, BackupMode.Live, destinationPath, progress: progress, cancellationToken: cancellationToken).ConfigureAwait(false);
        }
        finally
        {
            if (await ResumeAutoSaveAsync(serverName, runtime).ConfigureAwait(false))
            {
                await _registry.SetLiveBackupActiveAsync(serverName, false).ConfigureAwait(false);
            }
        }
    }

    /// <summary>送出 save-off 與 save-all flush 並等待存檔完成；舊版不支援 flush 時改送 save-all</summary>
    private async Task FlushWorldAsync(IServerRuntime runtime, CancellationToken cancellationToken)
    {
        using var timeout = new CancellationTokenSource(SaveTimeout, _timeProvider);
        using var linked = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken, timeout.Token);
        try
        {
            await SendAsync(runtime, "save-off", linked.Token).ConfigureAwait(false);
            using var waiter = new SaveOutputWaiter(runtime);
            await SendAsync(runtime, "save-all flush", linked.Token).ConfigureAwait(false);
            if (await waiter.WaitAsync(linked.Token).ConfigureAwait(false) == SaveOutcome.UnknownCommand)
            {
                waiter.Reset();
                await SendAsync(runtime, "save-all", linked.Token).ConfigureAwait(false);
                if (await waiter.WaitAsync(linked.Token).ConfigureAwait(false) == SaveOutcome.UnknownCommand)
                {
                    throw new InvalidOperationException("伺服器不支援 save-all 指令，無法於執行中備份");
                }
            }
        }
        catch (OperationCanceledException) when (timeout.IsCancellationRequested && !cancellationToken.IsCancellationRequested)
        {
            throw new TimeoutException($"伺服器未在 {SaveTimeout.TotalSeconds:0} 秒內完成存檔，已中止備份");
        }
    }

    private static async Task SendAsync(IServerRuntime runtime, string command, CancellationToken cancellationToken)
    {
        if (!await runtime.SendCommandAsync(command, cancellationToken).ConfigureAwait(false))
        {
            throw new InvalidOperationException($"無法傳送 {command} 指令至伺服器");
        }
    }

    /// <summary>不論備份結果都恢復自動存檔；成功或伺服器已停止時回傳 true，失敗時提示使用者手動輸入 save-on 並回傳 false</summary>
    private async Task<bool> ResumeAutoSaveAsync(string serverName, IServerRuntime runtime)
    {
        if (!runtime.IsRunning)
        {
            return true;
        }

        try
        {
            if (await runtime.SendCommandAsync("save-on", CancellationToken.None).ConfigureAwait(false))
            {
                Logger.Information("伺服器「{Server}」已恢復自動存檔", serverName);
                return true;
            }

            Logger.Warning("伺服器「{Server}」未接受 save-on 指令", serverName);
        }
        catch (Exception ex) when (ProcessControlExceptions.IsExpected(ex))
        {
            Logger.Error(ex, "恢復伺服器「{Server}」自動存檔失敗", serverName);
        }

        _notifications.Notify($"無法恢復伺服器「{serverName}」的自動存檔，請於主控台輸入 save-on", NotificationType.Warning);
        return false;
    }

    private sealed class StoppingScope(ConcurrentDictionary<string, byte> stopping, string serverName) : IDisposable
    {
        private int _disposed;

        public void Dispose()
        {
            if (Interlocked.Exchange(ref _disposed, 1) == 0)
            {
                stopping.TryRemove(serverName, out _);
            }
        }
    }

    private sealed class NoOpScope : IDisposable
    {
        public static readonly NoOpScope Instance = new();

        public void Dispose()
        {
        }
    }

    /// <summary>訂閱主控台輸出，等待存檔完成或指令不支援的訊息；伺服器結束時失敗</summary>
    private sealed partial class SaveOutputWaiter : IDisposable
    {
        private readonly IServerRuntime _runtime;
        private TaskCompletionSource<SaveOutcome> _source = NewSource();

        public SaveOutputWaiter(IServerRuntime runtime)
        {
            _runtime = runtime;
            _runtime.OutputLineReceived += OnOutputLine;
            _runtime.ServerExited += OnExited;
        }

        public Task<SaveOutcome> WaitAsync(CancellationToken cancellationToken) =>
            Volatile.Read(ref _source).Task.WaitAsync(cancellationToken);

        public void Reset() => Volatile.Write(ref _source, NewSource());

        public void Dispose()
        {
            _runtime.OutputLineReceived -= OnOutputLine;
            _runtime.ServerExited -= OnExited;
        }

        private static TaskCompletionSource<SaveOutcome> NewSource() => new(TaskCreationOptions.RunContinuationsAsynchronously);

        private void OnOutputLine(string line)
        {
            ReadOnlySpan<char> text = line;
            if (IsChatLine(text))
            {
                return;
            }

            if (text.ContainsAny(SavedMarkers))
            {
                Volatile.Read(ref _source).TrySetResult(SaveOutcome.Saved);
            }
            else if (text.ContainsAny(UnknownCommandMarkers))
            {
                Volatile.Read(ref _source).TrySetResult(SaveOutcome.UnknownCommand);
            }
        }

        /// <summary>避開玩家聊天輸出（例如「&lt;玩家&gt; ...」或「&gt; ...」），防止誤判為伺服器存檔完成</summary>
        private static bool IsChatLine(ReadOnlySpan<char> line)
        {
            int prefixEnd = line.IndexOf("]: ", StringComparison.Ordinal);
            ReadOnlySpan<char> message = (prefixEnd >= 0 ? line[(prefixEnd + 3)..] : line).TrimStart();
            if (message.IsEmpty)
            {
                return false;
            }

            if (message.Contains("> ", StringComparison.Ordinal))
            {
                return true;
            }

            return message[0] == '<' && message.IndexOf('>') > 0;
        }

        private void OnExited(int exitCode) =>
            Volatile.Read(ref _source).TrySetException(new InvalidOperationException($"伺服器於存檔期間結束（結束代碼 {exitCode}），已中止備份"));
    }
}
