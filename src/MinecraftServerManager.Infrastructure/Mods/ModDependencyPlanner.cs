using System.Collections.Frozen;
using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;
using MinecraftServerManager.Infrastructure.Logging;

namespace MinecraftServerManager.Infrastructure.Mods;

/// <summary>模組相容性評估與必要相依遞迴解析</summary>
public sealed class ModDependencyPlanner : IModDependencyPlanner
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ModDependencyPlanner));

    /// <summary>Paper 伺服器向下相容之外掛平台識別字（Paper 本身由 LoaderCompatibility 處理）</summary>
    private static readonly FrozenSet<string> PaperCompatiblePluginLoaders =
        FrozenSet.ToFrozenSet(["spigot", "bukkit"], StringComparer.OrdinalIgnoreCase);

    /// <summary>常見核心相依庫的 Modrinth Project ID 與別名對映</summary>
    private static readonly FrozenDictionary<string, string> KnownModProjectAliases = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
    {
        ["P7dR8mAc"] = "fabric-api",
        ["qvIfYCYJ"] = "qsl",
        ["9s6osm5g"] = "cloth-config",
        ["lhGA9TYQ"] = "architectury-api",
        ["FvdACJGu"] = "forge-config-api-port",
        ["gu7yAYhd"] = "kotlin-for-forge",
        ["Ha28R6CL"] = "fabric-language-kotlin",
        ["mOgUt4GM"] = "modmenu",
        ["AANobbMI"] = "sodium",
        ["YL57xq9U"] = "iris",
        ["gvQqBUqZ"] = "lithium",
        ["Orvt0mRa"] = "indium",
        ["8BmcYKbN"] = "geckolib"
    }.ToFrozenDictionary(StringComparer.OrdinalIgnoreCase);

    private readonly IModrinthClient _modrinthClient;

    public ModDependencyPlanner(IModrinthClient modrinthClient)
    {
        ArgumentNullException.ThrowIfNull(modrinthClient);
        _modrinthClient = modrinthClient;
    }

    public IReadOnlyList<string> EvaluateEnvironment(
        OnlineModVersion targetVersion,
        string serverMinecraftVersion,
        LoaderKind serverLoader,
        string? serverSide = null)
    {
        ArgumentNullException.ThrowIfNull(targetVersion);

        var environmentErrors = new List<string>();
        string serverLoaderId = LoaderKinds.ToModrinthId(serverLoader);
        string normalizedServerMcVer = MinecraftVersion.TryParse(serverMinecraftVersion, out var parsedServerMc)
            ? parsedServerMc.Value
            : string.Empty;

        if (!string.IsNullOrWhiteSpace(serverSide) && string.Equals(serverSide.Trim(), "unsupported", StringComparison.OrdinalIgnoreCase))
        {
            environmentErrors.Add("此模組僅支援用戶端，不相容伺服器環境 (server_side: unsupported)");
        }

        if (!IsLoaderMatchingEnvironment(serverLoader, targetVersion.Loaders, normalizedServerMcVer))
        {
            environmentErrors.Add($"此版本不支援目前的伺服器載入器 {serverLoaderId}（僅支援: {string.Join(", ", targetVersion.Loaders)}）");
        }

        if (!IsMcVersionMatchingEnvironment(normalizedServerMcVer, targetVersion.GameVersions))
        {
            environmentErrors.Add($"此版本不支援目前的 Minecraft 版本 {serverMinecraftVersion}");
        }

        return environmentErrors;
    }

    public InstalledModSnapshot CreateInstalledSnapshot(IReadOnlyList<LocalModInfo> installedMods)
    {
        ArgumentNullException.ThrowIfNull(installedMods);
        return new InfrastructureInstalledModSnapshot(InstalledModIndex.Create(installedMods));
    }

    public OnlineModCompatibilityReport EvaluateCompatibility(
        OnlineModVersion targetVersion,
        string serverMinecraftVersion,
        LoaderKind serverLoader,
        InstalledModSnapshot installedSnapshot,
        string? serverSide = null)
    {
        ArgumentNullException.ThrowIfNull(targetVersion);

        var hardErrors = new List<string>();
        IReadOnlyList<string> environmentErrors = EvaluateEnvironment(targetVersion, serverMinecraftVersion, serverLoader, serverSide);
        var missingRequired = new List<string>();
        var incompatible = new List<string>();

        InstalledModIndex installedIndex = GetInstalledIndex(installedSnapshot);

        // 4. 相依性檢查
        if (targetVersion.Dependencies is not null)
        {
            foreach (var dep in targetVersion.Dependencies)
            {
                string depName = dep.ProjectId ?? dep.VersionId ?? dep.FileName ?? "未知相依項";
                string? idToMatch = dep.ProjectId ?? dep.VersionId;
                bool isInstalled = installedIndex.Contains(idToMatch, dep.FileName);

                switch (dep.DependencyType)
                {
                    case ModDependencyType.Required:
                        if (!isInstalled)
                        {
                            missingRequired.Add(depName);
                        }
                        break;

                    case ModDependencyType.Incompatible:
                        if (isInstalled)
                        {
                            incompatible.Add(depName);
                            hardErrors.Add($"與目前已安裝之模組衝突：{depName}");
                        }
                        break;

                }
            }
        }

        hardErrors.InsertRange(0, environmentErrors);

        if (missingRequired.Count > 0)
        {
            hardErrors.Add($"缺少必要相依模組：{string.Join(", ", missingRequired)}");
        }

        return new OnlineModCompatibilityReport(hardErrors, missingRequired, incompatible, environmentErrors);
    }

    public async Task<IReadOnlyList<ModDependencyPlanItem>> ResolveDependenciesRecursivelyAsync(
        IReadOnlyList<OnlineModDependency> initialDependencies,
        string serverMinecraftVersion,
        LoaderKind serverLoader,
        InstalledModSnapshot installedSnapshot,
        string? rootProjectId = null,
        int maxDepth = 5,
        int maxItems = 20,
        bool upgradeInstalled = true,
        CancellationToken cancellationToken = default)
    {
        if (initialDependencies is null || initialDependencies.Count == 0 || maxDepth <= 0 || maxItems <= 0)
        {
            return [];
        }

        // 停用的模組不載入，不能滿足相依
        InstalledModIndex installedIndex = GetInstalledIndex(installedSnapshot);
        var visited = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        if (!string.IsNullOrWhiteSpace(rootProjectId))
        {
            visited.Add(ModHelpers.NormalizeIdentifier(rootProjectId));
        }

        var resolvedPlans = new List<ModDependencyPlanItem>();
        var level = new List<OnlineModDependency>();
        foreach (var dep in initialDependencies)
        {
            if (dep.DependencyType == ModDependencyType.Required)
            {
                level.Add(dep);
            }
        }

        // 逐層 BFS：同層先依佇列順序去重，再以有限並行查詢，最後依原順序套用結果，維持確定性
        for (int depth = 1; depth <= maxDepth && level.Count > 0 && resolvedPlans.Count < maxItems; depth++)
        {
            cancellationToken.ThrowIfCancellationRequested();
            var pending = new List<PendingDependency>();
            foreach (var dep in level)
            {
                string? targetKey = dep.ProjectId ?? dep.VersionId;
                if (string.IsNullOrWhiteSpace(targetKey))
                {
                    continue;
                }

                string normalizedKey = ModHelpers.NormalizeIdentifier(targetKey);
                if (!visited.Add(normalizedKey))
                {
                    continue;
                }

                var localMod = installedIndex.TryFind(targetKey, dep.FileName);
                if (!upgradeInstalled && localMod is not null)
                {
                    // 已安裝即視為滿足，不查詢也不升級（僅補齊缺少的必要相依）
                    continue;
                }

                if (KnownModProjectAliases.TryGetValue(targetKey, out string? alias))
                {
                    visited.Add(ModHelpers.NormalizeIdentifier(alias));
                }

                pending.Add(new PendingDependency(dep, targetKey, normalizedKey, localMod));
            }

            var matched = new OnlineModVersion?[pending.Count];
            await Parallel.ForAsync(
                0,
                pending.Count,
                new ParallelOptions { MaxDegreeOfParallelism = MaxParallelDependencyQueries, CancellationToken = cancellationToken },
                async (i, ct) => matched[i] = await TryResolveDependencyVersionAsync(pending[i], serverMinecraftVersion, serverLoader, ct).ConfigureAwait(false)).ConfigureAwait(false);

            var nextLevel = new List<OnlineModDependency>();
            var resolvedVersionIds = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            for (int i = 0; i < pending.Count && resolvedPlans.Count < maxItems; i++)
            {
                var item = pending[i];
                // 依序處理時，前一項解析出的版本 ID 可能正是本項，比照逐筆處理略過
                if (matched[i] is not { } matchedVersion || resolvedVersionIds.Contains(item.NormalizedKey))
                {
                    continue;
                }

                if (!string.IsNullOrWhiteSpace(matchedVersion.VersionId))
                {
                    string normalizedVersionId = ModHelpers.NormalizeIdentifier(matchedVersion.VersionId);
                    visited.Add(normalizedVersionId);
                    resolvedVersionIds.Add(normalizedVersionId);
                }

                var localMod = item.LocalMod;
                if (localMod is not null)
                {
                    // 雜湊相同或本機版本不舊於候選版時不降級，但仍展開其子相依
                    if (!ModHelpers.HashMatches(matchedVersion.PrimaryFile, localMod.CurrentHash)
                        && FlexVersion.Compare(matchedVersion.VersionNumber, localMod.Version) > 0)
                    {
                        resolvedPlans.Add(new ModDependencyPlanItem(
                        matchedVersion,
                        ModInstallAction.Update,
                        localMod,
                        $"升級相依模組 ({localMod.Version} ➔ {matchedVersion.VersionNumber})"));
                    }
                }
                else
                {
                    resolvedPlans.Add(new ModDependencyPlanItem(
                        matchedVersion,
                        ModInstallAction.Install,
                        null,
                        "全新安裝相依模組"));
                }

                if (depth < maxDepth && matchedVersion.Dependencies is not null)
                {
                    foreach (var childDep in matchedVersion.Dependencies)
                    {
                        if (childDep.DependencyType == ModDependencyType.Required
                            && (childDep.ProjectId ?? childDep.VersionId) is { } childKey
                            && !string.IsNullOrWhiteSpace(childKey)
                            && !visited.Contains(ModHelpers.NormalizeIdentifier(childKey)))
                        {
                            nextLevel.Add(childDep);
                        }
                    }
                }
            }

            level = nextLevel;
        }

        return resolvedPlans;
    }

    private const int MaxParallelDependencyQueries = 4;

    private static InstalledModIndex GetInstalledIndex(InstalledModSnapshot installedSnapshot)
    {
        ArgumentNullException.ThrowIfNull(installedSnapshot);
        return installedSnapshot is InfrastructureInstalledModSnapshot snapshot
            ? snapshot.Index
            : throw new ArgumentException("已安裝模組快照必須由此相依規劃器建立", nameof(installedSnapshot));
    }

    private sealed class InfrastructureInstalledModSnapshot(InstalledModIndex index) : InstalledModSnapshot
    {
        public InstalledModIndex Index { get; } = index;
    }

    private sealed record PendingDependency(OnlineModDependency Dependency, string TargetKey, string NormalizedKey, LocalModInfo? LocalMod);

    /// <summary>查詢相依的相容版本；無相容版本或查詢失敗時記錄並回傳 null</summary>
    private async Task<OnlineModVersion?> TryResolveDependencyVersionAsync(
        PendingDependency item,
        string serverMinecraftVersion,
        LoaderKind serverLoader,
        CancellationToken cancellationToken)
    {
        var currentDep = item.Dependency;
        string targetKey = item.TargetKey;
        try
        {
            IReadOnlyList<OnlineModVersion> versions;
            if (currentDep.ProjectId is null && !string.IsNullOrWhiteSpace(currentDep.VersionId))
            {
                // 僅指定版本 ID 的相依直接查詢該版本
                var pinned = await _modrinthClient.GetVersionAsync(currentDep.VersionId, cancellationToken).ConfigureAwait(false);
                versions = pinned is null ? [] : [pinned];
            }
            else
            {
                versions = await _modrinthClient.GetProjectVersionsAsync(
                    targetKey,
                    loader: serverLoader,
                    minecraftVersion: serverMinecraftVersion,
                    cancellationToken: cancellationToken).ConfigureAwait(false);
            }

            LoaderKind? fallbackLoader = currentDep.ProjectId is null ? null : LoaderCompatibility.GetFallbackLoader(serverLoader, serverMinecraftVersion);
            if (versions.Count == 0 && fallbackLoader is { } fallback)
            {
                // Quilt 可載入 Fabric 模組；NeoForge 1.20.1 可載入 Forge 模組
                versions = await _modrinthClient.GetProjectVersionsAsync(
                    targetKey,
                    loader: fallback,
                    minecraftVersion: serverMinecraftVersion,
                    cancellationToken: cancellationToken).ConfigureAwait(false);
            }

            if (versions.Count == 0)
            {
                Logger.Warning("相依模組「{Name}」在 MC {MC} / {Loader} 下無相容版本", targetKey, serverMinecraftVersion, LoaderKinds.ToModrinthId(serverLoader));
                return null;
            }

            var matchedVersion = SelectBestCompatibleVersion(versions, serverMinecraftVersion, serverLoader);
            if (matchedVersion is null)
            {
                Logger.Warning("相依模組「{Name}」找不到具備有效 JAR 檔案的相容版本", targetKey);
            }

            return matchedVersion;
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "查詢相依模組「{Name}」失敗", targetKey);
            return null;
        }
    }

    private sealed class InstalledModIndex
    {
        private readonly Dictionary<string, LocalModInfo> _index = new(StringComparer.OrdinalIgnoreCase);

        public static InstalledModIndex Create(IReadOnlyList<LocalModInfo>? installedMods)
        {
            var result = new InstalledModIndex();
            if (installedMods is null)
            {
                return result;
            }

            foreach (var mod in installedMods)
            {
                if (mod.Status != ModStatus.Enabled)
                {
                    continue;
                }

                void Register(string? raw)
                {
                    if (string.IsNullOrWhiteSpace(raw))
                    {
                        return;
                    }

                    string norm = ModHelpers.NormalizeIdentifier(raw);
                    if (norm.Length > 0)
                    {
                        result._index.TryAdd(norm, mod);
                    }
                }

                Register(mod.Id);
                if (!string.IsNullOrWhiteSpace(mod.Id) && KnownModProjectAliases.TryGetValue(mod.Id, out string? a1))
                {
                    Register(a1);
                }

                Register(mod.Name);
                Register(mod.PlatformId);
                Register(mod.PlatformSlug);
                if (!string.IsNullOrWhiteSpace(mod.FileName))
                {
                    Register(ModHelpers.ModFilenameStem(mod.FileName));
                }
            }

            return result;
        }

        public bool Contains(string? idToMatch, string? fileName) => TryFind(idToMatch, fileName) is not null;

        public LocalModInfo? TryFind(string? idToMatch, string? fileName)
        {
            if (!string.IsNullOrWhiteSpace(idToMatch))
            {
                string normId = ModHelpers.NormalizeIdentifier(idToMatch);
                if (_index.TryGetValue(normId, out var mod))
                {
                    return mod;
                }

                if (KnownModProjectAliases.TryGetValue(idToMatch, out string? alias))
                {
                    string normAlias = ModHelpers.NormalizeIdentifier(alias);
                    if (_index.TryGetValue(normAlias, out var aliasMod))
                    {
                        return aliasMod;
                    }
                }
            }

            if (!string.IsNullOrWhiteSpace(fileName))
            {
                string normStem = ModHelpers.NormalizeIdentifier(ModHelpers.ModFilenameStem(fileName));
                if (_index.TryGetValue(normStem, out var fileMod))
                {
                    return fileMod;
                }
            }

            return null;
        }
    }

    private static bool IsMinecraftVersionCompatible(string serverMcVer, IReadOnlyList<string> targetMcVersions)
    {
        if (targetMcVersions.Count == 0)
        {
            return true;
        }

        bool serverEndsWithDot0 = serverMcVer.EndsWith(".0", StringComparison.Ordinal);
        string serverTrimmedDot0 = serverEndsWithDot0 ? serverMcVer[..^2] : string.Empty;
        string serverWithDot0 = !serverEndsWithDot0 ? serverMcVer + ".0" : string.Empty;

        for (int i = 0; i < targetMcVersions.Count; i++)
        {
            string v = targetMcVersions[i];
            if (string.Equals(v, serverMcVer, StringComparison.OrdinalIgnoreCase))
            {
                return true;
            }

            if (serverEndsWithDot0 && string.Equals(v, serverTrimmedDot0, StringComparison.OrdinalIgnoreCase))
            {
                return true;
            }

            if (!serverEndsWithDot0 && string.Equals(v, serverWithDot0, StringComparison.OrdinalIgnoreCase))
            {
                return true;
            }
        }

        return false;
    }

    private static OnlineModVersion? SelectBestCompatibleVersion(
        IReadOnlyList<OnlineModVersion> versions,
        string serverMinecraftVersion,
        LoaderKind serverLoader)
    {
        if (versions.Count == 0)
        {
            return null;
        }

        string normMc = ModHelpers.NormalizeIdentifier(serverMinecraftVersion);
        // 迴圈外只解析一次；無法解析或未指定時不限制 Minecraft 版本
        string? parsedMc = !string.IsNullOrEmpty(normMc) && MinecraftVersion.TryParse(normMc, out var validMc) ? validMc.Value : null;

        OnlineModVersion? anyCompatible = null;

        for (int i = 0; i < versions.Count; i++)
        {
            var v = versions[i];
            if (v.PrimaryFile is null || string.IsNullOrWhiteSpace(v.PrimaryFile.Url))
            {
                continue;
            }

            if (IsVersionMatchingEnvironment(v, normMc, parsedMc, serverLoader))
            {
                if (string.Equals(v.VersionType, "release", StringComparison.OrdinalIgnoreCase))
                {
                    return v;
                }

                anyCompatible ??= v;
            }
        }

        // 無相容版本時回傳 null，不可安裝環境不符的版本
        return anyCompatible;
    }

    private static bool IsVersionMatchingEnvironment(OnlineModVersion v, string normMc, string? parsedMc, LoaderKind serverLoader) =>
        IsLoaderMatchingEnvironment(serverLoader, v.Loaders, normMc) &&
        IsMcVersionMatchingEnvironment(parsedMc, v.GameVersions);

    private static bool IsLoaderMatchingEnvironment(LoaderKind serverLoader, IReadOnlyList<string> targetLoaders, string normMc) =>
        serverLoader == LoaderKind.Vanilla ||
        targetLoaders.Count == 0 ||
        IsLoaderCompatible(serverLoader, targetLoaders, normMc);

    private static bool IsMcVersionMatchingEnvironment(string? parsedMc, IReadOnlyList<string> gameVersions) =>
        string.IsNullOrEmpty(parsedMc) ||
        gameVersions.Count == 0 ||
        IsMinecraftVersionCompatible(parsedMc, gameVersions);

    private static bool IsLoaderCompatible(LoaderKind serverLoader, IReadOnlyList<string> targetLoaders, string minecraftVersion)
    {
        if (LoaderCompatibility.IsCompatible(serverLoader, targetLoaders, minecraftVersion))
        {
            return true;
        }

        if (LoaderDescriptor.For(serverLoader).IsPluginEcosystem)
        {
            for (int i = 0; i < targetLoaders.Count; i++)
            {
                if (PaperCompatiblePluginLoaders.Contains(targetLoaders[i]))
                {
                    return true;
                }
            }
        }

        return false;
    }
}
