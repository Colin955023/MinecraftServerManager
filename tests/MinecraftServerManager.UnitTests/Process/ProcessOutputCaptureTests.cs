using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.Process;

namespace MinecraftServerManager.UnitTests.Process;

public sealed class ProcessOutputCaptureTests
{
    [Fact]
    public async Task WaitForExitWithOutputAsync_NoOutput_ReturnsEmptyAndDisposes()
    {
        var process = new StubManagedProcess(exitCode: 3);

        var (result, output) = await ProcessOutputCapture.WaitForExitWithOutputAsync(process, 1024, TestContext.Current.CancellationToken);

        Assert.Equal(3, result.ExitCode);
        Assert.Empty(output);
        Assert.True(process.Disposed.IsCompleted);
    }

    [Fact]
    public async Task WaitForExitWithOutputAsync_ExceedsMaxChars_DropsLaterLines()
    {
        var lines = Enumerable.Range(0, 10).Select(static i => new ProcessOutput(ProcessOutputKind.StandardOutput, new string((char)('a' + i), 10)));
        var process = new StubManagedProcess(initialOutputs: lines);

        var (_, output) = await ProcessOutputCapture.WaitForExitWithOutputAsync(process, 25, TestContext.Current.CancellationToken);

        // 每行 10 字元＋換行；長度未達上限前仍會追加，第三行後即停止
        string[] captured = output.Split(Environment.NewLine, StringSplitOptions.RemoveEmptyEntries);
        Assert.Equal(["aaaaaaaaaa", "bbbbbbbbbb", "cccccccccc"], captured);
    }

    [Fact]
    public async Task WaitForExitWithOutputAsync_ConcurrentStdoutAndStderr_KeepsEveryLine()
    {
        const int LinesPerStream = 500;
        var process = new StubManagedProcess(interactive: true);

        var capture = ProcessOutputCapture.WaitForExitWithOutputAsync(process, int.MaxValue, TestContext.Current.CancellationToken);
        await Task.WhenAll(
            Task.Run(() => RaiseMany(process, "out", ProcessOutputKind.StandardOutput), TestContext.Current.CancellationToken),
            Task.Run(() => RaiseMany(process, "err", ProcessOutputKind.StandardError), TestContext.Current.CancellationToken));
        await process.StopAsync(TimeSpan.Zero, TestContext.Current.CancellationToken);

        var (_, output) = await capture;

        string[] captured = output.Split(Environment.NewLine, StringSplitOptions.RemoveEmptyEntries);
        Assert.Equal(LinesPerStream * 2, captured.Length);
        Assert.Equal(LinesPerStream, captured.Count(static line => line.StartsWith("out", StringComparison.Ordinal)));
        Assert.Equal(LinesPerStream, captured.Count(static line => line.StartsWith("err", StringComparison.Ordinal)));

        static void RaiseMany(StubManagedProcess target, string prefix, ProcessOutputKind kind)
        {
            for (int i = 0; i < LinesPerStream; i++)
            {
                target.RaiseOutput(prefix + i.ToString(System.Globalization.CultureInfo.InvariantCulture), kind);
            }
        }
    }

    [Fact]
    public async Task WaitForExitWithOutputAsync_Cancelled_ThrowsAndDisposesProcess()
    {
        var process = new StubManagedProcess(interactive: true);
        using var cts = CancellationTokenSource.CreateLinkedTokenSource(TestContext.Current.CancellationToken);

        var capture = ProcessOutputCapture.WaitForExitWithOutputAsync(process, 1024, cts.Token);
        await cts.CancelAsync();

        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => capture);
        Assert.True(process.Disposed.IsCompleted);
    }
}
