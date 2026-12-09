using System.Collections.Concurrent;
using System.Globalization;
using System.Text;
using System.Threading.Channels;
using Microsoft.Extensions.Logging;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Logging;

/// <summary>依設定的單檔上限輪替、保留有限份數的檔案記錄器提供者</summary>
/// <remarks>
/// 檔案操作直接使用 BCL（A1 白名單），不經 <c>SafeFileSystem</c>，避免記錄器在輪替中再度記錄而遞迴。
/// Information 以下送入有界 Channel 由單一背景工作批次寫入並排清；Warning 以上與 Channel 滿載時
/// 於呼叫端先清空佇列再同步寫入並排清，維持順序與即時落地。保留檔數與 30 天上限並行。
/// </remarks>
public sealed class RotatingFileLoggerProvider : ILoggerProvider
{
    private static readonly UTF8Encoding Utf8NoBom = new(encoderShouldEmitUTF8Identifier: false);
    private static readonly TimeSpan DisposeDrainTimeout = TimeSpan.FromSeconds(2);
    private const int QueueCapacity = 4096;
    private static readonly TimeSpan MaxLogAge = TimeSpan.FromDays(30);
    private const int MaxReusableBuilderCapacity = 8 * 1024;

    // 每執行緒重用的組字緩衝；過大時捨棄避免長期占用
    [ThreadStatic]
    private static StringBuilder? t_lineBuilder;
    private static readonly int NewLineByteCount = Utf8NoBom.GetByteCount(Environment.NewLine);
    private static readonly EnumerationOptions LogEnumeration = new()
    {
        AttributesToSkip = FileAttributes.ReparsePoint,
        IgnoreInaccessible = true,
    };

    private readonly string _logDirectory;
    private readonly long _maxFileBytes;
    private readonly int _maxArchiveFiles;
    private readonly LogLevel _minimumLevel;
    private readonly int _processId;
    private readonly Lock _syncRoot = new();
    private readonly ConcurrentDictionary<string, RotatingFileLogger> _loggers = new(StringComparer.OrdinalIgnoreCase);
    private readonly Channel<string> _queue = Channel.CreateBounded<string>(new BoundedChannelOptions(QueueCapacity)
    {
        SingleReader = false,
        FullMode = BoundedChannelFullMode.Wait,
    });
    private readonly Task _drainTask;
    private StreamWriter? _writer;
    private string _currentFilePath = string.Empty;
    private long _currentFileBytes;
    private long _nextRolloverThresholdBytes;
    private const long RolloverRetryBackoffBytes = 512L * 1024;
    private TimestampText? _timestampCache;
    private bool _isWriting;
    private volatile bool _isDisposed;

    // 輪替後待清理舊檔（1＝待清理）；於 _syncRoot 外背景執行，避免刪檔拖慢呼叫端
    private int _rolloverPrunePending;
    private int _pruneTaskRunning;
    private Task _pruneTask = Task.CompletedTask;

    public RotatingFileLoggerProvider(RotatingFileLoggerOptions options)
    {
        ArgumentNullException.ThrowIfNull(options);
        ArgumentOutOfRangeException.ThrowIfNegativeOrZero(options.MaxFileBytes);
        ArgumentOutOfRangeException.ThrowIfLessThan(options.MaxArchiveFiles, 1);

        _logDirectory = string.IsNullOrWhiteSpace(options.LogDirectory)
            ? RuntimePaths.GetLogDir()
            : options.LogDirectory;
        _maxFileBytes = options.MaxFileBytes;
        _nextRolloverThresholdBytes = options.MaxFileBytes;
        _maxArchiveFiles = options.MaxArchiveFiles;
        _minimumLevel = options.MinimumLevel;
        _processId = options.ProcessId;

        InitializeWriter();
        _drainTask = Task.Run(DrainLoopAsync);
    }

    /// <summary>目前寫入中的記錄檔完整路徑；初始化失敗時為空字串</summary>
    internal string CurrentFilePath
    {
        get
        {
            lock (_syncRoot)
            {
                return _currentFilePath;
            }
        }
    }

