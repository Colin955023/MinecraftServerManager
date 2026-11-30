using System.Diagnostics;
using System.Globalization;
using System.Text;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Process;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Logging;

/// <summary>上次執行未正常結束之偵測結果</summary>
/// <param name="ProcessId">上次執行的行程識別碼</param>
/// <param name="StartedAt">上次執行的啟動時間（原始字串）</param>
/// <param name="LogFilePath">上次執行的記錄檔路徑</param>
/// <param name="LogTail">上次記錄檔最後數行內容</param>
public sealed record UncleanExitReport(string ProcessId, string StartedAt, string? LogFilePath, IReadOnlyList<string> LogTail);

/// <summary>當機診斷：以工作階段標記偵測上次異常結束，並記錄 UI 執行緒例外</summary>
public static class CrashDiagnostics
{
    /// <summary>工作階段標記檔名（位於記錄檔目錄，正常結束時刪除）</summary>
    internal const string SessionMarkerFileName = "session.marker";

    private const int MaxFirstChanceRecords = 300;
    private const int MaxStackLines = 12;
    private const int LogTailLineCount = 20;
    private const int LogTailReadBytes = 64 * 1024;

    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(CrashDiagnostics));
    private static int s_installed;
    private static int s_trackedThreadId;
    private static int s_recordedCount;
    private static volatile string s_logDir = string.Empty;

    [ThreadStatic]
    private static bool t_inHandler;

    /// <summary>啟用當機診斷；須於記錄管線初始化後呼叫一次，可在背景執行緒執行</summary>
    /// <param name="uiThreadId">要追蹤例外的 UI 執行緒受控識別碼</param>
    public static void Install(int uiThreadId)
    {
        if (Interlocked.Exchange(ref s_installed, 1) == 1)
        {
            return;
        }

        s_trackedThreadId = uiThreadId;
        s_logDir = RuntimePaths.GetLogDir();

        try
        {
            if (CheckPreviousSession(s_logDir) is { } report)
            {
                LogUncleanExit(report);
            }

            WriteSessionMarker(s_logDir, Environment.ProcessId, AppLogging.CurrentLogFilePath);
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "初始化當機診斷工作階段標記失敗");
        }

        AppDomain.CurrentDomain.FirstChanceException += OnFirstChanceException;
        AppDomain.CurrentDomain.ProcessExit += OnProcessExit;
    }

    /// <summary>讀取上次工作階段標記；標記存在代表上次執行未正常結束</summary>
    internal static UncleanExitReport? CheckPreviousSession(string logDir)
    {
        if (ReadMarker(logDir) is not { } parts)
        {
            return null;
        }

        string processId = parts.Length > 0 ? parts[0] : "?";
        string startedAt = parts.Length > 1 ? parts[1] : "?";
        if (IsMarkerOwnerAlive(processId, startedAt))
        {
            // 重新啟動時舊行程尚在收尾：標記屬於仍存活的行程，不是閃退
            return null;
        }

        string? logFile = parts.Length > 2 && !string.IsNullOrWhiteSpace(parts[2]) ? parts[2] : null;
        if (logFile is not null && !IsInsideDirectory(logFile, logDir))
        {
            // 標記可能遭竄改：只讀取記錄目錄內的檔案
            logFile = null;
        }

        IReadOnlyList<string> tail = [];
        if (logFile is not null && SafeFileSystem.FileExists(logFile))
        {
            // 只需最後數行：讀取檔尾即可，避免啟動時載入整份記錄檔
            string logText = SafeFileSystem.ReadTailText(logFile, LogTailReadBytes, out bool truncated);
            string[] lines = logText.Split('\n', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
            if (truncated && lines.Length > 1)
            {
                lines = lines[1..];
            }

            tail = lines.Length > LogTailLineCount ? lines[^LogTailLineCount..] : lines;
        }

        return new UncleanExitReport(processId, startedAt, logFile, tail);
    }

    internal static void WriteSessionMarker(string logDir, int processId, string? logFilePath)
    {
        string startedAt = DateTimeOffset.UtcNow.ToString("O", CultureInfo.InvariantCulture);
        string content = string.Create(CultureInfo.InvariantCulture, $"{processId}|{startedAt}|{logFilePath}");
        if (!AtomicFileWriter.WriteText(Path.Combine(logDir, SessionMarkerFileName), content, durable: true))
        {
            throw new IOException("無法寫入當機診斷工作階段標記");
        }
    }

    /// <summary>清除工作階段標記；已被其他行程改寫則保留</summary>
    internal static void ClearSessionMarker(string logDir, int processId)
    {
        if (ReadMarker(logDir) is not { } parts ||
            !string.Equals(parts[0], processId.ToString(CultureInfo.InvariantCulture), StringComparison.Ordinal))
        {
            return;
        }

        SafeFileSystem.DeleteFile(Path.Combine(logDir, SessionMarkerFileName));
    }

    /// <summary>讀取標記並切成「行程識別碼、啟動時間、記錄檔」；無標記回傳 null</summary>
    private static string[]? ReadMarker(string logDir)
    {
        string markerPath = Path.Combine(logDir, SessionMarkerFileName);
        if (!SafeFileSystem.FileExists(markerPath))
        {
            return null;
        }

        string content = SafeFileSystem.ReadAllText(markerPath, Encoding.UTF8, maxBytes: 64 * 1024);
        return content.Split('|', 3, StringSplitOptions.TrimEntries);
    }

    private static bool IsInsideDirectory(string filePath, string directory)
    {
        try
        {
            string fileDirectory = Path.GetDirectoryName(Path.GetFullPath(filePath)) ?? string.Empty;
            string expected = Path.TrimEndingDirectorySeparator(Path.GetFullPath(directory));
            return string.Equals(fileDirectory, expected, StringComparison.OrdinalIgnoreCase);
        }
        catch (Exception ex) when (ex is ArgumentException or NotSupportedException or PathTooLongException)
        {
            return false;
        }
    }

    /// <summary>標記所屬行程是否仍存活；行程啟動時間晚於標記時間代表識別碼已被其他行程重用，時間無法解析視為已結束</summary>
    internal static bool IsMarkerOwnerAlive(string processId, string startedAt)
    {
        if (!int.TryParse(processId, NumberStyles.None, CultureInfo.InvariantCulture, out int pid))
        {
            return false;
        }

        return ProcessRunner.QueryStartTimeCore(pid) is { Status: ProcessStartTimeStatus.Found, Value: { } processStart } &&
            DateTimeOffset.TryParseExact(startedAt, "O", CultureInfo.InvariantCulture, DateTimeStyles.RoundtripKind, out DateTimeOffset markerTime) &&
            processStart <= markerTime.AddSeconds(2);
    }

    /// <summary>將例外與目前呼叫堆疊整理為單筆診斷文字</summary>
    internal static string FormatFirstChance(Exception exception, string stackTrace)
    {
        ArgumentNullException.ThrowIfNull(exception);
        var sb = new StringBuilder(256);
        sb.Append(exception.GetType().FullName).Append(": ").Append(exception.Message);
        if (exception.HResult != 0)
        {
            sb.Append(CultureInfo.InvariantCulture, $" (HRESULT 0x{exception.HResult:X8})");
        }

        int written = 0;
        foreach (var rawLine in stackTrace.AsSpan().EnumerateLines())
        {
            var line = rawLine.Trim();
            if (line.IsEmpty || line.Contains(nameof(CrashDiagnostics), StringComparison.Ordinal))
            {
                continue;
            }

            sb.AppendLine().Append("   ").Append(line);
            if (++written >= MaxStackLines)
            {
                break;
            }
        }

        return sb.ToString();
    }

    private static void LogUncleanExit(UncleanExitReport report)
    {
        var sb = new StringBuilder();
        sb.Append(CultureInfo.InvariantCulture, $"偵測到上次執行未正常結束（PID {report.ProcessId}，啟動於 {report.StartedAt}），可能為原生層級閃退。");
        if (report.LogFilePath is not null)
        {
            sb.AppendLine().Append("上次記錄檔: ").Append(report.LogFilePath);
        }

        if (report.LogTail.Count > 0)
        {
            sb.AppendLine().Append("上次記錄檔最後內容:");
            foreach (string line in report.LogTail)
            {
                sb.AppendLine().Append("   > ").Append(line);
            }
        }

        Logger.Warning("{Report}", sb.ToString());
    }

    /// <summary>只格式化前幾幀（略多於 <see cref="MaxStackLines"/> 以容納被過濾的內部幀），避免 UI 執行緒為完整堆疊配置大量字串</summary>
    internal static string FormatTopFrames(StackTrace trace)
    {
        int frameCount = Math.Min(trace.FrameCount, MaxStackLines + 4);
        var sb = new StringBuilder(frameCount * 64);
        for (int i = 0; i < frameCount; i++)
        {
            // DiagnosticMethodInfo 為修剪安全的堆疊幀方法資訊，不同於 GetMethod 不需保留反映中繼資料
            if (trace.GetFrame(i) is not { } frame || DiagnosticMethodInfo.Create(frame) is not { } method)
            {
                continue;
            }

            sb.Append("at ");
            if (!string.IsNullOrEmpty(method.DeclaringTypeName))
            {
                sb.Append(method.DeclaringTypeName).Append('.');
            }

            sb.Append(method.Name).AppendLine("()");
        }

        return sb.ToString();
    }

    private static void OnFirstChanceException(object? sender, System.Runtime.ExceptionServices.FirstChanceExceptionEventArgs e)
    {
        if (t_inHandler ||
            Environment.CurrentManagedThreadId != s_trackedThreadId ||
            e.Exception is OperationCanceledException)
        {
            return;
        }

        t_inHandler = true;
        try
        {
            int count = Interlocked.Increment(ref s_recordedCount);
            if (count > MaxFirstChanceRecords)
            {
                return;
            }

            string detail = FormatFirstChance(e.Exception, FormatTopFrames(new StackTrace(1, false)));
            Logger.Warning("UI 執行緒擲出例外（若隨後閃退，此即最後線索）: {Detail}", detail);
            if (count == MaxFirstChanceRecords)
            {
                Logger.Warning("UI 執行緒例外追蹤已達本次上限 {MaxFirstChanceRecords} 筆，後續不再記錄", MaxFirstChanceRecords);
            }
        }
        catch (Exception ex)
        {
            // 例外事件處理常式不得擲出任何例外（含取消），否則會干擾原本的例外流程
            try
            {
                Logger.Warning(ex, "記錄 UI 執行緒例外追蹤失敗");
            }
            catch (Exception)
            {
                // 記錄失敗已無其他管道可回報
            }
        }
        finally
        {
            t_inHandler = false;
        }
    }

    private static void OnProcessExit(object? sender, EventArgs e)
    {
        try
        {
            Logger.Information("應用程式行程正常結束 (結束代碼: {ExitCode})", Environment.ExitCode);
            ClearSessionMarker(s_logDir, Environment.ProcessId);
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "清除當機診斷工作階段標記失敗");
        }
    }
}
