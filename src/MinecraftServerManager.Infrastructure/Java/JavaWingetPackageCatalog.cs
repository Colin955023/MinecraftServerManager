using System.Buffers;
using System.Collections.Frozen;
using MinecraftServerManager.Core.Errors;

namespace MinecraftServerManager.Infrastructure.Java;

/// <summary>Java 發行廠商與 winget 套件識別碼對照目錄與識別碼格式驗證</summary>
internal static class JavaWingetPackageCatalog
{
    private static readonly SearchValues<char> AllowedPackageIdChars =
        SearchValues.Create("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._-");

    private static readonly FrozenDictionary<string, Func<int, string[]>> VendorPackageRules =
        new Dictionary<string, Func<int, string[]>>(StringComparer.OrdinalIgnoreCase)
        {
            ["Microsoft"] = static major => major > 8 ? [$"Microsoft.OpenJDK.{major}"] : [],
            ["Microsoft OpenJDK"] = static major => major > 8 ? [$"Microsoft.OpenJDK.{major}"] : [],
            ["Oracle"] = static major => major switch
            {
                8 => ["Oracle.JavaRuntimeEnvironment"],
                >= 17 => [$"Oracle.JDK.{major}"],
                _ => [],
            },
            ["Eclipse Adoptium"] = static major => major >= 8
                ? [$"EclipseAdoptium.Temurin.{major}.JDK", $"EclipseAdoptium.Temurin.{major}.JRE"]
                : [],
            ["Azul Zulu"] = static major => major >= 8
                ? [$"Azul.Zulu.{major}.JDK", $"Azul.Zulu.{major}.JRE"]
                : [],
            ["Amazon Corretto"] = static major => major >= 8 ? [$"Amazon.Corretto.{major}.JDK"] : [],
            ["BellSoft Liberica"] = static major => major >= 8 ? [$"BellSoft.LibericaJDK.{major}"] : [],
            ["IBM Semeru"] = static major => major >= 8 ? [$"IBM.Semeru.{major}.JDK"] : [],
        }.ToFrozenDictionary(StringComparer.OrdinalIgnoreCase);

    /// <summary>依據發行廠商名稱與 Java 主要版本取得候選 winget 套件識別碼清單</summary>
    public static IReadOnlyList<string> GetCandidatePackageIds(string? vendor, int majorVersion)
    {
        if (string.IsNullOrWhiteSpace(vendor) || majorVersion <= 0)
        {
            return [];
        }

        return VendorPackageRules.TryGetValue(vendor.Trim(), out var resolver)
            ? resolver(majorVersion)
            : [];
    }

    /// <summary>取得自動安裝指定 Java 主要版本時優先採用的 winget 套件識別碼；不支援時擲出 <see cref="JavaInstallException"/></summary>
    public static string ResolveInstallPackageId(int majorVersion) =>
        TryResolveInstallPackageId(majorVersion)
        ?? throw new JavaInstallException($"不支援自動安裝 Java 主要版本 {majorVersion}，請手動前往官網下載");

    /// <summary>取得自動安裝指定 Java 主要版本時優先採用的 winget 套件識別碼</summary>
    public static string? TryResolveInstallPackageId(int majorVersion) => majorVersion switch
    {
        8 => "Oracle.JavaRuntimeEnvironment",
        > 8 => $"Microsoft.OpenJDK.{majorVersion}",
        _ => null,
    };

    /// <summary>驗證 winget 套件識別碼是否符合安全白名單格式（僅允許 A-Za-z0-9._-，且不得以 '-' 開頭或含 '..'）</summary>
    public static bool IsValidPackageId(string? packageId)
    {
        if (string.IsNullOrWhiteSpace(packageId))
        {
            return false;
        }

        ReadOnlySpan<char> span = packageId.AsSpan();
        return span[0] != '-'
            && !span.Contains("..", StringComparison.Ordinal)
            && !span.ContainsAnyExcept(AllowedPackageIdChars);
    }
}
