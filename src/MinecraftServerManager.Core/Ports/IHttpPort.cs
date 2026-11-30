using System.Collections.Frozen;
using System.Text.Json;
using MinecraftServerManager.Core.Utilities;

namespace MinecraftServerManager.Core.Ports;

/// <summary>HTTP 重新導向目標主機的允許原則</summary>
public sealed class RedirectHostPolicy
{
    private readonly FrozenSet<string>? _allowedHosts;

    private RedirectHostPolicy(FrozenSet<string>? allowedHosts)
    {
        _allowedHosts = allowedHosts;
    }

    /// <summary>僅要求每一跳均為公開 HTTPS 位址，不額外限定主機名稱</summary>
    public static RedirectHostPolicy PublicOnly { get; } = new(null);

    /// <summary>要求初始網址與每一跳重新導向均位於指定主機白名單內（且須為 HTTPS 預設埠無使用者資訊）</summary>
    public static RedirectHostPolicy AllowHosts(params IEnumerable<string> hosts)
    {
        ArgumentNullException.ThrowIfNull(hosts);
        var set = hosts
            .Where(static h => !string.IsNullOrWhiteSpace(h))
            .Select(static h => h.Trim())
            .ToFrozenSet(StringComparer.OrdinalIgnoreCase);
        if (set.Count == 0)
        {
            throw new ArgumentException("主機白名單不可為空", nameof(hosts));
        }

        return new RedirectHostPolicy(set);
    }

    /// <summary>檢查指定網址是否符合此主機原則</summary>
    public bool IsAllowed(Uri uri)
    {
        ArgumentNullException.ThrowIfNull(uri);
        if (_allowedHosts is null)
        {
            return true;
        }

        return uri.Scheme == Uri.UriSchemeHttps
            && uri.IsDefaultPort
            && string.IsNullOrEmpty(uri.UserInfo)
            && _allowedHosts.Contains(uri.Host);
    }
}

/// <summary>HTTP 傳輸進度通知</summary>
public sealed record HttpProgress(long BytesDownloaded, long TotalBytes);

/// <summary>HTTP 操作結果</summary>
public sealed record HttpResult(bool Success, string? Error = null, long BytesProcessed = 0);

/// <summary>保留 HTTP 狀態、失敗類型與 ETag 的 JSON 回應封裝；處置時一併釋放可處置之內容</summary>
public sealed record HttpJsonResponse<T>(
    int? StatusCode,
    T? Payload,
    string ErrorKind = "",
    string? ETag = null) : IDisposable
{
    public bool IsSuccess => StatusCode is >= 200 and <= 299 && Payload is not null;

    public void Dispose()
    {
        if (Payload is IDisposable disposable)
        {
            disposable.Dispose();
        }
    }
}

/// <summary>HTTP 傳輸與下載服務連接埠契約</summary>
public interface IHttpPort
{
    /// <summary>安全下載檔案至指定路徑並執行雜湊、邊界與重新導向主機驗證</summary>
    public Task<HttpResult> DownloadAsync(
        Uri uri,
        string targetPath,
        RedirectHostPolicy redirectHostPolicy,
        IProgress<HttpProgress>? progress = null,
        string? expectedHash = null,
        string expectedHashAlgorithm = HashAlgorithmNames.Sha256,
        CancellationToken cancellationToken = default);

    /// <summary>取得遠端 JSON 文件（呼叫端負責處置）</summary>
    public Task<HttpJsonResponse<JsonDocument>> GetJsonDocumentAsync(
        Uri uri,
        CancellationToken cancellationToken = default);

    /// <summary>條件式取得 JSON：帶 <c>If-None-Match</c>；未變更時回傳 304、Payload 為 null（呼叫端負責處置）</summary>
    public Task<HttpJsonResponse<JsonDocument>> GetJsonDocumentIfChangedAsync(
        Uri uri,
        string? etag,
        CancellationToken cancellationToken = default);

    /// <summary>安全取得遠端文字內容，重新導向僅限指定主機原則</summary>
    public Task<string?> GetTextAsync(
        Uri uri,
        RedirectHostPolicy redirectHostPolicy,
        CancellationToken cancellationToken = default);

    /// <summary>安全傳送 POST JSON 請求並取得 JSON 文件回應（呼叫端負責處置）</summary>
    public Task<HttpJsonResponse<JsonDocument>> PostJsonAsync(
        Uri uri,
        string jsonPayload,
        CancellationToken cancellationToken = default);
}
