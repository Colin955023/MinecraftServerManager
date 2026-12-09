using System.Buffers;
using System.Text.RegularExpressions;

using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Logging;

/// <summary>記錄敏感資訊遮罩工具</summary>
public static partial class LogDataMasker
{
    private const string MaskReplacement = "***";
    private static readonly string CachedUserProfile = RuntimePaths.GetUserProfileDir();
    private static readonly string CachedUserProfileSlash = CachedUserProfile.Replace('\\', '/');
    private static readonly string CachedUserProfileEscaped = CachedUserProfile.Replace(@"\", @"\\", StringComparison.Ordinal);

    // 三種路徑寫法都含使用者資料夾名稱；不含時略過三次取代
    private static readonly string CachedUserProfileLeaf = Path.GetFileName(CachedUserProfile.TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar));

    private static readonly SearchValues<string> SensitiveKeywords =
        SearchValues.Create(
            ["pass", "pwd", "secret", "token", "key", "bearer", "basic", "auth", "cookie", "://", "ghp_", "github_pat_", "gho_"],
            StringComparison.OrdinalIgnoreCase);

    // 各 Regex 前的便宜關鍵字檢查，未命中即略過該 Regex
    private static readonly SearchValues<string> HeaderKeywords =
        SearchValues.Create(["cookie", "authorization"], StringComparison.OrdinalIgnoreCase);

    private static readonly SearchValues<string> KeyValueKeywords =
        SearchValues.Create(["pass", "pwd", "secret", "key", "token", "auth"], StringComparison.OrdinalIgnoreCase);

    private static readonly SearchValues<string> AuthSchemeKeywords =
        SearchValues.Create(["bearer", "basic"], StringComparison.OrdinalIgnoreCase);

    private static readonly SearchValues<string> GitHubTokenKeywords =
        SearchValues.Create(["ghp_", "github_pat_", "gho_"], StringComparison.Ordinal);

    // Cookie／Authorization 標頭整行遮罩
    [GeneratedRegex(@"(?i)\b((?:set-)?cookie|authorization)(\s*[=:]\s*)[^\r\n]+")]
    private static partial Regex SensitiveHeaderRegex();

    private const string SensitiveKeyPattern = @"[""']?(?:rcon[._-]?(?:password|passwd|pass)|rconpass|password|passwd|pwd|secret|client[_-]?secret|private[_-]?key|token|api[_-]?key|access[_-]?key|auth(?:[_-]?token)?)[""']?";

    // server.properties 的 RCON 密碼可含空白：整行遮罩到行尾
    [GeneratedRegex(@"(?im)^([ \t]*rcon[._-]?password[ \t]*[=:][ \t]*)[^\r\n]+")]
    private static partial Regex PropertiesPasswordLineRegex();

    // 引號包住的值（可含空白）整段遮罩，保留原本的引號
    [GeneratedRegex(@"(?i)(" + SensitiveKeyPattern + @")([ \t]*[=:][ \t]*|[ \t]+)([""'])(?:(?!\3)[^\r\n])*\3")]
    private static partial Regex QuotedKeyValueRegex();

    // 鍵值對：支援 JSON 與單雙引號鍵、=／: 或空白分隔（不跨行）
    [GeneratedRegex(@"(?i)(" + SensitiveKeyPattern + @")([ \t]*[=:][ \t]*|[ \t]+)([""']?)[^\s,;""'&}]+")]
    private static partial Regex SensitiveKeyValueRegex();

    // Bearer 與 Basic 驗證（含 Base64 與 JWT 字元）
    [GeneratedRegex(@"(?i)\b(bearer|basic)\s+[A-Za-z0-9\-._~+/]+=*")]
    private static partial Regex AuthSchemeRegex();

    // URL 內嵌帳密 scheme://user:pass@host
    [GeneratedRegex(@"(?i)\b([a-z][a-z0-9+.\-]*://)[^/\s:@]+:[^/\s@]+@")]
    private static partial Regex UrlCredentialRegex();

    // GitHub personal access / OAuth token
    [GeneratedRegex(@"\b(?:ghp_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|gho_[A-Za-z0-9]{20,})")]
    private static partial Regex GitHubTokenRegex();

    /// <summary>遮罩字串中潛在的敏感資訊（密碼、token、金鑰、驗證標頭、URL 帳密、使用者目錄）</summary>
    public static string Mask(string? message)
    {
        if (string.IsNullOrEmpty(message))
        {
            return string.Empty;
        }

        string masked = message;
        if (!string.IsNullOrEmpty(CachedUserProfile)
            && (CachedUserProfileLeaf.Length == 0 || masked.Contains(CachedUserProfileLeaf, StringComparison.OrdinalIgnoreCase)))
        {
            masked = masked
                .Replace(CachedUserProfileEscaped, "~", StringComparison.OrdinalIgnoreCase)
                .Replace(CachedUserProfile, "~", StringComparison.OrdinalIgnoreCase)
                .Replace(CachedUserProfileSlash, "~", StringComparison.OrdinalIgnoreCase);
        }

        if (!masked.AsSpan().ContainsAny(SensitiveKeywords))
        {
            return masked;
        }

        if (masked.AsSpan().ContainsAny(HeaderKeywords))
        {
            masked = SensitiveHeaderRegex().Replace(masked, "$1$2" + MaskReplacement);
        }

        if (masked.AsSpan().ContainsAny(KeyValueKeywords))
        {
            masked = PropertiesPasswordLineRegex().Replace(masked, "$1" + MaskReplacement);
            masked = QuotedKeyValueRegex().Replace(masked, "$1$2$3" + MaskReplacement + "$3");
            masked = SensitiveKeyValueRegex().Replace(masked, "$1$2$3" + MaskReplacement);
        }

        if (masked.AsSpan().ContainsAny(AuthSchemeKeywords))
        {
            masked = AuthSchemeRegex().Replace(masked, "$1 " + MaskReplacement);
        }

        if (masked.AsSpan().ContainsAny(GitHubTokenKeywords))
        {
            masked = GitHubTokenRegex().Replace(masked, MaskReplacement);
        }

        return masked.Contains("://", StringComparison.Ordinal) && masked.Contains('@')
            ? UrlCredentialRegex().Replace(masked, "$1" + MaskReplacement + ":" + MaskReplacement + "@")
            : masked;
    }
}
