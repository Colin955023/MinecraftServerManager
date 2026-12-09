using System.Buffers;
using System.Text.Json;
using System.Text.RegularExpressions;
using MinecraftServerManager.Core.Loaders;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Http;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Servers;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Loaders.Drivers;

/// <summary>各載入器策略共用之版本解析、過濾與完整性輔助方法</summary>
internal static partial class LoaderDriverHelpers
{
    private static readonly SearchValues<string> PreReleaseKeywords =
        SearchValues.Create(["alpha", "beta", "snapshot", "rc", "pre", "prerelease"], StringComparison.OrdinalIgnoreCase);

    [GeneratedRegex("<version>([^<]+)</version>", RegexOptions.CultureInvariant | RegexOptions.IgnoreCase)]
    private static partial Regex MavenVersionPattern();

    public static bool ContainsPreReleaseKeyword(string version) =>
        version.AsSpan().ContainsAny(PreReleaseKeywords);

    public static VersionValue VersionSortKey(LoaderVersion version) =>
        VersionValue.ParseOrZero(version.Version);

    public static async Task<IReadOnlyList<LoaderVersion>> FetchMetaLoaderVersionsAsync(
        IHttpPort httpPort,
        string url,
        ComponentLogger logger,
        CancellationToken cancellationToken)
    {
        using var doc = await httpPort.TryGetJsonDocumentAsync(new Uri(url), logger, "抓取載入器版本清單失敗 ({Url})", cancellationToken).ConfigureAwait(false);
        if (doc is null || doc.RootElement.ValueKind != JsonValueKind.Array)
        {
            return [];
        }

        var list = new List<LoaderVersion>();
        foreach (var element in doc.RootElement.EnumerateArray())
        {
            if (element.GetStringOrNull("version") is { Length: > 0 } ver && !ContainsPreReleaseKeyword(ver))
            {
                list.Add(new LoaderVersion(ver, Stable: true));
            }
        }

        return list;
    }

    public static async Task<IReadOnlyList<LoaderVersion>> FetchMavenVersionsAsync(
        IHttpPort httpPort,
        string url,
        RedirectHostPolicy redirectPolicy,
        bool isNeoForge,
        ComponentLogger logger,
        CancellationToken cancellationToken)
    {
        string? xml = await httpPort.TryGetTextAsync(new Uri(url), redirectPolicy, logger, "抓取 Maven 載入器版本清單失敗 ({Url})", cancellationToken).ConfigureAwait(false);
        return string.IsNullOrWhiteSpace(xml) ? [] : ParseMavenMetadataXml(xml, isNeoForge);
    }

    public static List<LoaderVersion> ParseMavenMetadataXml(string xmlContent, bool isNeoForge)
    {
        var versions = new List<string>();
        var seen = new HashSet<string>(StringComparer.Ordinal);
        foreach (Match match in MavenVersionPattern().Matches(xmlContent))
        {
            string raw = match.Groups[1].Value.Trim();
            if (raw.Length > 0 && seen.Add(raw))
            {
                versions.Add(raw);
            }
        }

        var list = new List<LoaderVersion>();
        foreach (string raw in versions)
        {
            if (isNeoForge)
            {
                string? mcVer = MinecraftVersionSemantics.DeriveMinecraftVersionFromNeoForge(raw);
                bool isStable = !ContainsPreReleaseKeyword(raw);
                list.Add(new LoaderVersion(raw, Stable: isStable, MinecraftVersion: mcVer));
            }
            else
            {
                int dashIndex = raw.IndexOf('-');
                if (dashIndex > 0)
                {
                    string mcVer = raw[..dashIndex];
                    string loaderVer = raw[(dashIndex + 1)..];
                    if (!ContainsPreReleaseKeyword(loaderVer))
                    {
                        list.Add(new LoaderVersion(loaderVer, Stable: true, MinecraftVersion: mcVer));
                    }
                }
            }
        }

        return list;
    }

    public static IReadOnlyList<LoaderVersion> PruneMetaLoaderVersions(IReadOnlyList<LoaderVersion> versions) =>
        versions.Count == 0
            ? versions
            : [.. versions.Where(static v => v.Stable && !ContainsPreReleaseKeyword(v.Version)).Take(5)];

    public static IReadOnlyList<LoaderVersion> PruneForgeLikeVersions(IReadOnlyList<LoaderVersion> versions) =>
        versions.Count == 0
            ? versions
            : [.. versions
                .Where(static v => !string.IsNullOrWhiteSpace(v.MinecraftVersion))
                .GroupBy(static v => v.MinecraftVersion!, StringComparer.OrdinalIgnoreCase)
                .SelectMany(static g => g.OrderByDescending(VersionSortKey).Take(4))];

    public static List<LoaderVersion> FilterMetaLoaderByMcVersion(IReadOnlyList<LoaderVersion> versions, string minecraftVersion) =>
        !MinecraftVersionSemantics.IsFabricCompatible(minecraftVersion)
            ? []
            : [.. versions.Where(static v => v.Stable && !ContainsPreReleaseKeyword(v.Version)).Take(1)];

    public static void CheckFabricOrQuiltIntegrity(IIntegrityProbe probe, LoaderKind loader, List<string> missing)
    {
        var layout = LoaderLayout.For(loader);
        if (!probe.HasNonEmptyFile(layout.LauncherJarFileName))
        {
            missing.Add(layout.LauncherJarFileName);
        }

        if (!probe.HasNonEmptyFile(ServerDefaults.ServerJarFileName))
        {
            missing.Add(ServerDefaults.ServerJarFileName);
        }

        ServerIntegrityService.CheckLoaderLibraryJars(probe, layout, missing);
    }
}
