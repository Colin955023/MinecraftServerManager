using System.Collections.Frozen;
using System.Text;
using MinecraftServerManager.Core.Errors;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.Logging;

namespace MinecraftServerManager.Infrastructure.Java;

/// <summary>透過 Windows winget 套件管理員安裝、檢查更新與升級 Java</summary>
public sealed class JavaWingetInstaller : IJavaInstaller
{
    private const uint WingetErrorUpdateNotApplicable = 0x8A15002B;
    private const uint WingetErrorNoApplicationsFound = 0x8A150014;
    private const int MaxListOutputChars = 64 * 1024;
    private static readonly TimeSpan AvailabilityProbeTimeout = TimeSpan.FromSeconds(15);
    private static readonly TimeSpan ListQueryTimeout = TimeSpan.FromSeconds(20);

    private static readonly FrozenDictionary<uint, string> WingetErrorMessages = new Dictionary<uint, string>
    {
        [1602] = "使用者取消安裝",
        [1603] = "安裝過程發生嚴重錯誤",
        [1618] = "另一個安裝程式正在執行中，請稍後重試",
        [0x800704C7] = "使用者取消安裝或拒絕 UAC 驗證",
        [0x80070005] = "存取被拒，需要系統管理員權限",
        [0x8A150008] = "下載套件失敗",
        [0x8A15000F] = "下載套件逾時或網路連線中斷",
        [0x8A150010] = "套件雜湊值不相符，檔案可能損毀",
        [0x8A150011] = "未在來源找到指定的 Java 套件",
        [0x8A150014] = "本機或來源找不到相符套件",
        [0x8A15002B] = "沒有可套用的更新（已是最新版本）",
        [0x8A15002C] = "系統環境或架構不支援此套件",
        [0x8A150039] = "授權條款未接受",
        [0x8A150044] = "安裝程式執行失敗",
        [0x8A150056] = "系統已安裝此版本套件",
        [0x8A150061] = "系統已安裝此版本套件",
    }.ToFrozenDictionary();

