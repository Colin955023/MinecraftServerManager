using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.Process;

namespace MinecraftServerManager.UnitTests.Process;

public sealed class ProcessRunnerTests
{
    [Fact]
    public async Task StartAsync_Executable_CapturesOutputWithoutShell()
    {
        var runner = new ProcessRunner();
        var output = new List<ProcessOutput>();
        await using var process = await runner.StartAsync(new ProcessStartSpec(
            "dotnet",
            ["--version"]), cancellationToken: TestContext.Current.CancellationToken);
        process.OutputReceived += output.Add;

        var result = await process.WaitForExitAsync(TestContext.Current.CancellationToken);

        Assert.True(process.Pid > 0);
        Assert.Equal(0, result.ExitCode);
        Assert.False(result.WasForceStopped);
        Assert.Contains(output, static item => item.Kind == ProcessOutputKind.StandardOutput);
    }

    [Fact]
    public async Task StartAsync_MissingAbsoluteExecutable_Rejects()
    {
        using var temp = new TempDirectory("msm-proc-missing-");
        var runner = new ProcessRunner();

        await Assert.ThrowsAsync<FileNotFoundException>(() => runner.StartAsync(new ProcessStartSpec(
            temp.Combine("nonexistent", "missing.exe"),
            []), cancellationToken: TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task StartAsync_EmptyExecutable_Rejects()
    {
        var runner = new ProcessRunner();

        await Assert.ThrowsAsync<ArgumentException>(() => runner.StartAsync(new ProcessStartSpec(
            "   ",
            []), cancellationToken: TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task StartAsync_MissingWorkingDirectory_Rejects()
    {
        using var temp = new TempDirectory("msm-proc-cwd-");
        var runner = new ProcessRunner();

        await Assert.ThrowsAsync<DirectoryNotFoundException>(() => runner.StartAsync(new ProcessStartSpec(
            "dotnet",
            ["--version"],
            WorkingDirectory: temp.Combine("nonexistent")), cancellationToken: TestContext.Current.CancellationToken));
    }

    [Fact]
    public async Task StartAsync_BatchScriptPathWithSpaces_CapturesOutput()
    {
        using var tempDirTemp = new TempDirectory("msm test batch ");
        string tempDir = tempDirTemp.CreateSubdirectory("root");
        string batPath = Path.Combine(tempDir, "script with space.bat");
        File.WriteAllText(batPath, "@echo off\r\necho BATCH_OUTPUT_%1\r\n");

        var runner = new ProcessRunner();
        var output = new List<ProcessOutput>();

        await using var process = await runner.StartAsync(new ProcessStartSpec(
            batPath,
            ["TEST_ARG"],
            WorkingDirectory: tempDir), cancellationToken: TestContext.Current.CancellationToken);
        process.OutputReceived += output.Add;

        var result = await process.WaitForExitAsync(TestContext.Current.CancellationToken);

        Assert.True(process.Pid > 0);
        Assert.Equal(0, result.ExitCode);
        Assert.False(result.WasForceStopped);
        Assert.Contains(output, static item => item.Text.Contains("BATCH_OUTPUT_TEST_ARG", StringComparison.Ordinal));
    }

    [Theory]
    [InlineData("A & calc", "run.bat", "nogui")]
    [InlineData("safe", "run.bat", "%PATH%")]
    [InlineData("safe", "run.bat", "a|b")]
    public async Task StartAsync_BatchArgumentWithMetaCharacters_Rejects(string folderName, string scriptName, string argument)
    {
        using var tempDirTemp = new TempDirectory("msm-meta-");
        string tempDir = Path.Combine(tempDirTemp.FullName, folderName);
        Directory.CreateDirectory(tempDir);

        string batPath = Path.Combine(tempDir, scriptName);
        File.WriteAllText(batPath, "@echo off\r\n");

        await Assert.ThrowsAsync<ArgumentException>(() => new ProcessRunner().StartAsync(new ProcessStartSpec(batPath, [argument], WorkingDirectory: tempDir), cancellationToken: TestContext.Current.CancellationToken));
    }

    [Fact]
    public void SanitizeOutputLine_PreservesPureText_StripsAnsiAndControlChars()
    {
        // 1. 純淨字串應直接傳回相同參照（0 配置）
        const string pure = "[Server] Done in 5.2s! For help, type \"help\"";
        string result = ProcessRunner.SanitizeOutputLine(pure);
        Assert.Same(pure, result);

        // 2. ANSI 色碼過濾
        string ansi = "\x1B[32;1m[Server thread/INFO]\x1B[0m: Done (2.1s)!";
        Assert.Equal("[Server thread/INFO]: Done (2.1s)!", ProcessRunner.SanitizeOutputLine(ansi));

        // 3. 控制字元過濾並保留 Tab
        string controlChars = "Hello\x00\x07World\t!";
        Assert.Equal("HelloWorld\t!", ProcessRunner.SanitizeOutputLine(controlChars));

        // 4. 超長字串截斷至 8192
        string longLine = new('A', 10000);
        string truncated = ProcessRunner.SanitizeOutputLine(longLine);
        Assert.Equal(8192, truncated.Length);
    }

    [Fact]
    public async Task OutputSubscribe_LateSubscriber_ReceivesBacklogInOrder()
    {
        const int lineCount = 200;
        int observedLines = 0;
        var runner = new ProcessRunner();
        await using var process = await runner.StartAsync(
            new ProcessStartSpec("cmd.exe", ["/d", "/c", $"for /L %i in (1,1,{lineCount}) do @echo %i"]),
            _ => Interlocked.Increment(ref observedLines),
            cancellationToken: TestContext.Current.CancellationToken);

        // 至少一行輸出已進入積壓佇列後才訂閱
        await TestWait.UntilAsync(() => Volatile.Read(ref observedLines) > 0, "第一行輸出");

        var received = new List<int>();
        int active = 0;
        bool overlapped = false;
        process.OutputReceived += item =>
        {
            if (Interlocked.Increment(ref active) > 1)
            {
                overlapped = true;
            }

            if (int.TryParse(item.Text, out int value))
            {
                received.Add(value);
            }

            Thread.SpinWait(2000);
            Interlocked.Decrement(ref active);
        };

        await process.WaitForExitAsync(TestContext.Current.CancellationToken);

        Assert.False(overlapped);
        Assert.Equal(Enumerable.Range(1, lineCount), received);
    }

    [Fact]
    public async Task OutputLineObserved_ReceivesReadyMarkerEvenWhenDisplayBacklogDropsLines()
    {
        using var temp = new TempDirectory("msm-proc-output-flood-");
        string script = Path.Combine(temp.FullName, "flood.bat");
        File.WriteAllText(script, "@echo off\r\nfor /L %%i in (1,1,2600) do echo flood-%%i\r\necho Done (1s)\r\n");

        var observed = new System.Collections.Concurrent.ConcurrentQueue<ProcessOutput>();
        var runner = new ProcessRunner();
        IManagedProcess process = await runner.StartAsync(
            new ProcessStartSpec(script, [], WorkingDirectory: temp.FullName),
            observed.Enqueue,
            cancellationToken: TestContext.Current.CancellationToken);

        await process.WaitForExitAsync(TestContext.Current.CancellationToken);
        await process.DisposeAsync();

        Assert.Contains(observed, static item => item.Text.Contains("Done (", StringComparison.Ordinal));
        Assert.True(process.DroppedOutputLines > 0);
    }

    [Fact]
    public void QueryStartTime_CurrentAndMissingPid_ReturnsFoundOrNotFound()
    {
        var runner = new ProcessRunner();

        var current = runner.QueryStartTime(Environment.ProcessId);
        Assert.Equal(ProcessStartTimeStatus.Found, current.Status);
        Assert.NotNull(current.Value);
        Assert.Equal(ProcessStartTime.NotFound, runner.QueryStartTime(int.MaxValue));
    }

    [Fact]
    public void KillProcessTree_StartTimeMismatch_SkipsKillAndReportsSuccess()
    {
        var runner = new ProcessRunner();
        var current = runner.QueryStartTime(Environment.ProcessId);

        bool ok = runner.KillProcessTree(Environment.ProcessId, current.Value!.Value.AddHours(-1), TimeSpan.FromSeconds(1));

        Assert.True(ok);
        Assert.Equal(ProcessStartTimeStatus.Found, runner.QueryStartTime(Environment.ProcessId).Status);
    }

    [Fact]
    public async Task KillProcessTree_MatchingStartTime_TerminatesProcess()
    {
        var runner = new ProcessRunner();
        await using var process = await runner.StartAsync(
            new ProcessStartSpec("cmd.exe", ["/c", "ping -n 30 127.0.0.1 >nul"]),
            cancellationToken: TestContext.Current.CancellationToken);
        var started = runner.QueryStartTime(process.Pid);

        bool ok = runner.KillProcessTree(process.Pid, started.Value!.Value, TimeSpan.FromSeconds(5));
        var result = await process.WaitForExitAsync(TestContext.Current.CancellationToken);

        Assert.True(ok);
        Assert.NotEqual(0, result.ExitCode);
    }

    [Theory]
    [InlineData("winget")]
    [InlineData("winget.exe")]
    [InlineData("WINGET.EXE")]
    public void ResolveAndValidateExecutableCore_WingetWithoutTrustedAlias_RejectsPathFallback(string fileName)
    {
        using var emptyLocalAppData = new TempDirectory("msm-proc-winget-empty-");

        var ex = Assert.Throws<FileNotFoundException>(() =>
            ProcessRunner.ResolveAndValidateExecutableCore(new ProcessStartSpec(fileName, ["--version"]), emptyLocalAppData.FullName));

        Assert.Contains("找不到受信任的 winget 執行檔", ex.Message, StringComparison.Ordinal);
        Assert.Equal(fileName, ex.FileName);
    }

    [Theory]
    [InlineData("winget")]
    [InlineData("winget.exe")]
    public void ResolveAndValidateExecutableCore_WingetEmptyLocalAppData_ThrowsFileNotFoundException(string fileName)
    {
        var ex = Assert.Throws<FileNotFoundException>(() =>
            ProcessRunner.ResolveAndValidateExecutableCore(new ProcessStartSpec(fileName, ["--version"]), string.Empty));

        Assert.Equal(fileName, ex.FileName);
    }

    [Fact]
    public void ResolveAndValidateExecutableCore_WingetWithUntrustedRegularFileInWindowsApps_Rejects()
    {
        using var fakeLocalAppData = new TempDirectory("msm-proc-winget-untrusted-");
        string windowsApps = fakeLocalAppData.CreateSubdirectory(Path.Combine("Microsoft", "WindowsApps"));
        File.WriteAllBytes(Path.Combine(windowsApps, "winget.exe"), [0x4D, 0x5A]);

        Assert.Throws<FileNotFoundException>(() =>
            ProcessRunner.ResolveAndValidateExecutableCore(new ProcessStartSpec("winget", ["--version"]), fakeLocalAppData.FullName));
    }

    [Fact]
    public void ResolveAndValidateExecutableCore_NonWingetPureFileName_ReturnsOriginalName()
    {
        using var emptyLocalAppData = new TempDirectory("msm-proc-other-");

        string resolved = ProcessRunner.ResolveAndValidateExecutableCore(
            new ProcessStartSpec("dotnet", ["--version"]),
            emptyLocalAppData.FullName);

        Assert.Equal("dotnet", resolved);
    }

    [Fact]
    public async Task StartAsync_WithKillOnParentExit_StartsAndDisposesCleanly()
    {
        var runner = new ProcessRunner();
        await using var process = await runner.StartAsync(
            new ProcessStartSpec("cmd.exe", ["/c", "echo ok"], KillOnParentExit: true),
            cancellationToken: TestContext.Current.CancellationToken);

        var result = await process.WaitForExitAsync(TestContext.Current.CancellationToken);

        Assert.Equal(0, result.ExitCode);
    }

    [Theory]
    [InlineData("a;b")]
    [InlineData("a,b")]
    [InlineData("a=b")]
    public async Task StartAsync_BatchArgumentWithCmdDelimiter_Rejects(string dangerousArg)
    {
        using var temp = new TempDirectory("msm-proc-bat-delim-");
        string batPath = temp.Combine("run.bat");
        File.WriteAllText(batPath, "@echo off\r\n");
        var runner = new ProcessRunner();

        await Assert.ThrowsAsync<ArgumentException>(() =>
            runner.StartAsync(new ProcessStartSpec(batPath, [dangerousArg]), cancellationToken: TestContext.Current.CancellationToken));
    }
}
