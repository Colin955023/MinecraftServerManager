using System.Collections.Concurrent;
using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>模組頁：雜湊比對、更新候選篩選與批次更新</summary>
public sealed partial class ModUpdateViewModel : ModQueueWorkflowViewModelBase
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ModUpdateViewModel));
    private static readonly string[] HashAlgorithms = [HashAlgorithmNames.Sha512, HashAlgorithmNames.Sha1];
    private readonly IDialogService _dialogs;
    private readonly IModDependencyPlanner _dependencyPlanner;
    private readonly IModrinthClient _modrinthClient;

    public ModUpdateViewModel(
        ModsContext context,
        IModDependencyPlanner dependencyPlanner,
        IModFileService modFileService,
        IDialogService dialogs,
        INotificationService notifications,
        IProgressService progress,
        IModManager modManager,
        IModrinthClient modrinthClient,
        IServerRuntimeHost runtimeHost)
        : base(context, modFileService, notifications, progress, modManager, runtimeHost)
    {
        ArgumentNullException.ThrowIfNull(dependencyPlanner);
        ArgumentNullException.ThrowIfNull(dialogs);
        ArgumentNullException.ThrowIfNull(modrinthClient);
        _dependencyPlanner = dependencyPlanner;
        _dialogs = dialogs;
        _modrinthClient = modrinthClient;
    }

    /// <summary>檢查指定本地模組之相容更新，經使用者確認後批次更新</summary>
    public async Task CheckModUpdatesAsync(IReadOnlyList<LocalModRowItem> targets, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(targets);
        string term = _context.ContentTerm;
        if (targets.Count == 0)
        {
            _notifications.Notify($"請先選取要檢查更新的{term}", NotificationType.Warning);
            return;
        }

        if (!_context.TryRequireServer(_notifications, out var server, "請先選擇伺服器以檢查更新"))
        {
            return;
        }

        Logger.Information("開始檢查已選取{Term}更新，共 {Count} 個（預設優先使用 Modrinth）", term, targets.Count);

        LoaderKind loaderKind = server.LoaderType;
        string mcVer = server.MinecraftVersion.Value;

        IOperationProgress progressDialog = _progress.ShowOperationProgress($"檢查{term}更新中", "正在大量比對檔案雜湊...");
        List<ModUpdateCandidateItem> sortedCandidates = [];
        List<string> blocked = [];
        string? failure = null;
        try
        {
            IReadOnlyList<LocalModInfo> installedMods = await _modManager.GetModsAsync(server.Path, loader: loaderKind, cancellationToken: cancellationToken);
            FillMissingHashes(targets, installedMods);
            progressDialog.UpdateProgress(0, targets.Count, $"正在向 Modrinth 批次查詢 {targets.Count} 個{term}雜湊資訊...");
            // 本機掃描不含專案識別碼，先以雜湊反查，才能判定相依是否已安裝
            List<(string Hash, string Algorithm)> hashedFiles =
            [
                .. installedMods.Select(static m => (m.CurrentHash, m.HashAlgorithm)),
                .. targets.Select(static m => (m.CurrentHash, m.HashAlgorithm)),
            ];
            var (projectMapByHash, lookupComplete) = await LookupProjectIdsByHashAsync(_modrinthClient, hashedFiles, cancellationToken);
            if (!lookupComplete)
            {
                _notifications.Notify($"部分{term}查詢失敗，結果可能不完整", NotificationType.Warning);
            }

            installedMods = installedMods.Select(m =>
                string.IsNullOrWhiteSpace(m.PlatformId) && !string.IsNullOrWhiteSpace(m.CurrentHash) && projectMapByHash.TryGetValue(m.CurrentHash, out string? projectId)
                    ? m.WithPlatformId(projectId)
                    : m).ToList();
            InstalledModSnapshot installedSnapshot = _dependencyPlanner.CreateInstalledSnapshot(installedMods);

            var proposals = new ConcurrentBag<UpdateProposal>();
            progressDialog.UpdateProgress(0, targets.Count, "正在平行查詢相容版本清單...");

            IModrinthClient modrinthClient = _modrinthClient;
            await ModBatchOperations.RunWithProgressAsync(targets, 4, progressDialog, "檢查", static mod => mod.Name, async (mod, token) =>
            {
                try
                {
                    var versions = await FindProjectVersionsAsync(modrinthClient, mod, projectMapByHash, loaderKind, mcVer, token).ConfigureAwait(false);
                    if (BuildProposal(mod, versions, mcVer, loaderKind, installedSnapshot) is { } proposal)
                    {
                        proposals.Add(proposal);
                    }
                }
                catch (Exception ex) when (ex is not OperationCanceledException)
                {
                    Logger.Warning(ex, "檢查{Term}「{Name}」更新失敗", term, mod.Name);
                }
            }, cancellationToken);

            var ordered = proposals.OrderBy(static p => p.Candidate.ModName, StringComparer.Ordinal).ToList();
            sortedCandidates = await ResolveProposalsAsync(ordered, mcVer, loaderKind, term, installedSnapshot, blocked, progressDialog, cancellationToken);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            // 雜湊批次查詢等網路失敗須告知使用者，不可落入全域未處理例外
            Logger.Error(ex, "檢查{Term}更新失敗", term);
            failure = ex.Message;
        }
        finally
        {
            progressDialog.Dispose();
        }

        if (failure is not null)
        {
            await _dialogs.ShowErrorAsync($"檢查{term}更新失敗：\n{failure}", "檢查更新失敗");
            return;
        }

        if (blocked.Count > 0)
        {
            _notifications.Notify($"以下{term}因相容性或相依性問題無法更新：\n{string.Join('\n', blocked.Select(static b => $"．{b}"))}", NotificationType.Warning);
        }

        if (sortedCandidates.Count == 0)
        {
            if (blocked.Count == 0)
            {
                _notifications.Notify($"檢查完成，選取的 {targets.Count} 個{term}皆為相容最新版本", NotificationType.Info);
            }

            return;
        }

        using var selectionVm = new ModUpdateSelectionViewModel(sortedCandidates, term);
        if (await _dialogs.ShowModUpdatesAsync(selectionVm) is not { Count: > 0 } toUpdate || !EnsureServerStopped(server, "更新"))
        {
            return;
        }

        var allowed = ModBatchOperations.ExcludeUnofficialSources(_notifications, _modFileService, toUpdate, static u => u.ModName, static u => u.DownloadUrl, $"{term}更新");
        if (allowed.Count == 0)
        {
            return;
        }

        var (succeeded, failures) = await ExecuteStagedDownloadsAsync(
            server.Path,
            loaderKind,
            allowed,
            static item => new ModDownloadTask
            {
                DisplayName = item.ModName,
                DownloadUrl = item.DownloadUrl,
                FileName = item.FileName,
                ExpectedHash = item.ExpectedHash,
                HashAlgorithm = item.HashAlgorithm,
                OldFileName = item.LocalMod?.FileName,
                PreserveDisabledState = item.LocalMod is { IsEnabled: false }
            },
            $"正在更新{term}",
            "更新",
            Logger,
            cancellationToken);

        await _context.NotifyModsChangedAsync();
        ModBatchOperations.NotifySummary(_notifications, "更新", succeeded.Count, failures, term);
    }

    /// <summary>階段 1：以批次雜湊請求反查官方 ProjectId；任一批次失敗時 Complete 為 false</summary>
    private static async Task<(Dictionary<string, string> Map, bool Complete)> LookupProjectIdsByHashAsync(
        IModrinthClient client,
        IReadOnlyList<(string Hash, string Algorithm)> files,
        CancellationToken cancellationToken = default)
    {
        var projectMapByHash = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        bool complete = true;
        foreach (string algorithm in HashAlgorithms)
        {
            var hashes = files
                .Where(f => !string.IsNullOrWhiteSpace(f.Hash) && string.Equals(f.Algorithm, algorithm, StringComparison.OrdinalIgnoreCase))
                .Select(static f => f.Hash)
                .Distinct(StringComparer.OrdinalIgnoreCase)
                .ToList();
            if (hashes.Count == 0)
            {
                continue;
            }

            try
            {
                var lookup = await client.LookupVersionsByHashesAsync(hashes, algorithm, cancellationToken);
                complete &= lookup.IsComplete;
                foreach (var (hash, result) in lookup.Results)
                {
                    if (!string.IsNullOrWhiteSpace(result?.ProjectId))
                    {
                        projectMapByHash[hash] = result.ProjectId;
                    }
                }
            }
            catch (Exception ex) when (ex is not OperationCanceledException)
            {
                Logger.Warning(ex, "批次查詢 {Algorithm} 雜湊失敗", algorithm);
                complete = false;
            }
        }

        return (projectMapByHash, complete);
    }

    /// <summary>清單列延後計算雜湊時，以完整掃描結果依檔名補齊</summary>
    private static void FillMissingHashes(IReadOnlyList<LocalModRowItem> targets, IReadOnlyList<LocalModInfo> installedMods)
    {
        Dictionary<string, LocalModInfo>? byFileName = null;
        foreach (var row in targets)
        {
            if (!string.IsNullOrWhiteSpace(row.CurrentHash))
            {
                continue;
            }

            byFileName ??= installedMods
                .Where(static m => !string.IsNullOrWhiteSpace(m.CurrentHash))
                .DistinctBy(static m => m.FileName, StringComparer.OrdinalIgnoreCase)
                .ToDictionary(static m => m.FileName, StringComparer.OrdinalIgnoreCase);
            if (byFileName.TryGetValue(row.FileName, out var scanned))
            {
                row.CurrentHash = scanned.CurrentHash;
                row.HashAlgorithm = scanned.HashAlgorithm;
            }
        }
    }

    /// <summary>依雜湊、模組 Id、名稱搜尋的順序取得相容版本清單</summary>
    private static async Task<IReadOnlyList<OnlineModVersion>> FindProjectVersionsAsync(
        IModrinthClient client,
        LocalModRowItem mod,
        Dictionary<string, string> projectMapByHash,
        LoaderKind loader,
        string mcVer,
        CancellationToken token)
    {
        IReadOnlyList<OnlineModVersion> versions = [];
        if (!string.IsNullOrWhiteSpace(mod.CurrentHash) && projectMapByHash.TryGetValue(mod.CurrentHash, out string? projectId))
        {
            versions = await client.GetProjectVersionsAsync(projectId, loader: loader, minecraftVersion: mcVer, cancellationToken: token).ConfigureAwait(false);
        }

        if (versions.Count == 0 && !string.IsNullOrWhiteSpace(mod.Id))
        {
            versions = await client.GetProjectVersionsAsync(mod.Id, loader: loader, minecraftVersion: mcVer, cancellationToken: token).ConfigureAwait(false);
        }

        if (versions.Count == 0 && !string.IsNullOrWhiteSpace(mod.Name))
        {
            var search = await client.SearchModsAsync(mod.Name, loader: loader, minecraftVersion: mcVer, cancellationToken: token).ConfigureAwait(false);
            var matched = search.FirstOrDefault(p => string.Equals(p.Name, mod.Name, StringComparison.OrdinalIgnoreCase) || string.Equals(p.Slug, mod.Id, StringComparison.OrdinalIgnoreCase));
            if (matched is not null)
            {
                versions = await client.GetProjectVersionsAsync(matched.ProjectId, loader: loader, minecraftVersion: mcVer, cancellationToken: token).ConfigureAwait(false);
            }
        }

        return versions;
    }

    /// <summary>選出相容且較新的版本建立更新候選；無可用更新回傳 null</summary>
    private UpdateProposal? BuildProposal(
        LocalModRowItem mod,
        IReadOnlyList<OnlineModVersion> versions,
        string mcVer,
        LoaderKind loader,
        InstalledModSnapshot installedSnapshot)
    {
        OnlineModVersion? compatibleLatest = null;
        foreach (var ver in versions)
        {
            if (string.IsNullOrWhiteSpace(ver.VersionNumber) || string.IsNullOrWhiteSpace(ver.PrimaryFile?.Url))
            {
                continue;
            }

            // 只排除環境不相容版本；缺少相依與衝突交由後續解析
            if (_dependencyPlanner.EvaluateEnvironment(ver, mcVer, loader).Count == 0 &&
                (compatibleLatest is null || FlexVersion.Compare(ver.VersionNumber, compatibleLatest.VersionNumber) > 0))
            {
                compatibleLatest = ver;
            }
        }

        if (compatibleLatest?.PrimaryFile is not { } primaryFile)
        {
            return null;
        }

        // 雜湊相符代表已是同一檔案；僅在版本較新且雜湊不同時判定有更新，杜絕降級與虛假更新
        if (ModHelpers.HashMatches(primaryFile, mod.CurrentHash) || FlexVersion.Compare(compatibleLatest.VersionNumber, mod.Version) <= 0)
        {
            return null;
        }

        OnlineModCompatibilityReport latestReport = _dependencyPlanner.EvaluateCompatibility(compatibleLatest, mcVer, loader, installedSnapshot);

        string? expectedHash = ModHelpers.ResolveHash(primaryFile, out string resolvedAlgo);
        var candidate = new ModUpdateCandidateItem
        {
            ModName = mod.Name,
            CurrentVersion = mod.Version,
            NewVersion = compatibleLatest.VersionNumber,
            FileName = !string.IsNullOrWhiteSpace(primaryFile.FileName) ? primaryFile.FileName : $"{mod.Name}-{compatibleLatest.VersionNumber}.jar",
            DownloadUrl = primaryFile.Url,
            ExpectedHash = expectedHash,
            HashAlgorithm = expectedHash is not null ? resolvedAlgo : null,
            LocalMod = mod,
        };
        return new UpdateProposal(candidate, compatibleLatest, latestReport);
    }

    /// <summary>標記衝突者為無法更新、補入缺少的必要相依；找不到相容相依則封鎖該候選</summary>
    private async Task<List<ModUpdateCandidateItem>> ResolveProposalsAsync(
        List<UpdateProposal> proposals,
        string mcVer,
        LoaderKind loader,
        string term,
        InstalledModSnapshot installedSnapshot,
        List<string> blocked,
        IOperationProgress progress,
        CancellationToken cancellationToken)
    {
        List<ModUpdateCandidateItem> accepted = [];
        Dictionary<string, (ModDependencyPlanItem Plan, List<string> RequiredBy)> dependencies = new(StringComparer.OrdinalIgnoreCase);

        for (int i = 0; i < proposals.Count; i++)
        {
            cancellationToken.ThrowIfCancellationRequested();
            var proposal = proposals[i];
            string name = proposal.Candidate.ModName;
            var report = proposal.Report;
            if (report.IncompatibleInstalled.Count > 0)
            {
                blocked.Add($"{name}：新版本與已安裝{term}衝突（{string.Join("、", report.IncompatibleInstalled)}）");
                continue;
            }

            if (report.MissingRequiredDependencies.Count > 0)
            {
                progress.UpdateProgress(i, proposals.Count, $"正在解析「{name}」新版本所需的相依{term}...");
                var plans = await _dependencyPlanner.ResolveDependenciesRecursivelyAsync(
                    proposal.Version.Dependencies,
                    mcVer,
                    loader,
                    installedSnapshot,
                    proposal.Version.ProjectId,
                    upgradeInstalled: false,
                    cancellationToken: cancellationToken);

                List<string> unresolved = [.. report.MissingRequiredDependencies.Where(missing => !plans.Any(plan => Covers(plan.TargetVersion, missing)))];
                if (unresolved.Count > 0)
                {
                    blocked.Add($"{name}：新版本需要的相依{term}找不到相容版本（{string.Join("、", unresolved)}）");
                    continue;
                }

                foreach (var plan in plans.Where(static p => p.Action == ModInstallAction.Install && p.TargetVersion.PrimaryFile is not null))
                {
                    string key = plan.TargetVersion.PrimaryFile!.FileName;
                    if (!dependencies.TryGetValue(key, out var entry))
                    {
                        entry = (plan, []);
                        dependencies[key] = entry;
                    }

                    entry.RequiredBy.Add(name);
                }
            }

            accepted.Add(proposal.Candidate);
        }

        if (dependencies.Count > 0)
        {
            accepted.AddRange(await BuildDependencyItemsAsync(dependencies.Values, cancellationToken));
        }

        return accepted;
    }

    private static bool Covers(OnlineModVersion version, string dependencyKey) =>
        string.Equals(version.ProjectId, dependencyKey, StringComparison.OrdinalIgnoreCase) ||
        string.Equals(version.VersionId, dependencyKey, StringComparison.OrdinalIgnoreCase) ||
        version.Files.Any(file => string.Equals(file.FileName, dependencyKey, StringComparison.OrdinalIgnoreCase));

    private async Task<List<ModUpdateCandidateItem>> BuildDependencyItemsAsync(
        IEnumerable<(ModDependencyPlanItem Plan, List<string> RequiredBy)> dependencies,
        CancellationToken cancellationToken)
    {
        List<(ModDependencyPlanItem Plan, List<string> RequiredBy)> list = [.. dependencies];
        IReadOnlyDictionary<string, string> titles = new Dictionary<string, string>();
        try
        {
            titles = await _modrinthClient.GetProjectTitlesAsync(
                list.Select(static d => d.Plan.TargetVersion.ProjectId).Where(static id => !string.IsNullOrWhiteSpace(id)).Distinct(StringComparer.OrdinalIgnoreCase).ToList(),
                cancellationToken);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "取得相依模組名稱失敗，改用檔名顯示");
        }

        List<ModUpdateCandidateItem> items = [];
        foreach (var (plan, requiredBy) in list)
        {
            var version = plan.TargetVersion;
            var file = version.PrimaryFile!;
            string title = titles.TryGetValue(version.ProjectId, out string? found) && !string.IsNullOrWhiteSpace(found)
                ? found
                : ModHelpers.ModFilenameStem(file.FileName);
            string? expectedHash = ModHelpers.ResolveHash(file, out string algorithm);
            items.Add(new ModUpdateCandidateItem
            {
                ModName = $"{title}（{string.Join("、", requiredBy.Distinct(StringComparer.Ordinal))} 需要）",
                CurrentVersion = "未安裝",
                NewVersion = version.VersionNumber,
                FileName = file.FileName,
                DownloadUrl = file.Url,
                ExpectedHash = expectedHash,
                HashAlgorithm = expectedHash is not null ? algorithm : null,
                LocalMod = null,
            });
        }

        return [.. items.OrderBy(static i => i.ModName, StringComparer.Ordinal)];
    }

    private sealed record UpdateProposal(ModUpdateCandidateItem Candidate, OnlineModVersion Version, OnlineModCompatibilityReport Report);
}
