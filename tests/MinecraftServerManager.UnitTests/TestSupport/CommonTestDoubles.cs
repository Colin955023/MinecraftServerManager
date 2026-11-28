using MinecraftServerManager.Core.Loaders;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;

namespace MinecraftServerManager.UnitTests.TestSupport;

/// <summary>可配置之共用 <see cref="IServerManager"/> 測試替身</summary>
internal sealed class StubServerManager : IServerManager
{
    private readonly IReadOnlyList<ServerConfig> _servers;

    public StubServerManager(IReadOnlyList<ServerConfig>? servers = null) => _servers = servers ?? [];

    public bool ImportCalled { get; private set; }
    public ImportTransferMode LastMode { get; private set; }
    public ServerImportResult? ResultToReturn { get; set; }
    public Exception? ThrowOnImport { get; set; }
    public MrpackInspectResult? InspectResultToReturn { get; set; }

    public Task<IReadOnlyList<ServerConfig>> GetAllServersAsync(CancellationToken cancellationToken = default) =>
        Task.FromResult(_servers);

    public Task<ServerConfig?> GetServerAsync(string name, CancellationToken cancellationToken = default) =>
        Task.FromResult(_servers.FirstOrDefault(s => string.Equals(s.Name.Value, name, StringComparison.OrdinalIgnoreCase)));

    public Task<ServerCreationResult> CreateServerAsync(ServerCreationPlan plan, IProgress<ServerCreationProgressReport>? progress = null, CancellationToken cancellationToken = default) =>
        throw new NotSupportedException();

    public Task<ServerOperationResult> DeleteServerAsync(string name, CancellationToken cancellationToken = default) =>
        throw new NotSupportedException();

    public Task<ServerOperationResult> UpdateServerAsync(ServerConfig config, CancellationToken cancellationToken = default) =>
        throw new NotSupportedException();

    public Task<ServerOperationResult> UpdateServerJavaPathAsync(string serverName, string? javaPath, CancellationToken cancellationToken = default) =>
        throw new NotSupportedException();

    public Task<MrpackInspectResult> InspectMrpackAsync(string mrpackPath, CancellationToken cancellationToken = default) =>
        Task.FromResult(InspectResultToReturn ?? new MrpackInspectResult(false, "測試未設定"));

    public Task<ServerImportResult> ImportMrpackAsync(
        string mrpackPath,
        string targetName,
        IReadOnlySet<string>? selectedOptionalPaths = null,
        IProgress<ServerImportProgressReport>? progress = null,
        CancellationToken cancellationToken = default) =>
        ImportServerAsync(mrpackPath, targetName, ImportTransferMode.Copy, progress, cancellationToken);

    public Task<ServerImportResult> ImportServerAsync(
        string sourceDirectory,
        string targetName,
        ImportTransferMode mode = ImportTransferMode.Copy,
        IProgress<ServerImportProgressReport>? progress = null,
        CancellationToken cancellationToken = default)
    {
        ImportCalled = true;
        LastMode = mode;

        if (ThrowOnImport is not null)
        {
            throw ThrowOnImport;
        }

        if (ResultToReturn is not null)
        {
            return Task.FromResult(ResultToReturn);
        }

        var config = new ServerConfig(
            ServerName.Parse(targetName),
            MinecraftVersion.Parse("1.20.4"),
            LoaderKind.Vanilla,
            "",
            2048,
            null,
            Path.Combine(Path.GetTempPath(), targetName));
        return Task.FromResult(ServerImportResult.Success(targetName, config));
    }

    public Task<ServerScanReport> ScanAndRegisterAsync(CancellationToken cancellationToken = default) =>
        throw new NotSupportedException();
}

/// <summary>可配置之共用 <see cref="IModManager"/> 測試替身</summary>
internal sealed class FakeModManager(IReadOnlyList<LocalModInfo>? mods = null) : IModManager
{
    private static readonly LocalModMutationResult Done = new(ModOperationStatus.Completed);
    private static readonly LocalModMutationResult Rejected = new(ModOperationStatus.Failed, Message: "測試失敗");
    private readonly IReadOnlyList<LocalModInfo> _mods = mods ?? [];

