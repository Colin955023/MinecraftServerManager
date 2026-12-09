using System.Collections.Frozen;
using System.IO.Compression;
using System.Text.Json;
using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Http;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Servers;

/// <summary>Modrinth 模組包（.mrpack）純解析與安全邊界檢驗</summary>
internal static class MrpackPackageReader
{
    internal const string IndexFileName = "modrinth.index.json";
    internal const string OverridesPrefix = "overrides";
    internal const string ServerOverridesPrefix = "server-overrides";
    private const int MaxIndexBytes = 16 * 1024 * 1024;
    private const int Sha512HexLength = 128;
    private const string LegacyVanillaJarPrefix = "minecraft_server";

    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(MrpackPackageReader));

    /// <summary>Modrinth .mrpack 規格允許的初始下載主機白名單</summary>
    internal static readonly FrozenSet<string> AllowedInitialHosts = TrustedHostPolicy.Hosts(
        "cdn.modrinth.com",
        "github.com",
        "raw.githubusercontent.com",
        "gitlab.com");

    /// <summary>由管理工具產生、模組包不得寫入的頂層項目（啟動腳本與核心）</summary>
    private static readonly FrozenSet<string> ProtectedTopLevelNames = FrozenSet.Create(
        StringComparer.OrdinalIgnoreCase,
        ServerDefaults.StartServerBatFileName,
        ServerDefaults.RunBatFileName,
        ServerDefaults.RunShFileName,
        ServerDefaults.UserJvmArgsFileName,
        ServerDefaults.ServerJarFileName,
        ServerDefaults.LibrariesDirectoryName);

    public static MrpackInspectResult Inspect(string mrpackPath)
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

    public static MrpackInspectResult ParseManifest(JsonElement root)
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

            if (LoaderDescriptor.TryGetByMrpackDependencyKey(dep.Name, out var descriptor))
            {
                if (loaderKind is not null)
                {
                    return new MrpackInspectResult(false, "模組包同時宣告多個載入器，不支援匯入");
                }

                if (string.IsNullOrWhiteSpace(value))
                {
                    return new MrpackInspectResult(false, $"載入器「{dep.Name}」缺少版本號");
                }

                loaderKind = descriptor.Kind;
                loaderVersion = value;
                continue;
            }

            return new MrpackInspectResult(false, $"不支援的模組包載入器相依項目：{dep.Name}");
        }

        if (mcVersion is not { } resolvedMc)
        {
            return new MrpackInspectResult(false, "modrinth.index.json 缺少 minecraft 版本相依項目");
        }

        if (loaderKind is not { } resolvedLoader)
        {
            return new MrpackInspectResult(false, "此 .mrpack 模組包未指定受支援的模組載入器，目前僅支援 Fabric、Quilt、Forge、NeoForge");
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
    public static string? FindProtectedOverride(ZipArchive archive, LoaderKind loader, string? launchTargetTopLevel = null)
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
    public static bool IsProtectedPath(ReadOnlySpan<char> relativePath, LoaderKind loader, string? launchTargetTopLevel = null)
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

        foreach (LoaderDescriptor descriptor in LoaderDescriptor.CreatableLoaders)
        {
            if (descriptor.Kind != loader && MatchesLoaderLaunchJar(topLevelName, descriptor.Layout))
            {
                return true;
            }
        }

        return false;
    }

    private static bool MatchesLoaderLaunchJar(ReadOnlySpan<char> fileName, LoaderLayout layout) =>
        (layout.LauncherJarFileName.Length > 0 && fileName.Equals(layout.LauncherJarFileName.AsSpan(), StringComparison.OrdinalIgnoreCase))
        || (layout.LaunchJarPrefix.Length > 0 && fileName.StartsWith(layout.LaunchJarPrefix.AsSpan(), StringComparison.OrdinalIgnoreCase));

    public static string? ExtractTopLevelSegment(string path)
    {
        ReadOnlySpan<char> span = path.AsSpan().TrimStart("/\\");
        int separator = span.IndexOfAny('/', '\\');
        ReadOnlySpan<char> first = separator < 0 ? span : span[..separator];
        return first.IsEmpty ? null : first.ToString();
    }
}
