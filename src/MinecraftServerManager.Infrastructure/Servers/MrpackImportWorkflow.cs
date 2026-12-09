using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Http;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Servers;

/// <summary>Modrinth 模組包（.mrpack）解析與伺服器匯入流程</summary>
internal sealed class MrpackImportWorkflow
{
    private const long MaxMrpackBytes = 2L * 1024 * 1024 * 1024;

    // 模組包檔案同時下載數
    private const int MaxParallelDownloads = 4;

    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(MrpackImportWorkflow));

    /// <summary>.mrpack 下載每一跳重新導向允許的主機白名單（另含 GitHub 構件主機）</summary>
    internal static readonly RedirectHostPolicy DownloadRedirectPolicy = RedirectHostPolicy.AllowHosts(
        "cdn.modrinth.com",
        "github.com",
        "raw.githubusercontent.com",
        "gitlab.com",
        "objects.githubusercontent.com",
        "release-assets.githubusercontent.com");

    private readonly string _serversRoot;
    private readonly ServerRegistryStore _registry;
    private readonly ILoaderInstallerService _loaderInstaller;
    private readonly IHttpPort _httpPort;
    private readonly Func<string?, string, CancellationToken, Task<ResolvedJavaRuntime?>> _resolveJavaExecutableAsync;

    public MrpackImportWorkflow(
        string serversRoot,
        ServerRegistryStore registry,
        ILoaderInstallerService loaderInstaller,
        IHttpPort httpPort,
        Func<string?, string, CancellationToken, Task<ResolvedJavaRuntime?>> resolveJavaExecutableAsync)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serversRoot);
        ArgumentNullException.ThrowIfNull(registry);
        ArgumentNullException.ThrowIfNull(loaderInstaller);
        ArgumentNullException.ThrowIfNull(httpPort);
        ArgumentNullException.ThrowIfNull(resolveJavaExecutableAsync);

        _serversRoot = serversRoot;
        _registry = registry;
        _loaderInstaller = loaderInstaller;
        _httpPort = httpPort;
        _resolveJavaExecutableAsync = resolveJavaExecutableAsync;
    }

    public static Task<MrpackInspectResult> InspectAsync(string mrpackPath, CancellationToken cancellationToken = default)
    {
        cancellationToken.ThrowIfCancellationRequested();
        return Task.Run(() => MrpackPackageReader.Inspect(mrpackPath), cancellationToken);
    }

    public async Task<ServerImportResult> ImportAsync(
        string mrpackPath,
        string targetName,
        IReadOnlySet<string>? selectedOptionalPaths = null,
        IProgress<ServerImportProgressReport>? progress = null,
        CancellationToken cancellationToken = default)
    {
        Logger.Information("開始從 .mrpack 匯入伺服器「{Name}」：{Source}", targetName, mrpackPath);

        if (!ServerName.TryParse(targetName, out var serverName))
        {
            return ServerImportResult.Failed(targetName, "無效的伺服器名稱");
        }

        if (_registry.Find(targetName) is not null)
        {
            return ServerImportResult.Failed(targetName, $"已存在同名的伺服器：{targetName}");
        }

        string targetDir = Path.Combine(_serversRoot, targetName);
        if (ServerSetupHelpers.ValidateEmptyTargetDirectory(targetDir, out bool targetExisted) is { } targetError)
        {
            return ServerImportResult.Failed(targetName, targetError);
        }

        // 複製到私有暫存檔後再解析與解壓縮，避免兩次開檔之間來源被替換
        string packCopy = AtomicFileWriter.CreateTempSiblingPath(Path.Combine(_serversRoot, $"{ServerDefaults.InternalPrefix}mrpack"));
        try
        {
            if (!SafeFileSystem.FileExists(mrpackPath))
            {
                return ServerImportResult.Failed(targetName, "找不到指定的 .mrpack 檔案");
            }

            FileSystemMetadata packMetadata = SafeFileSystem.GetFileMetadata(mrpackPath);
            if (packMetadata.Length > MaxMrpackBytes)
            {
                return ServerImportResult.Failed(targetName, $".mrpack 檔案大小超過安全上限（上限 {UnitFormatter.FormatBytes(MaxMrpackBytes)}）");
            }

            if (ServerSetupHelpers.CheckFreeSpace(_serversRoot, packMetadata.Length) is { } copySpaceError)
            {
                return ServerImportResult.Failed(targetName, copySpaceError);
            }

            await Task.Run(() => SafeFileSystem.CopyFile(mrpackPath, packCopy), cancellationToken).ConfigureAwait(false);
            return await ImportFromCopyAsync(packCopy, serverName, targetName, targetDir, targetExisted, selectedOptionalPaths, progress, cancellationToken).ConfigureAwait(false);
        }
        finally
        {
            SafeFileSystem.TryDeleteFile(packCopy);
        }
    }

    private async Task<ServerImportResult> ImportFromCopyAsync(
        string mrpackPath,
        ServerName serverName,
        string targetName,
        string targetDir,
        bool targetExisted,
        IReadOnlySet<string>? selectedOptionalPaths,
        IProgress<ServerImportProgressReport>? progress,
        CancellationToken cancellationToken)
    {
        progress?.Report(new ServerImportProgressReport(5, "正在解析 .mrpack 模組包索引..."));
        MrpackInspectResult inspect = await InspectAsync(mrpackPath, cancellationToken).ConfigureAwait(false);
        if (!inspect.Success || inspect.Manifest is null)
        {
            return ServerImportResult.Failed(targetName, inspect.Message);
        }

        MrpackManifest manifest = inspect.Manifest;
        List<MrpackFileEntry> filesToDownload =
        [
            .. manifest.Files.Where(f => !f.IsOptional || (selectedOptionalPaths is not null && selectedOptionalPaths.Contains(f.RelativePath))),
        ];

        long estimatedBytes = 500L * 1024 * 1024;
        foreach (var file in filesToDownload)
        {
            // 飽和加法：清單宣告的大小異常時不得溢位而繞過空間檢查
            long size = Math.Max(0, file.FileSize);
            estimatedBytes = size > long.MaxValue - estimatedBytes ? long.MaxValue : estimatedBytes + size;
        }

        if (ServerSetupHelpers.CheckFreeSpace(_serversRoot, estimatedBytes) is { } insufficientSpace)
        {
            return ServerImportResult.Failed(targetName, insufficientSpace);
        }

        using EphemeralStagingScope staging = new(_serversRoot, targetDir, targetExisted, "mrpack-staging");
        string stableStaging = staging.StableStaging;

        try
        {
            // 1. 建立初始 eula.txt 與 server.properties
            progress?.Report(new ServerImportProgressReport(10, "正在建立伺服器環境與初始設定..."));
            string motd = string.IsNullOrWhiteSpace(manifest.Name) ? $"A Minecraft Server ({targetName})" : manifest.Name;
            ServerSetupHelpers.InitializeDefaultConfigFiles(staging, motd);

            // 2. 安裝對應載入器核心
            progress?.Report(new ServerImportProgressReport(15, $"正在安裝 {manifest.LoaderType} {manifest.LoaderVersion}..."));
            ResolvedJavaRuntime? resolvedJava = await _resolveJavaExecutableAsync(null, manifest.MinecraftVersion.Value, cancellationToken).ConfigureAwait(false);
            if (resolvedJava is null)
            {
                return ServerImportResult.Failed(targetName, $"本機找不到符合 Minecraft {manifest.MinecraftVersion.Value} 官方要求的 Java，請先安裝所需的 Java 版本");
            }

            var loaderProgress = ServerSetupHelpers.CreateMonotonicLoaderProgress(
                progress,
                startPercent: 15,
                endPercent: 45,
                static (pct, msg) => new ServerImportProgressReport(pct, msg));

            await _loaderInstaller.InstallLoaderAsync(
                manifest.LoaderType,
                manifest.MinecraftVersion.Value,
                manifest.LoaderVersion,
                stableStaging,
                resolvedJava.ExecutablePath,
                loaderProgress,
                cancellationToken).ConfigureAwait(false);

            string? launchTarget = ServerLaunchTargetResolver.ResolveLaunchTarget(stableStaging, manifest.LoaderType);
            if (string.IsNullOrWhiteSpace(launchTarget))
            {
                return ServerImportResult.Failed(targetName, "找不到可用的伺服器啟動檔案");
            }

            // 依實際安裝產生的 launchTarget 再次確認模組包檔案與覆寫目錄不會取代啟動核心
            string? launchTargetTopLevel = launchTarget.StartsWith('@')
                ? null
                : MrpackPackageReader.ExtractTopLevelSegment(launchTarget);
            foreach (var file in filesToDownload)
            {
                if (MrpackPackageReader.IsProtectedPath(file.RelativePath, manifest.LoaderType, launchTargetTopLevel))
                {
                    return ServerImportResult.Failed(targetName, $"模組包檔案不可取代受管啟動檔案或核心：{file.RelativePath}");
                }
            }

            if (!string.IsNullOrEmpty(launchTargetTopLevel))
            {
                string? protectedOverride = await Task.Run(() =>
                {
                    using var archive = SafeZipArchive.OpenRead(mrpackPath);
                    return MrpackPackageReader.FindProtectedOverride(archive, manifest.LoaderType, launchTargetTopLevel);
                }, cancellationToken).ConfigureAwait(false);
                if (protectedOverride is not null)
                {
                    return ServerImportResult.Failed(targetName, $"模組包覆寫檔案不可取代受管啟動檔案或核心：{protectedOverride}");
                }
            }

            // 3. 平行下載模組包內宣告的檔案（驗證白名單、重新導向白名單、SHA-512 與 fileSize）；路徑已確認不重複
            int completed = 0;
            int total = filesToDownload.Count;
            var progressLock = new Lock();
            await Parallel.ForEachAsync(
                filesToDownload,
                new ParallelOptions { MaxDegreeOfParallelism = MaxParallelDownloads, CancellationToken = cancellationToken },
                async (file, token) =>
                {
                    await DownloadPackFileAsync(stableStaging, file, token).ConfigureAwait(false);
                    // 計數與回報同在鎖內，進度才不會倒退
                    lock (progressLock)
                    {
                        completed++;
                        progress?.Report(new ServerImportProgressReport(
                            ProgressMapping.Map(completed, Math.Max(1, total), 45, 82),
                            $"已下載檔案 ({completed}／{total})：{file.RelativePath}"));
                    }
                }).ConfigureAwait(false);

            // 4. 解壓縮 overrides/，再解壓縮 server-overrides/（同名後者優先；不解壓縮 client-overrides/）
            progress?.Report(new ServerImportProgressReport(85, "正在套用模組包覆寫檔案..."));
            await Task.Run(() =>
            {
                SafeZipArchive.ExtractSubtree(mrpackPath, MrpackPackageReader.OverridesPrefix, stableStaging, cancellationToken);
                SafeZipArchive.ExtractSubtree(mrpackPath, MrpackPackageReader.ServerOverridesPrefix, stableStaging, cancellationToken);
            }, cancellationToken).ConfigureAwait(false);

            // 5. 最後才產生受管啟動腳本，確保不被模組包內容取代
            ServerSetupHelpers.FinalizeLaunchScripts(
                stableStaging,
                launchTarget,
                ServerDefaults.DefaultMemoryMaxMb,
                null,
                resolvedJava.ExecutablePath,
                null,
                manifest.LoaderType,
                resolvedJava.MajorVersion);

            // 6. 提交並登錄伺服器
            progress?.Report(new ServerImportProgressReport(95, "正在登錄伺服器設定..."));
            var config = new ServerConfig(
                name: serverName,
                minecraftVersion: manifest.MinecraftVersion,
                loaderType: manifest.LoaderType,
                loaderVersion: manifest.LoaderVersion,
                memoryMaxMb: ServerDefaults.DefaultMemoryMaxMb,
                path: targetDir);

            if (!staging.TryCommitToTarget())
            {
                return ServerImportResult.Failed(targetName, "原子移動暫存目錄至正式伺服器目錄失敗");
            }

            _registry.Set(targetName, config);
            staging.Complete();

            progress?.Report(new ServerImportProgressReport(100, "模組包匯入完成！"));
            Logger.Information("已從 .mrpack 成功匯入伺服器「{Name}」（MC {Mc} / {Loader} {LoaderVer}）", targetName, manifest.MinecraftVersion.Value, manifest.LoaderType, manifest.LoaderVersion);
            return ServerImportResult.Success(targetName, config);
        }
        catch (OperationCanceledException)
        {
            Logger.Information("使用者已取消 .mrpack 匯入伺服器「{Name}」，已清除暫存", targetName);
            throw;
        }
        catch (Exception ex)
        {
            Logger.Error(ex, "從 .mrpack 匯入伺服器「{Name}」失敗", targetName);
            return ServerImportResult.Failed(targetName, $"匯入 .mrpack 失敗：{ex.Message}");
        }
    }

    private async Task DownloadPackFileAsync(string stableStaging, MrpackFileEntry file, CancellationToken cancellationToken)
    {
        string targetPath = Path.GetFullPath(Path.Combine(stableStaging, file.RelativePath));
        if (!SafeFileSystem.TryResolveWithinBase(stableStaging, targetPath, strict: false, out string resolvedTarget))
        {
            throw new SafeFileSystemException($"模組包檔案路徑超出伺服器目錄：{file.RelativePath}");
        }

        string? lastError = null;
        foreach (Uri downloadUri in file.DownloadUrls)
        {
            var result = await VerifiedDownloadHelper.DownloadAsync(
                _httpPort,
                downloadUri,
                DownloadRedirectPolicy,
                resolvedTarget,
                expectedHash: file.Sha512,
                expectedHashAlgorithm: HashAlgorithmNames.Sha512,
                expectedFileSize: file.FileSize >= 0 ? file.FileSize : null,
                cancellationToken: cancellationToken).ConfigureAwait(false);

            if (result.Success)
            {
                return;
            }

            lastError = result.Error;
        }

        throw new InvalidOperationException($"下載模組包檔案「{file.RelativePath}」失敗：{lastError ?? "無可用的下載來源"}");
    }
}
