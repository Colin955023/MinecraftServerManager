using System.Collections.Frozen;
using System.IO.Compression;
using System.Text.Json;
using MinecraftServerManager.Core.Loaders;
using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Servers;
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
    private const string IndexFileName = "modrinth.index.json";
    private const string OverridesPrefix = "overrides";
    private const string ServerOverridesPrefix = "server-overrides";
    private const int MaxIndexBytes = 16 * 1024 * 1024;
    private const long MaxMrpackBytes = 2L * 1024 * 1024 * 1024;
    private const int Sha512HexLength = 128;
    private const string LegacyVanillaJarPrefix = "minecraft_server";

    // 模組包檔案同時下載數
    private const int MaxParallelDownloads = 4;

    private static readonly LoaderKind[] LoaderKindsWithLaunchJar =
    [
        LoaderKind.Paper,
        LoaderKind.Fabric,
        LoaderKind.Quilt,
        LoaderKind.Forge,
        LoaderKind.NeoForge,
    ];

    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(MrpackImportWorkflow));

    /// <summary>Modrinth .mrpack 規格允許的初始下載主機白名單</summary>
    internal static readonly FrozenSet<string> AllowedInitialHosts = TrustedHostPolicy.Hosts(
        "cdn.modrinth.com",
        "github.com",
        "raw.githubusercontent.com",
        "gitlab.com");

    /// <summary>.mrpack 下載每一跳重新導向允許的主機白名單（另含 GitHub 構件主機）</summary>
    internal static readonly RedirectHostPolicy DownloadRedirectPolicy = RedirectHostPolicy.AllowHosts(
        "cdn.modrinth.com",
        "github.com",
        "raw.githubusercontent.com",
        "gitlab.com",
        "objects.githubusercontent.com",
        "release-assets.githubusercontent.com");

    /// <summary>由管理工具產生、模組包不得寫入的頂層項目（啟動腳本與核心）</summary>
    private static readonly FrozenSet<string> ProtectedTopLevelNames = FrozenSet.Create(
        StringComparer.OrdinalIgnoreCase,
        ServerDefaults.StartServerBatFileName,
        ServerDefaults.RunBatFileName,
        ServerDefaults.RunShFileName,
        ServerDefaults.UserJvmArgsFileName,
        ServerDefaults.ServerJarFileName,
        ServerDefaults.LibrariesDirectoryName);

    /// <summary>modrinth.index.json 的 dependencies 鍵對映至 LoaderKind</summary>
    private static readonly FrozenDictionary<string, LoaderKind> SupportedDependencyLoaders =
        new Dictionary<string, LoaderKind>(StringComparer.OrdinalIgnoreCase)
        {
            [LoaderKinds.ToModrinthId(LoaderKind.Forge)] = LoaderKind.Forge,
            [LoaderKinds.ToModrinthId(LoaderKind.NeoForge)] = LoaderKind.NeoForge,
            ["fabric-loader"] = LoaderKind.Fabric,
            ["quilt-loader"] = LoaderKind.Quilt,
        }.ToFrozenDictionary(StringComparer.OrdinalIgnoreCase);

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
        return Task.Run(() => InspectCore(mrpackPath), cancellationToken);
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
            staging.EnsureEula();
            string propertiesPath = Path.Combine(stableStaging, ServerDefaults.ServerPropertiesFileName);
            var initialProps = new Dictionary<string, string>(ServerPropertiesMetadata.DefaultProperties)
            {
                ["motd"] = string.IsNullOrWhiteSpace(manifest.Name) ? $"A Minecraft Server ({targetName})" : manifest.Name,
                ["server-port"] = ServerDefaults.DefaultPort,
            };
            AtomicFileWriter.WriteTextOrThrow(propertiesPath, PropertiesDocumentCodec.Serialize(initialProps));

            // 2. 安裝對應載入器核心
            progress?.Report(new ServerImportProgressReport(15, $"正在安裝 {manifest.LoaderType} {manifest.LoaderVersion}..."));
            ResolvedJavaRuntime? resolvedJava = await _resolveJavaExecutableAsync(null, manifest.MinecraftVersion.Value, cancellationToken).ConfigureAwait(false);
            if (resolvedJava is null)
            {
                return ServerImportResult.Failed(targetName, $"本機找不到符合 Minecraft {manifest.MinecraftVersion.Value} 官方要求的 Java，請先安裝所需的 Java 版本");
            }

            var loaderProgress = progress is null ? null : new SynchronousProgress<LoaderInstallProgress>(lp =>
            {
                int pct = ProgressMapping.Map(lp.PercentCompleted, 100, 15, 45);
                progress.Report(new ServerImportProgressReport(pct, lp.Message));
            });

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
                : ExtractTopLevelSegment(launchTarget);
            foreach (var file in filesToDownload)
            {
                if (IsProtectedPath(file.RelativePath, manifest.LoaderType, launchTargetTopLevel))
                {
                    return ServerImportResult.Failed(targetName, $"模組包檔案不可取代受管啟動檔案或核心：{file.RelativePath}");
                }
            }

            if (!string.IsNullOrEmpty(launchTargetTopLevel))
            {
                string? protectedOverride = await Task.Run(() =>
                {
                    using var archive = SafeZipArchive.OpenRead(mrpackPath);
                    return FindProtectedOverride(archive, manifest.LoaderType, launchTargetTopLevel);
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
                SafeZipArchive.ExtractSubtree(mrpackPath, OverridesPrefix, stableStaging, cancellationToken);
                SafeZipArchive.ExtractSubtree(mrpackPath, ServerOverridesPrefix, stableStaging, cancellationToken);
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

    private static MrpackInspectResult InspectCore(string mrpackPath)
    {
        if (string.IsNullOrWhiteSpace(mrpackPath) || !SafeFileSystem.FileExists(mrpackPath))
        {
            return new MrpackInspectResult(false, "找不到指定的 .mrpack 檔案");
        }

        try
        {
            using var archive = SafeZipArchive.OpenRead(mrpackPath);
            var indexEntry = archive.Entries.FirstOrDefault(static e =>
                string.Equals(e.FullName.TrimStart('/', '\\'), IndexFileName, StringComparison.OrdinalIgnoreCase));
            if (indexEntry is null)
            {
                return new MrpackInspectResult(false, "壓縮檔內缺少 modrinth.index.json，不是有效的 .mrpack 模組包");
            }

            ReadOnlyMemory<byte>? jsonBytes = SafeZipArchive.ReadEntryUtf8Bounded(indexEntry, MaxIndexBytes);
            if (jsonBytes is null)
            {
                return new MrpackInspectResult(false, "modrinth.index.json 大小異常或超過安全上限");
            }

            using var doc = JsonCodec.ParseDocument(jsonBytes.Value);
            MrpackInspectResult parsed = ParseManifest(doc.RootElement);
            if (!parsed.Success || parsed.Manifest is null)
            {
                return parsed;
            }

            if (FindProtectedOverride(archive, parsed.Manifest.LoaderType) is { } protectedEntry)
            {
                return new MrpackInspectResult(false, $"模組包覆寫檔案不可取代受管啟動檔案或核心：{protectedEntry}");
            }

            return parsed;
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "解析 .mrpack 失敗：{Path}", mrpackPath);
            return new MrpackInspectResult(false, $"解析 .mrpack 失敗：{ex.Message}");
        }
    }

    private static MrpackInspectResult ParseManifest(JsonElement root)
    {
        if (root.ValueKind != JsonValueKind.Object)
        {
            return new MrpackInspectResult(false, "modrinth.index.json 根元素格式錯誤");
        }

        if (!root.TryGetProperty("formatVersion", JsonValueKind.Number, out var formatElem)
            || !formatElem.TryGetInt32(out int formatVersion)
            || formatVersion != 1)
        {
            return new MrpackInspectResult(false, "僅支援 formatVersion = 1 的 Modrinth 模組包");
        }

        string game = root.GetStringOrEmpty("game");
        if (!string.Equals(game, "minecraft", StringComparison.OrdinalIgnoreCase))
        {
            return new MrpackInspectResult(false, $"不支援的遊戲類型：{game}");
        }

        string name = root.GetStringOrEmpty("name");

        if (!root.TryGetProperty("dependencies", JsonValueKind.Object, out var depsElem))
        {
            return new MrpackInspectResult(false, "modrinth.index.json 缺少 dependencies 定義");
        }

        MinecraftVersion? mcVersion = null;
        LoaderKind? loaderKind = null;
        string loaderVersion = string.Empty;

        foreach (var dep in depsElem.EnumerateObject())
        {
            string value = dep.Value.GetStringValue()?.Trim() ?? string.Empty;
            if (string.Equals(dep.Name, "minecraft", StringComparison.OrdinalIgnoreCase))
            {
                if (!MinecraftVersion.TryParse(value, out var parsedMc))
                {
                    return new MrpackInspectResult(false, $"無效的 Minecraft 版本：{value}");
                }

                mcVersion = parsedMc;
                continue;
            }

            if (SupportedDependencyLoaders.TryGetValue(dep.Name, out var mappedLoader))
            {
                if (loaderKind is not null)
                {
                    return new MrpackInspectResult(false, "模組包同時宣告多個載入器，不支援匯入");
                }

                if (string.IsNullOrWhiteSpace(value))
                {
                    return new MrpackInspectResult(false, $"載入器「{dep.Name}」缺少版本號");
                }

                loaderKind = mappedLoader;
                loaderVersion = value;
                continue;
            }

            return new MrpackInspectResult(false, $"不支援的模組包載入器相依項目：{dep.Name}");
        }

        if (mcVersion is not { } resolvedMc)
        {
            return new MrpackInspectResult(false, "modrinth.index.json 缺少 minecraft 版本相依項目");
        }

        LoaderKind resolvedLoader = loaderKind ?? LoaderKind.Vanilla;
        if (resolvedLoader == LoaderKind.Vanilla)
        {
            loaderVersion = resolvedMc.Value;
        }

        var files = new List<MrpackFileEntry>();
        var seenPaths = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        if (root.TryGetProperty("files", JsonValueKind.Array, out var filesElem))
        {
            foreach (var item in filesElem.EnumerateArray())
            {
                if (item.ValueKind != JsonValueKind.Object)
                {
                    return new MrpackInspectResult(false, "files[] 包含無效的項目格式");
                }

                string serverEnv = "required";
                if (item.TryGetProperty("env", JsonValueKind.Object, out var envElem)
                    && envElem.GetStringOrNull("server") is { Length: > 0 } envValue)
                {
                    serverEnv = envValue.Trim();
                }

                if (string.Equals(serverEnv, "unsupported", StringComparison.OrdinalIgnoreCase))
                {
                    continue;
                }

                bool isOptional = string.Equals(serverEnv, "optional", StringComparison.OrdinalIgnoreCase);
                string rawPath = item.GetStringOrEmpty("path");
                if (!SafeFileSystem.TrySanitizeRelativePath(rawPath, allowTrailingSeparator: false, out string safePath))
                {
                    return new MrpackInspectResult(false, $"模組包包含不安全的檔案路徑：{rawPath}");
                }

                if (IsProtectedPath(safePath, resolvedLoader))
                {
                    return new MrpackInspectResult(false, $"模組包檔案不可取代受管啟動檔案或核心：{rawPath}");
                }

                if (!seenPaths.Add(safePath))
                {
                    return new MrpackInspectResult(false, $"模組包包含重複的檔案路徑：{rawPath}");
                }

                string sha512 = string.Empty;
                if (item.TryGetProperty("hashes", JsonValueKind.Object, out var hashesElem))
                {
                    sha512 = hashesElem.GetStringOrEmpty(HashAlgorithmNames.Sha512);
                }

                if (!HashCalculator.IsHexDigest(sha512, Sha512HexLength))
                {
                    return new MrpackInspectResult(false, $"模組包檔案「{rawPath}」缺少有效的 SHA-512 雜湊");
                }

                if (!item.TryGetProperty("fileSize", JsonValueKind.Number, out var sizeElem)
                    || !sizeElem.TryGetInt64(out long fileSize)
                    || fileSize < 0)
                {
                    return new MrpackInspectResult(false, $"模組包檔案「{rawPath}」缺少有效的 fileSize");
                }

                var urls = new List<Uri>();
                if (item.TryGetProperty("downloads", JsonValueKind.Array, out var downloadsElem))
                {
                    foreach (var urlElem in downloadsElem.EnumerateArray())
                    {
                        if (urlElem.GetStringValue() is { Length: > 0 } rawUrl)
                        {
                            if (!TrustedHostPolicy.TryCreate(rawUrl, AllowedInitialHosts, out Uri? downloadUri))
                            {
                                return new MrpackInspectResult(false, $"模組包檔案「{rawPath}」包含不在白名單內的下載來源：{rawUrl}");
                            }

                            urls.Add(downloadUri);
                        }
                    }
                }

                if (urls.Count == 0)
                {
                    return new MrpackInspectResult(false, $"模組包檔案「{rawPath}」缺少有效的下載連結");
                }

                files.Add(new MrpackFileEntry(safePath, sha512, fileSize, urls, isOptional));
            }
        }

        var manifest = new MrpackManifest(name, resolvedMc, resolvedLoader, loaderVersion, files);
        return new MrpackInspectResult(true, string.Empty, manifest);
    }

    /// <summary>overrides/ 或 server-overrides/ 內是否有寫入受管頂層項目或載入器啟動核心的成員</summary>
    private static string? FindProtectedOverride(ZipArchive archive, LoaderKind loader, string? launchTargetTopLevel = null)
    {
        foreach (var entry in archive.Entries)
        {
            ReadOnlySpan<char> name = entry.FullName.AsSpan().TrimStart("/\\");
            foreach (string prefix in (ReadOnlySpan<string>)[OverridesPrefix, ServerOverridesPrefix])
            {
                if (name.Length > prefix.Length
                    && name.StartsWith(prefix, StringComparison.OrdinalIgnoreCase)
                    && name[prefix.Length] is '/' or '\\'
                    && IsProtectedPath(name[(prefix.Length + 1)..], loader, launchTargetTopLevel))
                {
                    return entry.FullName;
                }
            }
        }

        return null;
    }

    /// <summary>相對路徑的第一段是否為受管頂層項目或載入器啟動核心</summary>
    private static bool IsProtectedPath(ReadOnlySpan<char> relativePath, LoaderKind loader, string? launchTargetTopLevel = null)
    {
        relativePath = relativePath.TrimStart("/\\");
        int separator = relativePath.IndexOfAny('/', '\\');
        ReadOnlySpan<char> first = separator < 0 ? relativePath : relativePath[..separator];
        if (first.IsEmpty)
        {
            return false;
        }

        if (ProtectedTopLevelNames.GetAlternateLookup<ReadOnlySpan<char>>().Contains(first))
        {
            return true;
        }

        if (!string.IsNullOrEmpty(launchTargetTopLevel)
            && first.Equals(launchTargetTopLevel.AsSpan(), StringComparison.OrdinalIgnoreCase))
        {
            return true;
        }

        return IsProtectedLoaderLaunchJar(first, loader);
    }

    /// <summary>頂層檔名是否為任一載入器核心啟動 JAR</summary>
    private static bool IsProtectedLoaderLaunchJar(ReadOnlySpan<char> topLevelName, LoaderKind loader)
    {
        if (!ModHelpers.IsJarFileName(topLevelName))
        {
            return false;
        }

        if (topLevelName.StartsWith(LegacyVanillaJarPrefix, StringComparison.OrdinalIgnoreCase))
        {
            return true;
        }

        if (MatchesLoaderLaunchJar(topLevelName, LoaderLayout.For(loader)))
        {
            return true;
        }

        foreach (LoaderKind kind in LoaderKindsWithLaunchJar)
        {
            if (kind != loader && MatchesLoaderLaunchJar(topLevelName, LoaderLayout.For(kind)))
            {
                return true;
            }
        }

        return false;
    }

    private static bool MatchesLoaderLaunchJar(ReadOnlySpan<char> fileName, LoaderLayout layout) =>
        (layout.LauncherJarFileName.Length > 0 && fileName.Equals(layout.LauncherJarFileName.AsSpan(), StringComparison.OrdinalIgnoreCase))
        || (layout.LaunchJarPrefix.Length > 0 && fileName.StartsWith(layout.LaunchJarPrefix.AsSpan(), StringComparison.OrdinalIgnoreCase));

    private static string? ExtractTopLevelSegment(string path)
    {
        ReadOnlySpan<char> span = path.AsSpan().TrimStart("/\\");
        int separator = span.IndexOfAny('/', '\\');
        ReadOnlySpan<char> first = separator < 0 ? span : span[..separator];
        return first.IsEmpty ? null : first.ToString();
    }
}
