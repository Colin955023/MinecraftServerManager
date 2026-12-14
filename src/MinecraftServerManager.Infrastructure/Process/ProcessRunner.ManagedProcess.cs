using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Threading.Channels;
using Microsoft.Win32.SafeHandles;
using MinecraftServerManager.Core.Ports;

namespace MinecraftServerManager.Infrastructure.Process;

public sealed partial class ProcessRunner
{
    private sealed partial class ManagedProcess : IManagedProcess
    {
        private const int MaxPendingOutputLines = 2048;
        private const int ReadBufferSize = 8192;
        private static readonly TimeSpan OutputDrainTimeout = TimeSpan.FromSeconds(5);

        /// <summary>直接讀取工作集，避免 <see cref="System.Diagnostics.Process.Refresh"/> 重新列舉整份行程資訊</summary>
        [LibraryImport("kernel32.dll", EntryPoint = "K32GetProcessMemoryInfo", SetLastError = true)]
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static partial bool K32GetProcessMemoryInfo(SafeHandle process, ref ProcessMemoryCounters counters, uint cb);

        [LibraryImport("kernel32.dll", EntryPoint = "CreateJobObjectW", SetLastError = true)]
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
        private static partial SafeJobHandle CreateJobObjectW(nint lpJobAttributes, nint lpName);

        [LibraryImport("kernel32.dll", SetLastError = true)]
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static partial bool SetInformationJobObject(
            SafeJobHandle hJob,
            int jobObjectInfoClass,
            ref JobObjectExtendedLimitInformation lpJobObjectInfo,
            uint cbJobObjectInfoLength);

        [LibraryImport("kernel32.dll", SetLastError = true)]
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static partial bool AssignProcessToJobObject(SafeJobHandle hJob, SafeHandle hProcess);

        [LibraryImport("kernel32.dll", SetLastError = true)]
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static partial bool CloseHandle(nint hObject);

        private const int JobObjectExtendedLimitInformationClass = 9;
        private const uint JobObjectLimitKillOnJobClose = 0x00002000;

        internal sealed class SafeJobHandle : SafeHandleZeroOrMinusOneIsInvalid
        {
            public SafeJobHandle() : base(ownsHandle: true) { }

