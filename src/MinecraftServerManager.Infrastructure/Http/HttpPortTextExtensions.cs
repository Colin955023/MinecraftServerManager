using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.Logging;

namespace MinecraftServerManager.Infrastructure.Http;

/// <summary><see cref="IHttpPort"/> 的純文字讀取共用擴充方法</summary>
internal static class HttpPortTextExtensions
{
    /// <summary>取得遠端純文字內容；非取消例外時記錄警告並回傳 null</summary>
    public static async Task<string?> TryGetTextAsync(
        this IHttpPort httpPort,
        Uri uri,
        RedirectHostPolicy redirectHostPolicy,
        ComponentLogger logger,
        string failureMessage,
        CancellationToken cancellationToken)
    {
        try
        {
            return await httpPort.GetTextAsync(uri, redirectHostPolicy, cancellationToken).ConfigureAwait(false);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            logger.Warning(ex, failureMessage, uri);
            return null;
        }
    }
}
