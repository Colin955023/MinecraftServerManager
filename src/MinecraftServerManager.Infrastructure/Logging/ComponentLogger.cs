using System.Diagnostics.CodeAnalysis;
using Microsoft.Extensions.Logging;

namespace MinecraftServerManager.Infrastructure.Logging;

/// <summary>以元件名稱為類別的記錄器，只有 Information／Warning／Error；參數以 <c>params ReadOnlySpan</c> 傳遞，層級未啟用時不配置陣列</summary>
public sealed class ComponentLogger
{
    private readonly ILogger _logger;

    public ComponentLogger(ILogger logger)
    {
        ArgumentNullException.ThrowIfNull(logger);
        _logger = logger;
    }

    public void Information(string message, params ReadOnlySpan<object?> args) => Log(LogLevel.Information, null, message, args);

    public void Warning(string message, params ReadOnlySpan<object?> args) => Log(LogLevel.Warning, null, message, args);

    public void Warning(Exception? exception, string message, params ReadOnlySpan<object?> args) => Log(LogLevel.Warning, exception, message, args);

    public void Error(string message, params ReadOnlySpan<object?> args) => Log(LogLevel.Error, null, message, args);

    public void Error(Exception? exception, string message, params ReadOnlySpan<object?> args) => Log(LogLevel.Error, exception, message, args);

    [SuppressMessage("Performance", "CA1848", Justification = "元件化記錄器需保留呼叫端的動態記錄層級與訊息範本")]
    [SuppressMessage("Usage", "CA2254", Justification = "元件化記錄器的訊息範本由各工作流程提供")]
    private void Log(LogLevel level, Exception? exception, string message, ReadOnlySpan<object?> args)
    {
        if (_logger.IsEnabled(level))
        {
            _logger.Log(level, exception, message, args.ToArray());
        }
    }
}