    private static readonly string[] WingetVersionArgs = ["--version"];

    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(JavaWingetInstaller));

    private readonly IProcessRunner _processRunner;

    public JavaWingetInstaller(IProcessRunner processRunner)
    {
        ArgumentNullException.ThrowIfNull(processRunner);
        _processRunner = processRunner;
    }

    private async Task<bool> IsWingetAvailableAsync(CancellationToken cancellationToken)
    {
        // 首次執行 winget 可能卡在來源初始化，設逾時避免安裝流程無限等待
        using var timeoutCts = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        timeoutCts.CancelAfter(AvailabilityProbeTimeout);
        try
        {
            var process = await _processRunner.StartAsync(
                new ProcessStartSpec("winget", WingetVersionArgs),
                cancellationToken: timeoutCts.Token).ConfigureAwait(false);
            await using (process.ConfigureAwait(false))
            {
                var result = await process.WaitForExitAsync(timeoutCts.Token).ConfigureAwait(false);
                return result.ExitCode == 0;
            }
        }
        catch (OperationCanceledException) when (!cancellationToken.IsCancellationRequested)
        {
            Logger.Warning("偵測 winget 可用性逾時 ({Timeout})", AvailabilityProbeTimeout);
            return false;
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "偵測 winget 可用性失敗");
            return false;
        }
    }

    private async Task EnsureWingetAvailableAsync(CancellationToken cancellationToken)
    {
        if (!await IsWingetAvailableAsync(cancellationToken).ConfigureAwait(false))
        {
            throw new JavaInstallException("無法呼叫 winget 工具，請確認系統已安裝「應用程式安裝程式 (App Installer)」");
        }
    }

    public async Task<ProcessExitResult> InstallWithWingetAsync(
        int majorVersion,
        CancellationToken cancellationToken = default)
    {
        await EnsureWingetAvailableAsync(cancellationToken).ConfigureAwait(false);
        string packageId = ResolvePackageId(majorVersion);

        return await RunInteractivePackageCommandAsync(
            verb: "install",
            actionLabel: "安裝",
            packageId: packageId,
            treatNoUpdateAsSuccess: false,
            cancellationToken: cancellationToken).ConfigureAwait(false);
    }

    public async Task<IReadOnlyList<JavaUpdateCheckItem>> CheckUpdatesWithWingetAsync(
        IReadOnlyList<JavaRuntimeInfo> runtimes,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(runtimes);
        cancellationToken.ThrowIfCancellationRequested();

        await EnsureWingetAvailableAsync(cancellationToken).ConfigureAwait(false);
        if (runtimes.Count == 0)
        {
            return [];
        }

        var queryCache = new Dictionary<string, WingetQueryOutcome>(StringComparer.OrdinalIgnoreCase);
        var results = new JavaUpdateCheckItem[runtimes.Count];

        for (int i = 0; i < runtimes.Count; i++)
        {
            cancellationToken.ThrowIfCancellationRequested();
            JavaRuntimeInfo runtime = runtimes[i];
            IReadOnlyList<string> candidates = JavaWingetPackageCatalog.GetCandidatePackageIds(runtime.Vendor, runtime.MajorVersion);
            if (candidates.Count == 0)
            {
                results[i] = new JavaUpdateCheckItem(runtime.ExecutablePath, JavaWingetUpdateState.NotManagedByWinget);
                continue;
            }

            results[i] = await ResolveRuntimeUpdateAsync(runtime, candidates, queryCache, cancellationToken).ConfigureAwait(false);
        }

        ResolveDuplicatePackageMatches(runtimes, results);
        return results;
    }

    public async Task<ProcessExitResult> UpgradeWithWingetAsync(
        string packageId,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(packageId);
        if (!JavaWingetPackageCatalog.IsValidPackageId(packageId))
        {
            throw new JavaInstallException($"無效的 winget 套件識別碼：{packageId}");
        }

        await EnsureWingetAvailableAsync(cancellationToken).ConfigureAwait(false);

        return await RunInteractivePackageCommandAsync(
            verb: "upgrade",
            actionLabel: "升級",
            packageId: packageId,
            treatNoUpdateAsSuccess: true,
            cancellationToken: cancellationToken).ConfigureAwait(false);
    }

    private async Task<ProcessExitResult> RunInteractivePackageCommandAsync(
        string verb,
        string actionLabel,
        string packageId,
        bool treatNoUpdateAsSuccess,
        CancellationToken cancellationToken)
    {
        try
        {
            // 以 --id/--exact 精確比對並限定官方 winget 來源，避免名稱模糊比對誤裝其他套件
            var process = await _processRunner.StartAsync(
                new ProcessStartSpec(
                    "winget",
                    [verb, "--id", packageId, "--exact", "--source", "winget", "--accept-package-agreements", "--accept-source-agreements"],
                    CreateNoWindow: false,
                    UseShellExecute: true),
                cancellationToken: cancellationToken).ConfigureAwait(false);
            await using (process.ConfigureAwait(false))
            {
                var result = await process.WaitForExitAsync(cancellationToken).ConfigureAwait(false);
                if (result.ExitCode == 0)
                {
                    return result;
                }

                uint unsignedCode = unchecked((uint)result.ExitCode);
                if (treatNoUpdateAsSuccess && unsignedCode == WingetErrorUpdateNotApplicable)
                {
                    Logger.Information("winget 套件 {PackageId} 沒有可套用的更新（已是最新版本，0x8A15002B）", packageId);
                    return result;
                }

                string hexCode = $"0x{unsignedCode:X8}";
                string reason = FormatExitCodeReason(unsignedCode, hexCode);
                throw new JavaInstallException($"透過 winget {actionLabel} {packageId} 失敗：{reason}");
            }
        }
        catch (Exception ex) when (ex is not JavaInstallException and not OperationCanceledException)
        {
            throw new JavaInstallException($"透過 winget {actionLabel} {packageId} 發生例外：{ex.Message}", ex);
        }
    }

    private async Task<JavaUpdateCheckItem> ResolveRuntimeUpdateAsync(
        JavaRuntimeInfo runtime,
        IReadOnlyList<string> candidates,
        Dictionary<string, WingetQueryOutcome> queryCache,
        CancellationToken cancellationToken)
    {
        string? firstFailureMessage = null;
        var matchedEntries = new List<(string PackageId, JavaWingetListEntry Entry)>();

        foreach (string candidateId in candidates)
        {
            cancellationToken.ThrowIfCancellationRequested();

            if (!queryCache.TryGetValue(candidateId, out var outcome))
            {
                outcome = await QueryWingetPackageAsync(candidateId, cancellationToken).ConfigureAwait(false);
                queryCache[candidateId] = outcome;
            }

            if (outcome.Entry is not null)
            {
                matchedEntries.Add((candidateId, outcome.Entry));
            }
            else if (outcome.ErrorMessage is not null && firstFailureMessage is null)
            {
                firstFailureMessage = outcome.ErrorMessage;
            }
        }

        if (matchedEntries.Count > 0)
        {
            var (PackageId, Entry) = SelectBestCandidateForRuntime(runtime, matchedEntries);
            return CreateFoundItem(runtime.ExecutablePath, PackageId, Entry);
        }

        if (firstFailureMessage is not null)
        {
            return new JavaUpdateCheckItem(
                runtime.ExecutablePath,
                JavaWingetUpdateState.CheckFailed,
                ErrorMessage: firstFailureMessage);
        }

        return new JavaUpdateCheckItem(runtime.ExecutablePath, JavaWingetUpdateState.NotManagedByWinget);
    }

    private static (string PackageId, JavaWingetListEntry Entry) SelectBestCandidateForRuntime(
        JavaRuntimeInfo runtime,
        List<(string PackageId, JavaWingetListEntry Entry)> matchedEntries)
    {
        if (matchedEntries.Count == 1)
        {
            return matchedEntries[0];
        }

        int bestIndex = 0;
        int bestScore = int.MinValue;
        for (int i = 0; i < matchedEntries.Count; i++)
        {
            var (packageId, entry) = matchedEntries[i];
            int score = ScoreVersionPrefixMatch(runtime.DetailedVersion, entry.InstalledVersion);
            if (packageId.EndsWith(".JRE", StringComparison.OrdinalIgnoreCase) &&
                runtime.ExecutablePath.Contains("jre", StringComparison.OrdinalIgnoreCase))
            {
                score += 1;
            }

            if (score > bestScore)
            {
                bestScore = score;
                bestIndex = i;
            }
        }

        return matchedEntries[bestIndex];
    }

    private static JavaUpdateCheckItem CreateFoundItem(
        string executablePath,
        string packageId,
        JavaWingetListEntry entry)
    {
        var state = entry.HasUpdate
            ? JavaWingetUpdateState.UpdateAvailable
            : JavaWingetUpdateState.UpToDate;

        return new JavaUpdateCheckItem(
            ExecutablePath: executablePath,
            State: state,
            WingetPackageId: packageId,
            InstalledWingetVersion: entry.InstalledVersion,
            AvailableVersion: entry.AvailableVersion);
    }

    /// <summary>同一個 winget 套件僅對應單一本機安裝，多份同廠商同主版安裝時優先配對版本前綴相符者</summary>
    private static void ResolveDuplicatePackageMatches(
        IReadOnlyList<JavaRuntimeInfo> runtimes,
        JavaUpdateCheckItem[] results)
    {
        var indicesByPackageId = new Dictionary<string, List<int>>(StringComparer.OrdinalIgnoreCase);
        for (int i = 0; i < results.Length; i++)
        {
            string? packageId = results[i].WingetPackageId;
            if (string.IsNullOrWhiteSpace(packageId))
            {
                continue;
            }

            if (!indicesByPackageId.TryGetValue(packageId, out var list))
            {
                list = [];
                indicesByPackageId[packageId] = list;
            }

            list.Add(i);
        }

        foreach (var indices in indicesByPackageId.Values)
        {
            if (indices.Count <= 1)
            {
                continue;
            }

            int winnerIndex = indices[0];
            int bestScore = int.MinValue;
            foreach (int idx in indices)
            {
                int score = ScoreVersionPrefixMatch(runtimes[idx].DetailedVersion, results[idx].InstalledWingetVersion);
                if (score > bestScore)
                {
                    bestScore = score;
                    winnerIndex = idx;
                }
            }

            foreach (int idx in indices)
            {
                if (idx != winnerIndex)
                {
                    results[idx] = new JavaUpdateCheckItem(
                        runtimes[idx].ExecutablePath,
                        JavaWingetUpdateState.NotManagedByWinget);
                }
            }
        }
    }

    internal static int ScoreVersionPrefixMatch(string? runtimeDetailedVersion, string? wingetInstalledVersion)
    {
        if (string.IsNullOrWhiteSpace(runtimeDetailedVersion) || string.IsNullOrWhiteSpace(wingetInstalledVersion))
        {
            return 1;
        }

        string runtimeTrimmed = runtimeDetailedVersion.Trim();
        string wingetNorm = wingetInstalledVersion.Trim();
        string runtimeNorm = NormalizeRuntimeVersionForWinget(runtimeTrimmed);

        if (string.Equals(runtimeNorm, wingetNorm, StringComparison.OrdinalIgnoreCase) ||
            string.Equals(runtimeTrimmed, wingetNorm, StringComparison.OrdinalIgnoreCase))
        {
            return 4;
        }

        if (IsVersionPrefixMatch(wingetNorm, runtimeNorm) ||
            IsVersionPrefixMatch(runtimeNorm, wingetNorm))
        {
            return 3;
        }

        // Oracle Java 8 的 "1.8.0_351" 在 winget 常記為 "8.0.3510.10"
        if (runtimeTrimmed.StartsWith("1.8.0_", StringComparison.OrdinalIgnoreCase) &&
            wingetNorm.StartsWith($"{runtimeNorm}0.", StringComparison.OrdinalIgnoreCase))
        {
            return 2;
        }

        return 0;
    }

    private static string NormalizeRuntimeVersionForWinget(string version)
    {
        // Java 8 常以 "1.8.0_351" 表示，而 winget 多標為 "8.0.3510.10"
        string normalized = version.StartsWith("1.", StringComparison.Ordinal)
            ? version[2..]
            : version;

        return normalized.Replace('_', '.');
    }

    private static bool IsVersionPrefixMatch(string full, string prefix)
    {
        if (prefix.Length == 0 || full.Length <= prefix.Length)
        {
            return false;
        }

        if (!full.StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
        {
            return false;
        }

        char nextChar = full[prefix.Length];
        return nextChar is '.' or '+' or '-' or '_';
    }

    private async Task<WingetQueryOutcome> QueryWingetPackageAsync(
        string packageId,
        CancellationToken cancellationToken)
    {
        // 逐筆查詢避免並行鎖定 winget SQLite 來源索引，並設定單次逾時防止卡死
        using var timeoutCts = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        timeoutCts.CancelAfter(ListQueryTimeout);

        try
        {
            var process = await _processRunner.StartAsync(
                new ProcessStartSpec(
                    "winget",
                    ["list", "--id", packageId, "--exact", "--source", "winget", "--accept-source-agreements", "--disable-interactivity"],
                    CreateNoWindow: true,
                    UseShellExecute: false),
                cancellationToken: timeoutCts.Token).ConfigureAwait(false);

            var output = new StringBuilder();
            var outputLock = new Lock();
            ProcessExitResult result;
            await using (process.ConfigureAwait(false))
            {
                process.OutputReceived += item =>
                {
                    lock (outputLock)
                    {
                        if (output.Length < MaxListOutputChars)
                        {
                            output.AppendLine(item.Text);
                        }
                    }
                };

                result = await process.WaitForExitAsync(timeoutCts.Token).ConfigureAwait(false);
            }

            uint unsignedCode = unchecked((uint)result.ExitCode);
            if (unsignedCode == WingetErrorNoApplicationsFound)
            {
                return WingetQueryOutcome.NotFound();
            }

            if (result.ExitCode != 0)
            {
                string hexCode = $"0x{unsignedCode:X8}";
                return WingetQueryOutcome.Failed(FormatExitCodeReason(unsignedCode, hexCode));
            }

            string text;
            lock (outputLock)
            {
                text = output.ToString();
            }

            JavaWingetListEntry? entry = JavaWingetOutputParser.ParseListOutput(text, packageId);
            return entry is not null
                ? WingetQueryOutcome.Found(entry)
                : WingetQueryOutcome.NotFound();
        }
        catch (OperationCanceledException) when (!cancellationToken.IsCancellationRequested)
        {
            Logger.Warning("查詢 winget 套件 {PackageId} 更新逾時 ({Timeout})", packageId, ListQueryTimeout);
            return WingetQueryOutcome.Failed($"查詢 {packageId} 更新逾時");
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "查詢 winget 套件 {PackageId} 更新失敗", packageId);
            return WingetQueryOutcome.Failed($"查詢 {packageId} 失敗：{ex.Message}");
        }
    }

    private static string FormatExitCodeReason(uint unsignedCode, string hexCode) =>
        WingetErrorMessages.TryGetValue(unsignedCode, out string? message)
            ? $"{message} ({hexCode})"
            : $"結束代碼: {hexCode}";

    internal static string ResolvePackageId(int majorVersion)
    {
        if (majorVersion == 8)
        {
            return "Oracle.JavaRuntimeEnvironment";
        }

        if (majorVersion > 8)
        {
            return $"Microsoft.OpenJDK.{majorVersion}";
        }

        throw new JavaInstallException($"不支援自動安裝 Java 主要版本 {majorVersion}，請手動前往官網下載");
    }

    private readonly record struct WingetQueryOutcome(JavaWingetListEntry? Entry, string? ErrorMessage)
    {
        public static WingetQueryOutcome Found(JavaWingetListEntry entry) => new(entry, null);
        public static WingetQueryOutcome NotFound() => new(null, null);
        public static WingetQueryOutcome Failed(string errorMessage) => new(null, errorMessage);
    }
}
