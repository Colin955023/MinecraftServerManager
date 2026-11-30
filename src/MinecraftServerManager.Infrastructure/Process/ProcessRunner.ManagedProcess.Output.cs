using System.Buffers;
using System.Text;
using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Core.Ports;

namespace MinecraftServerManager.Infrastructure.Process;

public sealed partial class ProcessRunner
{
    private sealed partial class ManagedProcess : IManagedProcess
    {
        public event Action<ProcessOutput>? OutputReceived
        {
            add
            {
                ArgumentNullException.ThrowIfNull(value);

                // 處理常式只由派送端在鎖外呼叫；訂閱時僅登記並請派送端先重播積壓輸出，確保順序且不並行
                bool replayNow;
                lock (_outputLock)
                {
                    _outputReceived += value;
                    replayNow = _dispatchCompleted;
                    if (!replayNow)
                    {
                        _replayRequested = true;
                    }
                }

                if (replayNow)
                {
                    // 派送已結束，不會再有並行呼叫，直接在呼叫端重播剩餘積壓
                    ReplayBacklog();
                }
                else
                {
                    _outputChannel.Writer.TryWrite(default);
                }
            }
            remove
            {
                lock (_outputLock)
                {
                    _outputReceived -= value;
                }
            }
        }

        /// <summary>以固定緩衝區讀取並切行；單行超過上限時只保留前段，不讓整行留在記憶體</summary>
        private async Task PumpAsync(StreamReader reader, ProcessOutputKind kind)
        {
            char[] buffer = ArrayPool<char>.Shared.Rent(ReadBufferSize);
            var line = new StringBuilder();
            bool truncating = false;
            bool skipLineFeed = false;
            try
            {
                int read;
                while ((read = await reader.ReadAsync(buffer.AsMemory(0, ReadBufferSize)).ConfigureAwait(false)) > 0)
                {
                    int start = 0;
                    if (skipLineFeed)
                    {
                        skipLineFeed = false;
                        if (buffer[0] == '\n')
                        {
                            start = 1;
                        }
                    }

                    while (start < read)
                    {
                        ReadOnlySpan<char> remaining = buffer.AsSpan(start, read - start);
                        int newline = remaining.IndexOfAny('\r', '\n');
                        ReadOnlySpan<char> segment = newline < 0 ? remaining : remaining[..newline];
                        if (!truncating)
                        {
                            int room = MaxOutputLineLength - line.Length;
                            line.Append(segment.Length <= room ? segment : segment[..room]);
                            truncating = segment.Length > room;
                        }

                        if (newline < 0)
                        {
                            break;
                        }

                        EmitLine(kind, line);
                        truncating = false;
                        start += newline + 1;
                        if (remaining[newline] == '\r')
                        {
                            if (start < read)
                            {
                                if (buffer[start] == '\n')
                                {
                                    start++;
                                }
                            }
                            else
                            {
                                skipLineFeed = true;
                            }
                        }
                    }
                }

                if (line.Length > 0 || truncating)
                {
                    EmitLine(kind, line);
                }
            }
            catch (Exception ex) when (ex is IOException or ObjectDisposedException)
            {
                Logger.Warning(ex, "讀取子行程 (PID: {Pid}) 輸出管線中斷", _pid);
            }
            finally
            {
                ArrayPool<char>.Shared.Return(buffer);
            }
        }

        private void EmitLine(ProcessOutputKind kind, StringBuilder line)
        {
            // 先截斷再轉字串，超長行不必配置完整字串
            var output = new ProcessOutput(kind, SanitizeOutputLine(line.ToString(0, Math.Min(line.Length, MaxOutputLineLength))));
            NotifyOutputLineObserved(output);
            _outputChannel.Writer.TryWrite(new DispatchItem(output));
            line.Clear();
        }

        private void NotifyOutputLineObserved(ProcessOutput output)
        {
            try
            {
                OutputLineObserved?.Invoke(output);
            }
            catch (Exception ex)
            {
                Logger.Warning(ex, "處理子行程即時輸出事件時發生例外");
            }
        }

