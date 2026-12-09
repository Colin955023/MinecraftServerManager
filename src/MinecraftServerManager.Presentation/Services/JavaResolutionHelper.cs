using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.Logging;

namespace MinecraftServerManager.Presentation.Services;

/// <summary>Java 執行檔解析與版本最佳匹配輔助</summary>
public static class JavaResolutionHelper
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(JavaResolutionHelper));

    /// <summary>查詢 Minecraft 版本所需的 Java major；線上查詢失敗時改用快取，仍無資料回傳 null</summary>
    public static async Task<int?> GetRequiredMajorWithCacheFallbackAsync(
        IMinecraftJavaRequirementService requirementService,
        string minecraftVersion,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(requirementService);
        int? requiredMajor;
        try
        {
            requiredMajor = await requirementService.GetRequiredJavaMajorAsync(minecraftVersion, cancellationToken).ConfigureAwait(false);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "查詢 Minecraft {Version} 的 Java 需求失敗，改用快取", minecraftVersion);
            requiredMajor = requirementService.GetCachedJavaMajor(minecraftVersion);
        }

        return requiredMajor is > 0 ? requiredMajor : null;
    }

    /// <summary>尋找符合指定 major 版本的最佳 Java 執行環境；版本不相符時回傳 null</summary>
    public static async Task<JavaRuntimeInfo?> FindMatchingJavaAsync(
        IJavaRuntimeDetector detector,
        int targetMajor,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(detector);
        try
        {
            var matched = await detector.FindBestMatchAsync(targetMajor, cancellationToken).ConfigureAwait(false);
            if (matched is not null && matched.MajorVersion == targetMajor)
            {
                return matched;
            }
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "偵測 Java {Major} 執行環境時發生錯誤", targetMajor);
        }

        return null;
    }

    /// <summary>列舉本機已安裝的 Java 主要版本清單字串（例如 "Java 17、Java 21"）</summary>
    public static async Task<string> FormatInstalledJavaVersionsAsync(
        IJavaRuntimeDetector detector,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(detector);
        try
        {
            var all = await detector.DetectAsync(forceRefresh: false, cancellationToken).ConfigureAwait(false);
            if (all.Count > 0)
            {
                return string.Join("、", all.Select(static j => j.MajorVersion).Distinct().Order().Select(static m => $"Java {m}"));
            }
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "列舉本機已安裝 Java 清單失敗");
        }

        return "無";
    }

    /// <summary>依指定執行檔路徑於既有的偵測清單中比對 Java 環境資訊（不分大小寫）；找不到時回傳 null</summary>
    public static JavaRuntimeInfo? MatchByExecutablePath(IReadOnlyList<JavaRuntimeInfo> detected, string? executablePath)
    {
        ArgumentNullException.ThrowIfNull(detected);
        string? trimmed = executablePath?.Trim();
        return string.IsNullOrEmpty(trimmed)
            ? null
            : detected.FirstOrDefault(j => string.Equals(j.ExecutablePath, trimmed, StringComparison.OrdinalIgnoreCase));
    }

    /// <summary>依指定執行檔路徑於本機偵測清單中比對對應的 Java 環境資訊；找不到時回傳 null</summary>
    public static async Task<JavaRuntimeInfo?> FindByExecutablePathAsync(
        IJavaRuntimeDetector detector,
        string? executablePath,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(detector);
        string? trimmed = executablePath?.Trim();
        if (string.IsNullOrEmpty(trimmed))
        {
            return null;
        }

        var detected = await detector.DetectAsync(forceRefresh: false, cancellationToken).ConfigureAwait(false);
        return MatchByExecutablePath(detected, trimmed);
    }

    /// <summary>依指定執行檔路徑比對 Java 環境資訊；快取找不到時自動強制重新偵測一次</summary>
    public static async Task<JavaRuntimeInfo?> FindRuntimeByPathAsync(
        IJavaRuntimeDetector detector,
        string? executablePath,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(detector);
        string? trimmed = executablePath?.Trim();
        if (string.IsNullOrEmpty(trimmed))
        {
            return null;
        }

        var cached = await detector.DetectAsync(forceRefresh: false, cancellationToken).ConfigureAwait(false);
        if (MatchByExecutablePath(cached, trimmed) is { } match)
        {
            return match;
        }

        var refreshed = await detector.DetectAsync(forceRefresh: true, cancellationToken).ConfigureAwait(false);
        return MatchByExecutablePath(refreshed, trimmed);
    }
}