    public HashSet<string> FailingIds { get; } = new(StringComparer.OrdinalIgnoreCase);
    public HashSet<string> ThrowFiles { get; } = new(StringComparer.OrdinalIgnoreCase);
    public List<(string ModId, bool Enable)> StateChanges { get; } = [];
    public List<string> Imported { get; } = [];
    public List<string> Deleted { get; } = [];
    public List<string> InstalledFiles { get; } = [];
    public LoaderKind LastLoader { get; private set; }

    public Task<IReadOnlyList<LocalModInfo>> GetModsAsync(
        string serverDirectory,
        bool includeDisabled = true,
        LoaderKind loader = LoaderKind.Unknown,
        bool computeMissingHashes = true,
        CancellationToken cancellationToken = default)
    {
        LastLoader = loader;
        return Task.FromResult(_mods);
    }

    public Task<LocalModMutationResult> SetModStateAsync(
        string serverDirectory,
        string modId,
        bool enable,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default)
    {
        LastLoader = loader;
        lock (StateChanges)
        {
            StateChanges.Add((modId, enable));
        }

        return Task.FromResult(FailingIds.Contains(modId) ? Rejected : Done);
    }

    public Task<LocalModMutationResult> DeleteModsAsync(
        string serverDirectory,
        IReadOnlyList<string> modIds,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default)
    {
        LastLoader = loader;
        Deleted.AddRange(modIds);
        return Task.FromResult(modIds.Any(FailingIds.Contains) ? Rejected : Done);
    }

    public Task<LocalModMutationResult> ImportModAsync(
        string serverDirectory,
        string sourceFilePath,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default)
    {
        LastLoader = loader;
        Imported.Add(sourceFilePath);
        return Task.FromResult(FailingIds.Contains(sourceFilePath) ? Rejected : Done);
    }

    public Task<ModFileOperationResult> InstallOnlineModAsync(
        string serverDirectory,
        string downloadUrl,
        string fileName,
        string? expectedHash = null,
        string? hashAlgorithm = null,
        IProgress<int>? progress = null,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default)
    {
        LastLoader = loader;
        if (ThrowFiles.Contains(fileName))
        {
            return Task.FromException<ModFileOperationResult>(new IOException("模擬下載例外"));
        }

        if (FailingIds.Contains(fileName))
        {
            return Task.FromResult(new ModFileOperationResult(ModOperationStatus.Failed, Message: "雜湊不符"));
        }

        lock (InstalledFiles)
        {
            InstalledFiles.Add(fileName);
        }

        return Task.FromResult(new ModFileOperationResult(ModOperationStatus.Completed));
    }
}

/// <summary>可配置之共用 <see cref="IModFileService"/> 測試替身</summary>
internal sealed class StubModFileService(Func<string?, bool> isOfficialSource) : IModFileService
{
    public bool ThrowOnCleanup { get; set; }
    public List<string> DeletedOldFiles { get; } = [];

    public bool IsOfficialModrinthSource(string? url) => isOfficialSource(url);

    public Task CleanupStagingDirectoryAsync(string serverPath, LoaderKind loader = LoaderKind.Unknown, CancellationToken cancellationToken = default) =>
        ThrowOnCleanup ? Task.FromException(new IOException("清理失敗")) : Task.CompletedTask;

    public Task<string> EnsureModsDirectoryAsync(string serverPath, LoaderKind loader = LoaderKind.Unknown, CancellationToken cancellationToken = default) =>
        Task.FromResult(serverPath);

    public Task<string> ResolveModFilePathAsync(string serverPath, string fileName, LoaderKind loader = LoaderKind.Unknown, CancellationToken cancellationToken = default) =>
        Task.FromResult(Path.Combine(serverPath, fileName));

    public Task DeleteModFileVariantsAsync(string serverPath, string fileName, LoaderKind loader = LoaderKind.Unknown, CancellationToken cancellationToken = default)
    {
        lock (DeletedOldFiles)
        {
            DeletedOldFiles.Add(fileName);
        }

        return Task.CompletedTask;
    }
}

