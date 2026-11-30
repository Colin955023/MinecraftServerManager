using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Servers;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Logging;

namespace MinecraftServerManager.Infrastructure.Servers;

public sealed class ServerRuntime : IServerRuntime
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ServerRuntime));

    private static readonly TimeSpan MonitorDisposeTimeout = TimeSpan.FromSeconds(5);

    private readonly IProcessRunner _processRunner;
    // 序列化 StartAsync 與 DisposeAsync，避免同時啟動兩個行程或啟動中途被處置
    private readonly SemaphoreSlim _stateGate = new(1, 1);
    private readonly Lock _lifecycleEventLock = new();

    // MonitorExitAsync 於背景執行緒將其設為 null，讀取端一律先取區域快照
    private volatile IManagedProcess? _process;
    private volatile bool _disposed;
    private volatile bool _isStarting;
    // 0 = 未就緒，1 = 已就緒；以 Interlocked 確保 ServerReady 僅觸發一次
    private int _isReady;
    private bool _startedEventRaised;
    private bool _readyEventPending;
    private long _startedTimestamp;
    private int? _lastExitCode;
    private Task? _monitorTask;

    public ServerRuntime(IProcessRunner processRunner)
    {
        ArgumentNullException.ThrowIfNull(processRunner);
        _processRunner = processRunner;
    }

    public int Pid => _process?.Pid ?? 0;
    public bool IsRunning => _process is { HasExited: false };
    internal bool IsActive => IsRunning || _isStarting;
    internal bool IsDisposed => _disposed;
    public bool HasExited => !IsRunning;
    public bool IsReady => Volatile.Read(ref _isReady) != 0;
    public long? StartedTimestamp => Interlocked.Read(ref _startedTimestamp) is var ts and not 0 ? ts : null;
    public int? ExitCode => _process?.ExitCode ?? _lastExitCode;
    public long? GetWorkingSet64() => _process?.GetWorkingSet64();

    public event Action<string>? OutputLineReceived;
    public event Action<int>? ServerStarted;
    public event Action<int>? ServerExited;
    public event Action? ServerReady;

    public async Task StartAsync(ServerLaunchPlan plan, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(plan);
        await _stateGate.WaitAsync(cancellationToken).ConfigureAwait(false);
        _isStarting = true;
        try
        {
            await StartCoreAsync(plan, cancellationToken).ConfigureAwait(false);
        }
        finally
        {
            _isStarting = false;
            _stateGate.Release();
        }
    }

    private async Task StartCoreAsync(ServerLaunchPlan plan, CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        if (IsRunning)
        {
            Logger.Warning("嘗試啟動伺服器但已有行程在執行中 (PID: {Pid})", Pid);
            throw new InvalidOperationException("伺服器行程已在執行中");
        }

        lock (_lifecycleEventLock)
        {
            _startedEventRaised = false;
            _readyEventPending = false;
        }

        Interlocked.Exchange(ref _isReady, 0);
        _lastExitCode = null;
        string stableDir = SafeFileSystem.ResolveStableDirectory(plan.WorkingDirectory);

        if (plan.IsScript)
        {
            string fullScriptPath = ResolveScriptPath(stableDir, plan.JavaExecutable);

            if (!SafeFileSystem.IsPathWithin(stableDir, fullScriptPath, strict: false))
            {
                throw new SafeFileSystemException($"偵測到非法的啟動腳本路徑超出邊界：{plan.JavaExecutable}");
            }

            if (!SafeScriptValidator.ValidateScriptContent(fullScriptPath, stableDir))
            {
                throw new InvalidOperationException($"啟動腳本「{plan.JavaExecutable}」未通過安全性檢驗");
            }
        }

        Logger.Information("啟動伺服器行程 (目錄: {Directory}, Java: {Java}, 參數量: {ArgCount})", stableDir, plan.JavaExecutable, plan.Arguments.Count);

        var spec = new ProcessStartSpec(
            FileName: plan.JavaExecutable,
            Arguments: plan.Arguments,
            WorkingDirectory: stableDir,
            Environment: JvmOptionPolicy.CreateJavaProcessEnvironment(plan.Environment));

        var started = await _processRunner.StartAsync(
            spec,
            outputLineObserved: OnOutputLineObserved,
            cancellationToken: cancellationToken).ConfigureAwait(false);
        started.OutputReceived += OnOutputReceived;
        _process = started;
        Interlocked.Exchange(ref _startedTimestamp, System.Diagnostics.Stopwatch.GetTimestamp());
        string serverName = plan.ServerName ?? Path.GetFileName(stableDir);
        Logger.Information("伺服器「{Server}」行程已啟動，PID: {Pid}", serverName, started.Pid);

        // 先觸發 ServerStarted 再啟動結束監控：行程立即結束時，結束事件才不會早於啟動事件
        RaiseServerStartedSafely(started.Pid);
        _monitorTask = MonitorExitAsync(started);

        bool raisePendingReady;
        lock (_lifecycleEventLock)
        {
            _startedEventRaised = true;
            raisePendingReady = _readyEventPending && !_disposed && Volatile.Read(ref _isReady) != 0;
            _readyEventPending = false;
        }

        if (raisePendingReady)
        {
            RaiseServerReadySafely();
        }
    }

    public async Task<bool> SendCommandAsync(string command, CancellationToken cancellationToken = default)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);
        ArgumentNullException.ThrowIfNull(command);

        var proc = _process;
        if (proc is not { HasExited: false })
        {
            Logger.Warning("傳送指令失敗，伺服器未在執行狀態");
            return false;
        }

        try
        {
            // 僅記錄指令名稱，不記錄參數（可能含玩家名稱等個資）
            var trimmed = command.AsSpan().TrimStart();
            int space = trimmed.IndexOf(' ');
            Logger.Information("傳送伺服器主控台指令: {Command}", (space < 0 ? trimmed : trimmed[..space]).ToString());
            await proc.WriteLineAsync(command, cancellationToken).ConfigureAwait(false);
            return true;
        }
        catch (OperationCanceledException)
        {
            // 呼叫端取消屬預期流程，不記為錯誤
            Logger.Information("傳送伺服器主控台指令已取消");
            throw;
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "傳送指令至伺服器標準輸入失敗");
            return false;
        }
    }

    public async Task<ProcessExitResult> StopAsync(TimeSpan gracefulTimeout, CancellationToken cancellationToken = default)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        var proc = _process;
        if (!IsRunning || proc is null)
        {
            return new ProcessExitResult(ExitCode ?? 0, false);
        }

        Logger.Information("傳送伺服器停止請求 (stop 指令，平順終止等候: {Timeout})", gracefulTimeout);

        // 嘗試寫入 stop 讓伺服器正常存檔關閉；送不出去就不必等待平順關閉
        if (!await SendCommandAsync("stop", cancellationToken).ConfigureAwait(false) && !proc.HasExited)
        {
            Logger.Warning("無法傳送 stop 指令，直接強制終止伺服器");
            return await proc.StopAsync(TimeSpan.Zero, cancellationToken).ConfigureAwait(false);
        }

        using var linked = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        linked.CancelAfter(gracefulTimeout);

        try
        {
            return await proc.WaitForExitAsync(linked.Token).ConfigureAwait(false);
        }
        catch (OperationCanceledException) when (!cancellationToken.IsCancellationRequested)
        {
            Logger.Warning("伺服器未在 {Timeout} 內平順關閉，傳送強制終止命令", gracefulTimeout);
            // 逾時，強制樹狀終止
            return await proc.StopAsync(TimeSpan.Zero, cancellationToken).ConfigureAwait(false);
        }
    }

    public async Task<ProcessExitResult?> WaitForExitAsync(TimeSpan timeout, CancellationToken cancellationToken = default)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        var proc = _process;
        if (proc is null || proc.HasExited)
        {
            return new ProcessExitResult(ExitCode ?? 0, false);
        }

        using var linked = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        linked.CancelAfter(timeout);

        try
        {
            return await proc.WaitForExitAsync(linked.Token).ConfigureAwait(false);
        }
        catch (OperationCanceledException) when (!cancellationToken.IsCancellationRequested)
        {
            Logger.Information("等待伺服器行程結束逾時 ({Timeout})", timeout);
            return null;
        }
    }

    public async ValueTask DisposeAsync()
    {
        await _stateGate.WaitAsync().ConfigureAwait(false);
        try
        {
            if (_disposed)
            {
                return;
            }

            await DisposeCoreLockedAsync().ConfigureAwait(false);
        }
        finally
        {
            _stateGate.Release();
        }
    }

    internal async ValueTask<bool> TryDisposeIfIdleAsync()
    {
        await _stateGate.WaitAsync().ConfigureAwait(false);
        try
        {
            if (_disposed || IsRunning || _isStarting)
            {
                return false;
            }

            await DisposeCoreLockedAsync().ConfigureAwait(false);
            return true;
        }
        finally
        {
            _stateGate.Release();
        }
    }

    private async ValueTask DisposeCoreLockedAsync()
    {
        _disposed = true;
        lock (_lifecycleEventLock)
        {
            _readyEventPending = false;
        }

        var proc = _process;
        if (proc is not null)
        {
            Logger.Information("處置伺服器行程資源 (PID: {Pid})", proc.Pid);
            proc.OutputReceived -= OnOutputReceived;
            await proc.DisposeAsync().ConfigureAwait(false);
            if (proc.HasExited)
            {
                _process = null;
                Interlocked.Exchange(ref _startedTimestamp, 0);
            }
        }

        if (_monitorTask is { } monitorTask)
        {
            try
            {
                // 強制終止失敗時行程仍存活，結束監控可能永不完成，設逾時避免處置流程卡住
                await monitorTask.WaitAsync(MonitorDisposeTimeout).ConfigureAwait(false);
            }
            catch (TimeoutException)
            {
                Logger.Warning("伺服器行程 (PID: {Pid}) 處置後仍未結束，不再等待結束監控", proc?.Pid ?? 0);
            }
            catch (Exception ex)
            {
                Logger.Warning(ex, "等待伺服器監控任務完成時發生例外");
            }
        }

        Interlocked.Exchange(ref _isReady, 0);
    }

    private void OnOutputReceived(ProcessOutput output) => OutputLineReceived?.Invoke(output.Text);

    private void OnOutputLineObserved(ProcessOutput output)
    {
        if (_disposed || IsReady || !ContainsReadyMarker(output.Text))
        {
            return;
        }

        bool shouldRaiseReady = false;
        lock (_lifecycleEventLock)
        {
            if (_disposed || Interlocked.CompareExchange(ref _isReady, 1, 0) != 0)
            {
                return;
            }

            if (_startedEventRaised)
            {
                shouldRaiseReady = true;
            }
            else
            {
                _readyEventPending = true;
            }
        }

        Logger.Information("伺服器已進入就緒 (Ready) 狀態");
        if (shouldRaiseReady)
        {
            RaiseServerReadySafely();
        }
    }

    private void RaiseServerStartedSafely(int pid)
    {
        try
        {
            ServerStarted?.Invoke(pid);
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "處理伺服器啟動事件時發生例外 (PID: {Pid})", pid);
        }
    }

    private void RaiseServerReadySafely()
    {
        try
        {
            ServerReady?.Invoke();
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "處理伺服器就緒事件時發生例外");
        }
    }

    /// <summary>不分大小寫判斷是否含 <c>"Done ("</c> 或 <c>"Done in "</c>；每個 "Done" 只比對一次後綴</summary>
    internal static bool ContainsReadyMarker(ReadOnlySpan<char> text)
    {
        while (true)
        {
            int index = text.IndexOf("Done", StringComparison.OrdinalIgnoreCase);
            if (index < 0)
            {
                return false;
            }

            var rest = text[(index + 4)..];
            if (rest.StartsWith(" (", StringComparison.Ordinal) || rest.StartsWith(" in ", StringComparison.OrdinalIgnoreCase))
            {
                return true;
            }

            text = rest;
        }
    }

    private async Task MonitorExitAsync(IManagedProcess proc)
    {
        int exitCode;
        try
        {
            var result = await proc.WaitForExitAsync().ConfigureAwait(false);
            Logger.Information("伺服器監控回報行程 (PID: {Pid}) 已結束，結束代碼: {ExitCode}, 是否被強制終止: {WasForceStopped}", proc.Pid, result.ExitCode, result.WasForceStopped);
            exitCode = result.ExitCode;
        }
        catch (Exception ex)
        {
            // 背景監控無呼叫端可接收例外，記錄完整例外；行程確實結束時仍以結束事件通知
            Logger.Error(ex, "伺服器行程監控失敗 (PID: {Pid})", proc.Pid);
            exitCode = proc.ExitCode ?? -1;
        }

        // 監控中止但行程仍存活（例如處置時強制終止失敗）：保留行程參考與執行中登記，不發出結束事件
        if (!proc.HasExited)
        {
            proc.OutputReceived -= OnOutputReceived;
            Logger.Warning("伺服器行程 (PID: {Pid}) 結束監控已中止但行程仍存活，保留執行中登記", proc.Pid);
            return;
        }

        // 先清除狀態再觸發事件，訂閱者讀到的 IsRunning／IsReady 與事件一致
        proc.OutputReceived -= OnOutputReceived;
        _lastExitCode = exitCode;
        if (ReferenceEquals(_process, proc))
        {
            _process = null;
            Interlocked.Exchange(ref _startedTimestamp, 0);
        }

        Interlocked.Exchange(ref _isReady, 0);
        lock (_lifecycleEventLock)
        {
            _readyEventPending = false;
        }

        try
        {
            // 伺服器自行結束時在此釋放行程資源
            if (!_disposed)
            {
                await proc.DisposeAsync().ConfigureAwait(false);
            }
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "釋放已結束的伺服器行程資源失敗 (PID: {Pid})", proc.Pid);
        }

        RaiseServerExitedSafely(exitCode);
    }

    /// <summary>訂閱者擲出例外時只記錄，避免背景監控工作以未觀察例外結束</summary>
    private void RaiseServerExitedSafely(int exitCode)
    {
        try
        {
            ServerExited?.Invoke(exitCode);
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "伺服器結束事件的處理常式發生錯誤 (ExitCode: {ExitCode})", exitCode);
        }
    }
    private static string ResolveScriptPath(string stableDir, string scriptExecutable) =>
        Path.GetFullPath(scriptExecutable, stableDir);
}
