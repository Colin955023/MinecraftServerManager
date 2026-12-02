using System.Collections.Concurrent;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Logging;

namespace MinecraftServerManager.Infrastructure.Servers;

/// <summary>掃描伺服器根目錄並以有限平行度註冊尚未登錄的伺服器</summary>
internal sealed class ServerScanWorkflow
{
    private const int MaxConcurrentInspections = 4;
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ServerScanWorkflow));

    private readonly string _serversRoot;
    private readonly ServerRegistryStore _registry;
    private readonly IServerInspector _inspector;

    public ServerScanWorkflow(string serversRoot, ServerRegistryStore registry, IServerInspector inspector)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serversRoot);
        ArgumentNullException.ThrowIfNull(registry);
        ArgumentNullException.ThrowIfNull(inspector);

        _serversRoot = serversRoot;
        _registry = registry;
        _inspector = inspector;
    }

    public async Task<ServerScanReport> ScanAndRegisterAsync(CancellationToken cancellationToken = default)
    {
        cancellationToken.ThrowIfCancellationRequested();

        int alreadyManaged = 0;
        int newlyAdded = 0;
        int skipped = 0;

        var snapshot = await Task.Run(_registry.Snapshot, cancellationToken).ConfigureAwait(false);

        var registeredPaths = snapshot.Values
            .Select(static p => p.Path)
            .Where(static p => !string.IsNullOrWhiteSpace(p))
            .Select(static p => Path.TrimEndingDirectorySeparator(Path.GetFullPath(p)))
            .ToHashSet(StringComparer.OrdinalIgnoreCase);

        var candidates = new List<(string Directory, string FolderName)>();
        foreach (string directory in SafeFileSystem.EnumerateDirectories(_serversRoot))
        {
            cancellationToken.ThrowIfCancellationRequested();
            string folderName = Path.GetFileName(directory);

            // 略過暫存、墓碑與隱藏目錄
            if (folderName.StartsWith('.'))
            {
                continue;
            }

            string fullPath = Path.TrimEndingDirectorySeparator(Path.GetFullPath(directory));
            if (registeredPaths.Contains(fullPath) || snapshot.ContainsKey(folderName))
            {
                alreadyManaged++;
                continue;
            }

            candidates.Add((directory, folderName));
        }

        var discovered = new ConcurrentBag<(string Name, ServerConfig Config)>();
        await Parallel.ForEachAsync(
            candidates,
            new ParallelOptions { MaxDegreeOfParallelism = MaxConcurrentInspections, CancellationToken = cancellationToken },
            async (candidate, ct) =>
            {
                (string directory, string folderName) = candidate;
                ServerInspection inspection;
                try
                {
                    inspection = await _inspector.InspectAsync(directory, cancellationToken: ct).ConfigureAwait(false);
                }
                catch (Exception exception) when (exception is not OperationCanceledException)
                {
                    Logger.Warning(exception, "偵測目錄「{Path}」失敗，已跳過", directory);
                    Interlocked.Increment(ref skipped);
                    return;
                }

                if (!inspection.IsCandidate)
                {
                    Interlocked.Increment(ref skipped);
                    return;
                }

                if (!ServerName.TryParse(folderName, out var serverName))
                {
                    Logger.Warning("目錄名稱「{Name}」不符伺服器命名規則，已跳過", folderName);
                    Interlocked.Increment(ref skipped);
                    return;
                }

                if (inspection.MinecraftVersion is null)
                {
                    Logger.Warning("目錄「{Name}」無法辨識 Minecraft 版本，已跳過", folderName);
                    Interlocked.Increment(ref skipped);
                    return;
                }

                var loaderKind = inspection.LoaderType is LoaderKind.Unknown ? LoaderKind.Vanilla : inspection.LoaderType;
                var config = ServerSetupHelpers.CreateConfigFromInspection(serverName, loaderKind, inspection, directory);
                discovered.Add((folderName, config));
                Logger.Information("偵測並預備註冊新伺服器「{Name}」：MC {MC} / {Loader}", folderName, config.MinecraftVersion.Value, loaderKind);
            }).ConfigureAwait(false);

        if (!discovered.IsEmpty)
        {
            var ordered = discovered.OrderBy(static item => item.Name, StringComparer.OrdinalIgnoreCase).ToList();
            // 掃描期間可能有同名伺服器被建立或匯入，不覆寫既有條目
            newlyAdded = _registry.Update(registry =>
            {
                int added = 0;
                foreach (var (folderName, config) in ordered)
                {
                    if (registry.TryAdd(folderName, ServerConfigPayload.FromDomain(config)))
                    {
                        added++;
                    }
                }

                return added;
            });
            alreadyManaged += ordered.Count - newlyAdded;
        }

        Logger.Information("伺服器偵測完成：已管理 {Managed}，新增 {Added}，跳過 {Skipped}", alreadyManaged, newlyAdded, skipped);
        return new ServerScanReport(alreadyManaged, newlyAdded, skipped);
    }
}