            protected override bool ReleaseHandle() => CloseHandle(handle);
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct JobObjectBasicLimitInformation
        {
            public long PerProcessUserTimeLimit;
            public long PerJobUserTimeLimit;
            public uint LimitFlags;
            public nuint MinimumWorkingSetSize;
            public nuint MaximumWorkingSetSize;
            public uint ActiveProcessLimit;
            public nuint Affinity;
            public uint PriorityClass;
            public uint SchedulingClass;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct IoCounters
        {
            public ulong ReadOperationCount;
            public ulong WriteOperationCount;
            public ulong OtherOperationCount;
            public ulong ReadTransferCount;
            public ulong WriteTransferCount;
            public ulong OtherTransferCount;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct JobObjectExtendedLimitInformation
        {
            public JobObjectBasicLimitInformation BasicLimitInformation;
            public IoCounters IoInfo;
            public nuint ProcessMemoryLimit;
            public nuint JobMemoryLimit;
            public nuint PeakProcessMemoryUsed;
            public nuint PeakJobMemoryUsed;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct ProcessMemoryCounters
        {
            public uint Cb;
            public uint PageFaultCount;
            public nuint PeakWorkingSetSize;
            public nuint WorkingSetSize;
            public nuint QuotaPeakPagedPoolUsage;
            public nuint QuotaPagedPoolUsage;
            public nuint QuotaPeakNonPagedPoolUsage;
            public nuint QuotaNonPagedPoolUsage;
            public nuint PagefileUsage;
            public nuint PeakPagefileUsage;
        }

        private readonly System.Diagnostics.Process _process;
        private readonly SafeJobHandle? _jobHandle;
        private readonly int _pid;

        /// <summary>派送佇列；<see cref="DispatchItem.Output"/> 為 null 代表「有新訂閱者，請重播積壓輸出」的喚醒訊號</summary>
        private readonly Channel<DispatchItem> _outputChannel;
        private long _droppedOutputLines;
        private readonly Task _standardOutputTask;
        private readonly Task _standardErrorTask;
        private readonly Task _outputDispatchTask;
        private readonly Lock _outputLock = new();
        private readonly Queue<ProcessOutput> _pendingOutput = new();
        private readonly SemaphoreSlim _inputGate = new(1, 1);
        private bool _replayRequested;
        private bool _dispatchCompleted;
        private int _exitLogged;
        private volatile bool _wasForceStopped;
        private volatile bool _disposed;
        private volatile bool _confirmedExited;
        private int _disposeStarted;
        private Action<ProcessOutput>? _outputReceived;
        public event Action<ProcessOutput>? OutputLineObserved;
        private readonly Lock _exitLock = new();
        private Task<ProcessExitResult>? _exitTask;
        private ProcessExitResult? _exitResult;

        public ManagedProcess(System.Diagnostics.Process process, Action<ProcessOutput>? outputLineObserved, SafeJobHandle? jobHandle = null)
        {
            _process = process;
            _jobHandle = jobHandle;
            _pid = process.Id;
            OutputLineObserved = outputLineObserved;
            _outputChannel = Channel.CreateBounded<DispatchItem>(
                new BoundedChannelOptions(MaxPendingOutputLines)
                {
                    FullMode = BoundedChannelFullMode.DropOldest,
                    SingleReader = true,
                    SingleWriter = false,
                },
                item =>
                {
                    // 喚醒訊號被擠掉無妨：派送端每次取項前都會檢查重播旗標
                    if (item.Output is not null)
                    {
                        Interlocked.Increment(ref _droppedOutputLines);
                    }
                });
            _outputDispatchTask = DispatchOutputAsync();
            _standardOutputTask = process.StartInfo.RedirectStandardOutput
                ? PumpAsync(_process.StandardOutput, ProcessOutputKind.StandardOutput)
                : Task.CompletedTask;
            _standardErrorTask = process.StartInfo.RedirectStandardError
                ? PumpAsync(_process.StandardError, ProcessOutputKind.StandardError)
                : Task.CompletedTask;
        }

        public int Pid => _pid;

        // 處置後 Process 物件已釋放，不可再讀取其屬性；改用已確認的結束狀態
        public bool HasExited
        {
            get
            {
                if (_exitResult is not null || _confirmedExited)
                {
                    return true;
                }

                // 處置後無法再查詢 Process；未確認結束即視為仍在執行，保留孤兒登記
                if (_disposed)
                {
                    return false;
                }

                try
                {
                    if (_process.HasExited)
                    {
                        _confirmedExited = true;
                        return true;
                    }

                    return false;
                }
                catch (ObjectDisposedException)
                {
                    return false;
                }
            }
        }

        public int? ExitCode
        {
            get
            {
                if (_exitResult is { } result)
                {
                    return result.ExitCode;
                }

                try
                {
                    return !_disposed && _process.HasExited ? _process.ExitCode : null;
                }
                catch (ObjectDisposedException)
                {
                    return _exitResult?.ExitCode;
                }
            }
        }

        public long DroppedOutputLines => Interlocked.Read(ref _droppedOutputLines);

        public async Task WriteLineAsync(string line, CancellationToken cancellationToken = default)
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            ArgumentNullException.ThrowIfNull(line);
            cancellationToken.ThrowIfCancellationRequested();
            if (!_process.StartInfo.RedirectStandardInput)
            {
                return;
            }

            try
            {
                // 序列化寫入，避免多個命令的內容在標準輸入交錯
                await _inputGate.WaitAsync(cancellationToken).ConfigureAwait(false);
            }
            catch (ObjectDisposedException)
            {
                throw new ObjectDisposedException(nameof(ManagedProcess));
            }

            try
            {
                ObjectDisposedException.ThrowIf(_disposed, this);
                await _process.StandardInput.WriteLineAsync(line.AsMemory(), cancellationToken).ConfigureAwait(false);
                await _process.StandardInput.FlushAsync(cancellationToken).ConfigureAwait(false);
            }
            finally
            {
                try
                {
                    _inputGate.Release();
                }
                catch (ObjectDisposedException)
                {
                    Logger.Information("子行程 (PID: {Pid}) 已處置，略過釋放輸入閘門", _pid);
                }
            }
        }

        public long? GetWorkingSet64()
        {
            try
            {
                if (_disposed || _process.HasExited)
                {
                    return null;
                }

                ProcessMemoryCounters counters = default;
                counters.Cb = (uint)Marshal.SizeOf<ProcessMemoryCounters>();
                return K32GetProcessMemoryInfo(_process.SafeHandle, ref counters, counters.Cb)
                    ? (long)counters.WorkingSetSize
                    : null;
            }
            catch (Exception ex) when (ex is InvalidOperationException or Win32Exception or ObjectDisposedException)
            {
                return null;
            }
        }

        /// <summary>所有等待者共用同一個結束工作，結束代碼只讀取一次，處置後仍可取得已留存的結果</summary>
        public Task<ProcessExitResult> WaitForExitAsync(CancellationToken cancellationToken = default)
        {
            Task<ProcessExitResult> exitTask;
            lock (_exitLock)
            {
                if (_exitTask is null)
                {
                    ObjectDisposedException.ThrowIf(_disposed, this);
                    _exitTask = WaitForExitCoreAsync();
                }

                exitTask = _exitTask;
            }

            return exitTask.WaitAsync(cancellationToken);
        }

        private async Task<ProcessExitResult> WaitForExitCoreAsync()
        {
            await _process.WaitForExitAsync().ConfigureAwait(false);
            await DrainOutputAsync().ConfigureAwait(false);
            var result = new ProcessExitResult(_process.ExitCode, _wasForceStopped);
            _exitResult = result;
            _confirmedExited = true;
            if (Interlocked.Exchange(ref _exitLogged, 1) == 0)
            {
                Logger.Information("子行程 (PID: {Pid}) 結束，結束代碼: {ExitCode}, 強制終止: {WasForceStopped}", _pid, result.ExitCode, _wasForceStopped);
            }
            return result;
        }

        public async Task<ProcessExitResult> StopAsync(
            TimeSpan gracefulTimeout,
            CancellationToken cancellationToken = default)
        {
            ArgumentOutOfRangeException.ThrowIfLessThan(gracefulTimeout, TimeSpan.Zero);
            if (_exitResult is { } exited)
            {
                return exited;
            }

            ObjectDisposedException.ThrowIf(_disposed, this);
            if (!HasExited && gracefulTimeout == TimeSpan.Zero)
            {
                // 不給寬限時間即直接強制終止，不送出關閉視窗請求
                ForceKill();
            }
            else if (!HasExited)
            {
                // 已重新導向 stdin 的主控台行程沒有主視窗，關閉請求無效，直接等候結束
                if (!_process.StartInfo.RedirectStandardInput)
                {
                    Logger.Information("正在請求子行程 (PID: {Pid}) 關閉主視窗，等候逾時: {Timeout}", _pid, gracefulTimeout);
                    _process.CloseMainWindow();
                }
                using var linked = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
                linked.CancelAfter(gracefulTimeout);
                try
                {
                    return await WaitForExitAsync(linked.Token).ConfigureAwait(false);
                }
                catch (OperationCanceledException) when (!cancellationToken.IsCancellationRequested)
                {
                    Logger.Warning("子行程 (PID: {Pid}) 未在預期時間內結束，執行強制中斷行程樹", _pid);
                    ForceKill();
                }
            }

            return await WaitForExitAsync(cancellationToken).ConfigureAwait(false);
        }

        public async ValueTask DisposeAsync()
        {
            if (Interlocked.Exchange(ref _disposeStarted, 1) != 0)
            {
                return;
            }

            _disposed = true;
            try
            {
                if (_process.HasExited)
                {
                    _confirmedExited = true;
                }
                else
                {
                    ForceKill();
                }

                if (!_confirmedExited)
                {
                    try
                    {
                        // 強制終止失敗（權限不足等）時行程可能不會結束，設逾時避免處置流程無限等待
                        await _process.WaitForExitAsync().WaitAsync(OutputDrainTimeout).ConfigureAwait(false);
                        _confirmedExited = true;
                    }
                    catch (TimeoutException)
                    {
                        Logger.Warning("子行程 (PID: {Pid}) 未在 {Timeout} 內結束，不再等待", _pid, OutputDrainTimeout);
                    }
                }

                await DrainOutputAsync().ConfigureAwait(false);

                Task<ProcessExitResult>? exitTask;
                lock (_exitLock)
                {
                    exitTask = _exitTask;
                }

                if (exitTask is not null)
                {
                    try
                    {
                        // 先讓共用的結束工作讀完結束代碼，再釋放 Process
                        await exitTask.WaitAsync(OutputDrainTimeout).ConfigureAwait(false);
                    }
                    catch (Exception ex) when (ex is TimeoutException or InvalidOperationException)
                    {
                        Logger.Warning(ex, "子行程 (PID: {Pid}) 處置時未能取得結束結果", _pid);
                    }
                }
            }
            finally
            {
                _jobHandle?.Dispose();
                _process.Dispose();
                _inputGate.Dispose();
            }
        }

        /// <summary>建立具 KILL_ON_JOB_CLOSE 屬性的 Job Object 並指派子行程；失敗時記警告並回傳 null</summary>
        internal static SafeJobHandle? TryCreateKillOnCloseJob(System.Diagnostics.Process process)
        {
            SafeJobHandle? job = null;
            try
            {
                job = CreateJobObjectW(0, 0);
                if (job.IsInvalid)
                {
                    Logger.Warning("無法建立子行程 Job Object（Win32 錯誤 {Error}），將不套用父行程結束自動清理", Marshal.GetLastPInvokeError());
                    job.Dispose();
                    return null;
                }

                var info = new JobObjectExtendedLimitInformation
                {
                    BasicLimitInformation = new JobObjectBasicLimitInformation
                    {
                        LimitFlags = JobObjectLimitKillOnJobClose,
                    },
                };

                if (!SetInformationJobObject(job, JobObjectExtendedLimitInformationClass, ref info, (uint)Marshal.SizeOf<JobObjectExtendedLimitInformation>()))
                {
                    Logger.Warning("設定 Job Object KILL_ON_JOB_CLOSE 失敗（Win32 錯誤 {Error}）", Marshal.GetLastPInvokeError());
                    job.Dispose();
                    return null;
                }

                if (!AssignProcessToJobObject(job, process.SafeHandle))
                {
                    Logger.Warning("指派子行程 (PID: {Pid}) 至 Job Object 失敗（Win32 錯誤 {Error}）", process.Id, Marshal.GetLastPInvokeError());
                    job.Dispose();
                    return null;
                }

                return job;
            }
            catch (Exception ex) when (ex is not OperationCanceledException)
            {
                Logger.Warning(ex, "套用子行程 Job Object 失敗，降級不中斷執行");
                job?.Dispose();
                return null;
            }
        }

        /// <summary>等待輸出管線讀完；孫行程可能佔用管線，故設逾時</summary>
        private async Task DrainOutputAsync()
        {
            try
            {
                await Task.WhenAll(_standardOutputTask, _standardErrorTask).WaitAsync(OutputDrainTimeout).ConfigureAwait(false);
            }
            catch (TimeoutException)
            {
                Logger.Warning("子行程 (PID: {Pid}) 輸出管線未在 {Timeout} 內關閉（可能有孫行程持有管線），不再等待", _pid, OutputDrainTimeout);
            }
            finally
            {
                _outputChannel.Writer.TryComplete();
            }

            try
            {
                // 處理常式卡住時不無限等待派送端
                await _outputDispatchTask.WaitAsync(OutputDrainTimeout).ConfigureAwait(false);
            }
            catch (TimeoutException)
            {
                Logger.Warning("子行程 (PID: {Pid}) 輸出處理常式未在 {Timeout} 內完成，不再等待", _pid, OutputDrainTimeout);
            }

            long dropped = DroppedOutputLines;
            if (dropped > 0)
            {
                Logger.Warning("子行程 (PID: {Pid}) 輸出速度超過處理能力，已捨棄 {Dropped} 行", _pid, dropped);
            }
        }

        private void ForceKill()
        {
            _wasForceStopped = true;
            try
            {
                _process.Kill(entireProcessTree: true);
            }
            catch (Exception ex) when (ex is InvalidOperationException or Win32Exception)
            {
                Logger.Warning(ex, "強制終止子行程 (PID: {Pid}) 時行程已結束或權限不足", _pid);
            }
        }
    }
}