    public ILogger CreateLogger(string categoryName)
    {
        ObjectDisposedException.ThrowIf(_isDisposed, this);
        return _loggers.GetOrAdd(categoryName, name => new RotatingFileLogger(this, name));
    }

    public void Dispose()
    {
        lock (_syncRoot)
        {
            if (_isDisposed)
            {
                return;
            }

            _isDisposed = true;
        }

        // 先讓背景工作寫完佇列，逾時則於此清空剩餘項目再關閉
        _queue.Writer.TryComplete();
        try
        {
            _drainTask.Wait(DisposeDrainTimeout);
            Volatile.Read(ref _pruneTask).Wait(DisposeDrainTimeout);
        }
        catch (AggregateException)
        {
            // 背景工作已自行吞下寫入或清理失敗；此處僅防護非預期中止
        }

        lock (_syncRoot)
        {
            DrainQueueLocked();
            CloseWriter();
        }

        PruneAfterRollover();
    }

    internal bool IsEnabled(LogLevel logLevel) => !_isDisposed && logLevel != LogLevel.None && logLevel >= _minimumLevel;

    internal void WriteLog(string categoryName, LogLevel logLevel, string message, Exception? exception)
    {
        if (!IsEnabled(logLevel))
        {
            return;
        }

        string component = string.IsNullOrWhiteSpace(categoryName) ? "Global" : categoryName;
        string timestamp = GetTimestampText();

        var sb = t_lineBuilder ??= new StringBuilder(256);
        sb.Clear();
        sb.Append(timestamp)
          .Append(" | ")
          .Append(FormatLogLevel(logLevel))
          .Append(" | ")
          .Append(component)
          .Append(" | ")
          .Append(LogDataMasker.Mask(message));

        if (exception is not null)
        {
            sb.AppendLine();
            sb.Append(LogDataMasker.Mask(exception.ToString()));
        }

        string logLine = sb.ToString();
        if (sb.Capacity > MaxReusableBuilderCapacity)
        {
            t_lineBuilder = null;
        }

        if (logLevel < LogLevel.Warning && _queue.Writer.TryWrite(logLine))
        {
            return;
        }

        lock (_syncRoot)
        {
            // 重入防護：輪替或寫入過程中的同執行緒記錄直接捨棄，避免遞迴
            if (_isDisposed || _isWriting)
            {
                return;
            }

            // 先寫入已排隊的較早記錄，維持時間順序
            DrainQueueLocked();
            WriteLineLocked(logLine);
            FlushLocked();
        }

        SchedulePruneAfterRollover();
    }

    private void SchedulePruneAfterRollover()
    {
        if (_isDisposed || Volatile.Read(ref _rolloverPrunePending) == 0)
        {
            return;
        }

        if (Interlocked.CompareExchange(ref _pruneTaskRunning, 1, 0) != 0)
        {
            return;
        }

        Volatile.Write(ref _pruneTask, Task.Run(() =>
        {
            try
            {
                while (!_isDisposed && Volatile.Read(ref _rolloverPrunePending) == 1)
                {
                    PruneAfterRollover();
                }
            }
            finally
            {
                Volatile.Write(ref _pruneTaskRunning, 0);
            }
        }));
    }

    /// <summary>背景工作：等待佇列有資料後整批寫入，批次結束排清一次</summary>
    private async Task DrainLoopAsync()
    {
        var reader = _queue.Reader;
        while (await reader.WaitToReadAsync().ConfigureAwait(false))
        {
            lock (_syncRoot)
            {
                DrainQueueLocked();
                FlushLocked();
            }

            PruneAfterRollover();
        }
    }

    /// <summary>輪替後於鎖外清理舊檔；Interlocked 確保同一次輪替只清理一次</summary>
    private void PruneAfterRollover()
    {
        if (Interlocked.Exchange(ref _rolloverPrunePending, 0) == 1)
        {
            PruneLogs(Path.GetDirectoryName(Volatile.Read(ref _currentFilePath))!, _maxArchiveFiles);
        }
    }

    /// <summary>於 <see cref="_syncRoot"/> 內取出佇列所有項目寫入（不排清）</summary>
    private void DrainQueueLocked()
    {
        while (_queue.Reader.TryRead(out string? queued))
        {
            WriteLineLocked(queued);
        }
    }

