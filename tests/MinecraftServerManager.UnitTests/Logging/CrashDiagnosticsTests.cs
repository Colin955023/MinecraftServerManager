using System.Globalization;

namespace MinecraftServerManager.UnitTests.Logging;

public sealed class CrashDiagnosticsTests
{
    // 不可能存在的行程識別碼，避免測試相依於本機行程狀態
    private const int DeadProcessId = int.MaxValue - 1;

    [Fact]
    public void CheckPreviousSession_WithoutMarker_ReturnsNull()
    {
        using var dirTemp = new TempDirectory("msm-crash-");
        string dir = dirTemp.FullName;
        Assert.Null(CrashDiagnostics.CheckPreviousSession(dir));
    }

    [Fact]
    public void CheckPreviousSession_WithLeftoverMarker_ReportsProcessAndLogTail()
    {
        using var dirTemp = new TempDirectory("msm-crash-");
        string dir = dirTemp.FullName;
        string logFile = Path.Combine(dir, "previous.log");
        File.WriteAllLines(logFile, Enumerable.Range(1, 30).Select(static i => $"line {i}"));
        CrashDiagnostics.WriteSessionMarker(dir, DeadProcessId, logFile);

        UncleanExitReport? report = CrashDiagnostics.CheckPreviousSession(dir);

        Assert.NotNull(report);
        Assert.Equal(DeadProcessId.ToString(CultureInfo.InvariantCulture), report.ProcessId);
        Assert.Equal(logFile, report.LogFilePath);
        Assert.Equal(20, report.LogTail.Count);
        Assert.Equal("line 30", report.LogTail[^1]);
    }

    [Fact]
    public void ClearSessionMarker_AfterMarkerWritten_NextStartIsClean()
    {
        using var dirTemp = new TempDirectory("msm-crash-");
        string dir = dirTemp.FullName;
        CrashDiagnostics.WriteSessionMarker(dir, DeadProcessId, null);
        CrashDiagnostics.ClearSessionMarker(dir, DeadProcessId);

        Assert.False(File.Exists(Path.Combine(dir, CrashDiagnostics.SessionMarkerFileName)));
        Assert.Null(CrashDiagnostics.CheckPreviousSession(dir));
    }

    [Fact]
    public void ClearSessionMarker_MarkerRewrittenByAnotherProcess_KeepsMarker()
    {
        using var dirTemp = new TempDirectory("msm-crash-");
        string dir = dirTemp.FullName;
        CrashDiagnostics.WriteSessionMarker(dir, DeadProcessId, null);

        CrashDiagnostics.ClearSessionMarker(dir, DeadProcessId + 1);

        Assert.True(File.Exists(Path.Combine(dir, CrashDiagnostics.SessionMarkerFileName)));
    }

    [Fact]
    public void CheckPreviousSession_MarkerOwnerStillAlive_IsNotReportedAsCrash()
    {
        using var dirTemp = new TempDirectory("msm-crash-");
        string dir = dirTemp.FullName;
        CrashDiagnostics.WriteSessionMarker(dir, Environment.ProcessId, null);

        Assert.Null(CrashDiagnostics.CheckPreviousSession(dir));
    }

    [Fact]
    public void IsMarkerOwnerAlive_ProcessIdReusedAfterMarkerWritten_ReturnsFalse()
    {
        string longAgo = new DateTime(2000, 1, 1, 0, 0, 0, DateTimeKind.Local).ToString("yyyy-MM-dd HH:mm:ss", CultureInfo.InvariantCulture);

        Assert.False(CrashDiagnostics.IsMarkerOwnerAlive(Environment.ProcessId.ToString(CultureInfo.InvariantCulture), longAgo));
        Assert.False(CrashDiagnostics.IsMarkerOwnerAlive("not-a-pid", longAgo));
    }

    [Fact]
    public void FormatFirstChance_DeepStack_IncludesDetailsAndLimitsStack()
    {
        var ex = new InvalidOperationException("測試例外");
        string stack = string.Join('\n', Enumerable.Range(1, 30).Select(static i => $"   at Frame{i}()"));

        string text = CrashDiagnostics.FormatFirstChance(ex, stack);

        Assert.Contains("System.InvalidOperationException: 測試例外", text, StringComparison.Ordinal);
        Assert.Contains("HRESULT 0x", text, StringComparison.Ordinal);
        Assert.Contains("Frame1()", text, StringComparison.Ordinal);
        Assert.DoesNotContain("Frame13()", text, StringComparison.Ordinal);
    }

    [Fact]
    public void FormatTopFrames_CurrentStack_IncludesCallerAndLimitsFrameCount()
    {
        var trace = new System.Diagnostics.StackTrace(0, false);

        string text = CrashDiagnostics.FormatTopFrames(trace);
        string[] lines = text.Split(Environment.NewLine, StringSplitOptions.RemoveEmptyEntries);

        Assert.Contains(nameof(FormatTopFrames_CurrentStack_IncludesCallerAndLimitsFrameCount), lines[0], StringComparison.Ordinal);
        Assert.All(lines, static line => Assert.StartsWith("at ", line, StringComparison.Ordinal));
        Assert.True(lines.Length <= 16);
        Assert.True(trace.FrameCount <= 16 || lines.Length < trace.FrameCount);
    }

    [Fact]
    public void CheckPreviousSession_MarkerLogPathOutsideLogDir_IgnoresExternalFile()
    {
        using var logDirTemp = new TempDirectory("msm-crash-logdir-");
        using var outsideTemp = new TempDirectory("msm-crash-outside-");
        string outsideLog = outsideTemp.Combine("secret.log");
        File.WriteAllLines(outsideLog, ["sensitive line"]);

        string startedAt = DateTimeOffset.UtcNow.ToString("O", CultureInfo.InvariantCulture);
        File.WriteAllText(
            logDirTemp.Combine(CrashDiagnostics.SessionMarkerFileName),
            $"{DeadProcessId}|{startedAt}|{outsideLog}");

        UncleanExitReport? report = CrashDiagnostics.CheckPreviousSession(logDirTemp.FullName);

        Assert.NotNull(report);
        Assert.Null(report.LogFilePath);
        Assert.Empty(report.LogTail);
    }

    [Fact]
    public void FormatFirstChance_StackWithCrashDiagnosticsFrames_FiltersInternalFrames()
    {
        var ex = new InvalidOperationException("過濾測試") { HResult = unchecked((int)0x80070005) };
        string stack = string.Join('\n', [
            "   at MinecraftServerManager.Infrastructure.Logging.CrashDiagnostics.OnFirstChanceException()",
            .. Enumerable.Range(1, 15).Select(static i => $"   at AppFrame{i}()"),
        ]);

        string text = CrashDiagnostics.FormatFirstChance(ex, stack);

        Assert.Contains("HRESULT 0x80070005", text, StringComparison.Ordinal);
        Assert.DoesNotContain(nameof(CrashDiagnostics), text, StringComparison.Ordinal);
        Assert.Contains("AppFrame12()", text, StringComparison.Ordinal);
        Assert.DoesNotContain("AppFrame13()", text, StringComparison.Ordinal);
    }
}
