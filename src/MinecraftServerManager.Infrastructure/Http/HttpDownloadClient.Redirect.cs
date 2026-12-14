using MinecraftServerManager.Core;
using MinecraftServerManager.Core.Ports;

namespace MinecraftServerManager.Infrastructure.Http;

public sealed partial class HttpDownloadClient
{
    private async Task<HttpResponseMessage> SendAndDisposeRequestAsync(HttpRequestMessage request, CancellationToken cancellationToken)
    {
        using (request)
        {
            string? host = request.RequestUri?.Host;
            if (!string.IsNullOrEmpty(host))
            {
                await _rateLimitPacer.WaitIfNeededAsync(host, cancellationToken).ConfigureAwait(false);
            }

            var response = await _client.SendAsync(request, HttpCompletionOption.ResponseHeadersRead, cancellationToken).ConfigureAwait(false);
            if (!string.IsNullOrEmpty(host))
            {
                _rateLimitPacer.ObserveResponse(host, response.Headers);
            }

            return response;
        }
    }

    private async Task<HttpResponseMessage> SendWithRedirectsAsync(
        Uri initialUri,
        int maxRedirects,
        RedirectHostPolicy redirectHostPolicy,
        CancellationToken cancellationToken,
        long? fromByte = null,
        string? ifRangeTag = null,
        string? ifNoneMatch = null)
    {
        if (!redirectHostPolicy.IsAllowed(initialUri))
        {
            throw new HttpSecurityException($"HTTP 請求主機不在允許的白名單內：{initialUri.Host}");
        }

        var currentUri = initialUri;
        for (int redirect = 0; ; redirect++)
        {
            using var request = new HttpRequestMessage(HttpMethod.Get, currentUri);
            EnsureUserAgent(request);
            if (!string.IsNullOrWhiteSpace(ifNoneMatch))
            {
                request.Headers.TryAddWithoutValidation("If-None-Match", ifNoneMatch);
            }

            if (fromByte.HasValue && fromByte.Value >= 0)
            {
                request.Headers.Range = new System.Net.Http.Headers.RangeHeaderValue(fromByte.Value, null);
                if (!string.IsNullOrWhiteSpace(ifRangeTag))
                {
                    request.Headers.IfRange = new System.Net.Http.Headers.RangeConditionHeaderValue(ifRangeTag);
                }
            }
            await _rateLimitPacer.WaitIfNeededAsync(currentUri.Host, cancellationToken).ConfigureAwait(false);
            var response = await _client.SendAsync(request, HttpCompletionOption.ResponseHeadersRead, cancellationToken).ConfigureAwait(false);
            _rateLimitPacer.ObserveResponse(currentUri.Host, response.Headers);
            if (!RedirectStatuses.Contains(response.StatusCode))
            {
                return response;
            }

            if (redirect >= maxRedirects || response.Headers.Location is null)
            {
                response.Dispose();
                throw new HttpSecurityException("HTTP redirect 超過安全上限或缺少 Location");
            }

            var nextUri = response.Headers.Location.IsAbsoluteUri
                ? response.Headers.Location
                : new Uri(currentUri, response.Headers.Location);
            response.Dispose();
            HttpUrlPolicy.ValidateStatic(nextUri);
            if (!redirectHostPolicy.IsAllowed(nextUri))
            {
                throw new HttpSecurityException($"HTTP redirect 目標主機不在允許的白名單內：{nextUri.Host}");
            }

            currentUri = nextUri;
        }
    }

    private void EnsureUserAgent(HttpRequestMessage request)
    {
        if (request.Headers.UserAgent.Count == 0 && _client.DefaultRequestHeaders.UserAgent.Count == 0)
        {
            request.Headers.UserAgent.ParseAdd($"{AppInfo.AppId}/{AppInfo.Version} (+{AppInfo.RepositoryUrl})");
        }
    }
}