        private async Task DispatchOutputAsync()
        {
            await foreach (DispatchItem item in _outputChannel.Reader.ReadAllAsync().ConfigureAwait(false))
            {
                ReplayBacklogIfRequested();
                if (item.Output is not { } output)
                {
                    continue;
                }

                Action<ProcessOutput>? handler;
                ProcessOutput[]? backlog = null;
                lock (_outputLock)
                {
                    handler = _outputReceived;
                    if (handler is null)
                    {
                        _pendingOutput.Enqueue(output);
                        while (_pendingOutput.Count > MaxPendingOutputLines)
                        {
                            _pendingOutput.Dequeue();
                            Interlocked.Increment(ref _droppedOutputLines);
                        }
                    }
                    else if (_pendingOutput.Count > 0)
                    {
                        backlog = [.. _pendingOutput];
                        _pendingOutput.Clear();
                        _replayRequested = false;
                    }
                }

                if (handler is not null)
                {
                    if (backlog is not null)
                    {
                        foreach (ProcessOutput pending in backlog)
                        {
                            NotifyOutputReceived(handler, pending);
                        }
                    }

                    NotifyOutputReceived(handler, output);
                }
            }

            bool replay;
            lock (_outputLock)
            {
                _dispatchCompleted = true;
                replay = _replayRequested;
                _replayRequested = false;
            }

            if (replay)
            {
                ReplayBacklog();
            }
        }

        private void ReplayBacklogIfRequested()
        {
            lock (_outputLock)
            {
                if (!_replayRequested)
                {
                    return;
                }

                _replayRequested = false;
            }

            ReplayBacklog();
        }

        /// <summary>於鎖內取出積壓輸出，在鎖外依序交給目前的處理常式</summary>
        private void ReplayBacklog()
        {
            Action<ProcessOutput>? handler;
            ProcessOutput[] backlog;
            lock (_outputLock)
            {
                handler = _outputReceived;
                if (handler is null || _pendingOutput.Count == 0)
                {
                    return;
                }

                backlog = [.. _pendingOutput];
                _pendingOutput.Clear();
            }

            foreach (ProcessOutput output in backlog)
            {
                NotifyOutputReceived(handler, output);
            }
        }

        private readonly record struct DispatchItem(ProcessOutput? Output);

        private static void NotifyOutputReceived(Action<ProcessOutput> handler, ProcessOutput output)
        {
            try
            {
                handler(output);
            }
            catch (Exception ex)
            {
                Logger.Warning(ex, "處理子行程輸出事件時發生例外");
            }
        }
    }

    private const int MaxOutputLineLength = 8192;

    private static readonly SearchValues<char> InvalidControlOrEscapeChars = SearchValues.Create(
        "\x00\x01\x02\x03\x04\x05\x06\x07\x08\x0A\x0B\x0C\x0D\x0E\x0F" +
        "\x10\x11\x12\x13\x14\x15\x16\x17\x18\x19\x1A\x1B\x1C\x1D\x1E\x1F\x7F");

    /// <summary>清洗行程輸出單行文字，過濾 ANSI 逸出序列與非列印控制字元並限制單行上限</summary>
    internal static string SanitizeOutputLine(string line)
    {
        if (string.IsNullOrEmpty(line))
        {
            return string.Empty;
        }

        if (line.Length > MaxOutputLineLength)
        {
            line = line[..MaxOutputLineLength];
        }

        if (!line.AsSpan().ContainsAny(InvalidControlOrEscapeChars))
        {
            return line;
        }

        string withoutAnsi = line.Contains('\x1B') ? ModHelpers.StripColorAndFormattingCodes(line) : line;

        if (!withoutAnsi.AsSpan().ContainsAny(InvalidControlOrEscapeChars))
        {
            return withoutAnsi;
        }

        Span<char> buffer = withoutAnsi.Length <= 512
            ? stackalloc char[withoutAnsi.Length]
            : new char[withoutAnsi.Length];
        int written = 0;
        foreach (char ch in withoutAnsi)
        {
            if (ch is '\t' or (>= (char)0x20 and not (char)0x7F))
            {
                buffer[written++] = ch;
            }
        }

        return new string(buffer[..written]);
    }
}
