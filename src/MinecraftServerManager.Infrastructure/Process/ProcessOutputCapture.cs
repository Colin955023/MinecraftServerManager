using System.Text;
using MinecraftServerManager.Core.Ports;

namespace MinecraftServerManager.Infrastructure.Process;

/// <summary>等待短命行程結束並收集其輸出（標準輸出與錯誤可能並行回呼，超過上限即捨棄後續行）</summary>
internal static class ProcessOutputCapture
{
    /// <summary>收集輸出直到行程結束並釋放行程，回傳結束結果與輸出文字</summary>
    public static async Task<(ProcessExitResult Result, string Output)> WaitForExitWithOutputAsync(
        IManagedProcess process,
        int maxChars,
        CancellationToken cancellationToken)
    {
        var output = new StringBuilder();
        var outputLock = new Lock();
        ProcessExitResult result;
        await using (process.ConfigureAwait(false))
        {
            process.OutputReceived += item =>
            {
                lock (outputLock)
                {
                    if (output.Length < maxChars)
                    {
                        output.AppendLine(item.Text);
                    }
                }
            };
            result = await process.WaitForExitAsync(cancellationToken).ConfigureAwait(false);
        }

        lock (outputLock)
        {
            return (result, output.ToString());
        }
    }
}