    private void WriteLineLocked(string logLine)
    {
        _isWriting = true;
        try
        {
            EnsureWriter();
            if (_writer is null)
            {
                return;
            }

            _writer.WriteLine(logLine);
            _currentFileBytes += Utf8NoBom.GetByteCount(logLine) + NewLineByteCount;
            if (_currentFileBytes >= _nextRolloverThresholdBytes)
            {
                DoRollover();
            }
        }
        catch (Exception)
        {
            // 日誌器無法記錄自身的寫入失敗
        }
        finally
        {
            _isWriting = false;
        }
    }

    private void FlushLocked()
    {
        try
        {
            _writer?.Flush();
        }
        catch (Exception)
        {
            // 日誌器無法記錄自身的排清失敗
        }
    }

    /// <summary>時間戳記每秒只格式化一次；以不可變物件整體替換，免鎖</summary>
    private string GetTimestampText()
    {
        var now = DateTimeOffset.Now;
        long second = now.Ticks / TimeSpan.TicksPerSecond;
        var cached = Volatile.Read(ref _timestampCache);
        if (cached is null || cached.Second != second)
        {
            cached = new TimestampText(second, now.ToString("yyyy-MM-dd HH:mm:ss", CultureInfo.InvariantCulture));
            Volatile.Write(ref _timestampCache, cached);
        }

        return cached.Text;
    }

    private sealed record TimestampText(long Second, string Text);

    /// <summary>刪除最舊的記錄檔，只保留最新 <paramref name="keep"/> 份，並刪除超過 30 天的檔案</summary>
    internal static void PruneLogs(string logDir, int keep)
    {
        try
        {
            var directory = new DirectoryInfo(logDir);
            if (!directory.Exists)
            {
                return;
            }

            var files = directory.EnumerateFiles("*", LogEnumeration)
                .Where(static file => IsLogFileName(file.Name))
                .OrderBy(static file => file.LastWriteTimeUtc)
                .ToList();

            int removeCount = files.Count - Math.Max(0, keep);
            DateTime expiredBefore = DateTime.UtcNow - MaxLogAge;
            for (int i = 0; i < files.Count; i++)
            {
                if (i < removeCount || files[i].LastWriteTimeUtc < expiredBefore)
                {
                    TryDelete(files[i].FullName);
                }
            }
        }
        catch (Exception)
        {
            // 日誌器無法記錄自身的清理失敗；保留舊檔不影響後續寫入
        }
    }

    /// <summary>清除超出保留份數或過期的舊記錄檔；啟動時延後至開窗後於背景呼叫，目前記錄檔為最新一份不受影響</summary>
    public void PruneArchivedLogs()
    {
        string currentFilePath = Volatile.Read(ref _currentFilePath);
        if (currentFilePath.Length > 0)
        {
            PruneLogs(Path.GetDirectoryName(currentFilePath)!, _maxArchiveFiles);
        }
    }

    private void InitializeWriter()
    {
        lock (_syncRoot)
        {
            try
            {
                string logDir = ResolveLogDirectory();
                string timestamp = DateTime.Now.ToString("yyyy-MM-dd-HH-mm-ss", CultureInfo.InvariantCulture);
                _currentFilePath = Path.Combine(logDir, $"{timestamp}-p{_processId}.log");
                OpenWriter(truncate: false);
            }
            catch (Exception)
            {
                // 日誌器無法記錄自身的初始化失敗；放棄寫入器，後續記錄將被忽略
                _writer = null;
            }
        }
    }

    private string ResolveLogDirectory()
    {
        try
        {
            return EnsureDirectory(_logDirectory);
        }
        catch (Exception)
        {
            return EnsureDirectory(Path.Combine(RuntimePaths.GetTempDir(), "MinecraftServerManager", "Logs"));
        }
    }

    private static string EnsureDirectory(string path)
    {
        var directory = Directory.CreateDirectory(Path.GetFullPath(path));
        if (directory.Attributes.HasFlag(FileAttributes.ReparsePoint))
        {
            throw new IOException($"記錄目錄不可為重新分析點：{directory.FullName}");
        }

        return directory.FullName;
    }