/// <summary>可配置之共用 <see cref="IServerBackupService"/> 測試替身</summary>
internal sealed class StubBackupService(IReadOnlyList<ServerBackupInfo>? backups = null) : IServerBackupService
{
    private readonly IReadOnlyList<ServerBackupInfo> _backups = backups ?? [];

    public Exception? CreateBackupException { get; set; }
    public bool RestoreResult { get; set; } = true;
    public bool RestoreCalled { get; private set; }
    public string? RestoredFileName { get; private set; }

    public Task<ServerBackupResult> CreateBackupAsync(
        string serverName,
        BackupMode mode,
        string? destinationPath = null,
        string? comment = null,
        IProgress<ServerBackupProgressReport>? progress = null,
        CancellationToken cancellationToken = default)
    {
        if (CreateBackupException is not null)
        {
            throw CreateBackupException;
        }

        throw new NotSupportedException();
    }

    public Task<IReadOnlyList<ServerBackupInfo>> ListBackupsAsync(
        string serverName,
        string? backupDirectory = null,
        CancellationToken cancellationToken = default) =>
        Task.FromResult(_backups);

    public Task<bool> RestoreBackupAsync(
        string serverName,
        string backupFileName,
        string? backupDirectory = null,
        IProgress<ServerBackupProgressReport>? progress = null,
        CancellationToken cancellationToken = default)
    {
        RestoreCalled = true;
        RestoredFileName = backupFileName;
        return Task.FromResult(RestoreResult);
    }

    public Task<bool> DeleteBackupAsync(string serverName, string backupFileName, string? backupDirectory = null, CancellationToken cancellationToken = default) =>
        Task.FromResult(true);

    public Task<ServerBackupSummary> GetBackupSummaryAsync(string serverName, string? backupDirectory, CancellationToken cancellationToken = default) =>
        Task.FromResult(_backups.Count > 0
            ? new ServerBackupSummary(ServerBackupSummaryStatus.HasBackups, _backups.Count)
            : new ServerBackupSummary(ServerBackupSummaryStatus.NoBackups));

    public Task<string?> ValidateBackupDestinationAsync(string destinationPath, CancellationToken cancellationToken = default) =>
        Task.FromResult<string?>(null);

    public Task<string> PrepareBackupFilePathAsync(string serverName, string destinationDirectory, CancellationToken cancellationToken = default) =>
        Task.FromResult(Path.Combine(destinationDirectory, $"backup-{serverName}.zip"));
}

/// <summary>可配置之共用 <see cref="ILoaderCatalogService"/> 測試替身</summary>
internal sealed class StubLoaderCatalog(string[] mcVersions, string[] loaderVersions) : ILoaderCatalogService
{
    public Task<IReadOnlyList<LoaderVersion>> GetMinecraftVersionsForLoaderAsync(LoaderKind loader, bool includeSnapshots = false, bool forceReload = false, CancellationToken cancellationToken = default) =>
        Task.FromResult<IReadOnlyList<LoaderVersion>>([.. mcVersions.Select(static v => new LoaderVersion(v))]);

    public Task<IReadOnlyList<LoaderVersion>> GetPaperMinecraftVersionsAsync(bool forceReload = false, CancellationToken cancellationToken = default) =>
        GetMinecraftVersionsForLoaderAsync(LoaderKind.Paper, false, forceReload, cancellationToken);

    public Task<IReadOnlyList<LoaderVersion>> GetLoaderVersionsAsync(LoaderKind loader, string minecraftVersion, CancellationToken cancellationToken = default) =>
        Task.FromResult<IReadOnlyList<LoaderVersion>>([.. loaderVersions.Select(static v => new LoaderVersion(v))]);

    public Task ForceReloadAllLoadersAsync(CancellationToken cancellationToken = default) => Task.CompletedTask;

    public Task WarmupLoadersAsync(CancellationToken cancellationToken = default) => Task.CompletedTask;
}