    private void OpenWriter(bool truncate)
    {
        if (string.IsNullOrEmpty(_currentFilePath))
        {
            return;
        }

        CloseWriter();
        FileStream? fileStream = null;
        try
        {
            fileStream = new FileStream(_currentFilePath, truncate ? FileMode.Create : FileMode.Append, FileAccess.Write, FileShare.ReadWrite);
            _currentFileBytes = fileStream.Length;
            _writer = new StreamWriter(fileStream, Utf8NoBom);
            fileStream = null;
        }
        finally
        {
            fileStream?.Dispose();
        }
    }

    private void CloseWriter()
    {
        try
        {
            _writer?.Flush();
            _writer?.Dispose();
        }
        catch (Exception)
        {
            // 日誌器無法記錄自身的關閉失敗
        }
        finally
        {
            _writer = null;
        }
    }

    private void EnsureWriter()
    {
        if (_writer is null && !string.IsNullOrEmpty(_currentFilePath))
        {
            OpenWriter(truncate: false);
        }
    }

    private void DoRollover()
    {
        int maxBackup = _maxArchiveFiles - 1;
        try
        {
            CloseWriter();
            if (maxBackup == 0)
            {
                // 只保留 1 份：截斷目前檔案重新寫入
                OpenWriter(truncate: true);
                _nextRolloverThresholdBytes = _maxFileBytes;
                return;
            }

            for (int i = maxBackup - 1; i >= 1; i--)
            {
                _ = TryMove($"{_currentFilePath}.{i}", $"{_currentFilePath}.{i + 1}");
            }

            bool movedCurrent = TryMove(_currentFilePath, $"{_currentFilePath}.1");
            Volatile.Write(ref _rolloverPrunePending, 1);
            OpenWriter(truncate: false);
            _nextRolloverThresholdBytes = movedCurrent
                ? _maxFileBytes
                : _currentFileBytes + RolloverRetryBackoffBytes;
        }
        catch (Exception)
        {
            // 輪替失敗時仍嘗試重新開啟寫入器，確保後續記錄不中斷；推進門檻避免每筆重試風暴
            try
            {
                OpenWriter(truncate: false);
            }
            catch (Exception)
            {
                _writer = null;
            }

            _nextRolloverThresholdBytes = _currentFileBytes + RolloverRetryBackoffBytes;
        }
    }

    private static bool TryMove(string source, string target)
    {
        try
        {
            File.Move(source, target, overwrite: true);
            return true;
        }
        catch (Exception)
        {
            // 來源不存在或單一檔案搬移失敗不影響其餘輪替
            return false;
        }
    }

    private static void TryDelete(string path)
    {
        try
        {
            File.Delete(path);
        }
        catch (Exception)
        {
            // 單一檔案刪除失敗不影響其餘清理
        }
    }

    private static bool IsLogFileName(string fileName) =>
        fileName.EndsWith(".log", StringComparison.OrdinalIgnoreCase) || fileName.Contains(".log.", StringComparison.OrdinalIgnoreCase);

    private static string FormatLogLevel(LogLevel level) => level switch
    {
        LogLevel.Trace => "TRACE   ",
        LogLevel.Debug => "DEBUG   ",
        LogLevel.Information => "INFO    ",
        LogLevel.Warning => "WARNING ",
        LogLevel.Error => "ERROR   ",
        LogLevel.Critical => "CRITICAL",
        _ => "INFO    ",
    };

    private sealed class RotatingFileLogger(RotatingFileLoggerProvider provider, string categoryName) : ILogger
    {
        public IDisposable? BeginScope<TState>(TState state) where TState : notnull => null;

        public bool IsEnabled(LogLevel logLevel) => provider.IsEnabled(logLevel);

        public void Log<TState>(
            LogLevel logLevel,
            EventId eventId,
            TState state,
            Exception? exception,
            Func<TState, Exception?, string> formatter)
        {
            if (!IsEnabled(logLevel))
            {
                return;
            }

            provider.WriteLog(categoryName, logLevel, formatter(state, exception), exception);
        }
    }
}
