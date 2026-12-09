using System.Buffers;
using MinecraftServerManager.Domain.ValueObjects;

namespace MinecraftServerManager.Infrastructure.FileSystem;

public static partial class SafeFileSystem
{
    // Windows 檔名非法字元與控制字元
    private static readonly SearchValues<char> InvalidRelativePathChars = SearchValues.Create(
        "<>:\"|?*\0\u0001\u0002\u0003\u0004\u0005\u0006\u0007\b\t\n\u000B\f\r\u000E\u000F" +
        "\u0010\u0011\u0012\u0013\u0014\u0015\u0016\u0017\u0018\u0019\u001A\u001B\u001C\u001D\u001E\u001F");

    /// <summary>
    /// 驗證來自壓縮檔或外部清單的相對路徑：拒絕根路徑、磁碟代號、空段落、<c>.</c>／<c>..</c>、結尾點或空白、非法字元與裝置名稱，
    /// 成功時以系統分隔字元輸出；<paramref name="allowTrailingSeparator"/> 允許目錄成員結尾的分隔字元（輸出時移除）
    /// </summary>
    public static bool TrySanitizeRelativePath(string? rawPath, bool allowTrailingSeparator, out string normalized)
    {
        normalized = string.Empty;
        if (string.IsNullOrEmpty(rawPath))
        {
            return false;
        }

        ReadOnlySpan<char> span = rawPath.AsSpan();
        if (span[0] is '/' or '\\' || span.Contains(':'))
        {
            return false;
        }

        if (allowTrailingSeparator)
        {
            span = span.TrimEnd("/\\");
        }

        if (span.IsEmpty || Path.IsPathRooted(span))
        {
            return false;
        }

        foreach (Range range in span.SplitAny("/\\"))
        {
            ReadOnlySpan<char> part = span[range];
            if (part.IsEmpty
                || part is "." or ".."
                || part[^1] is '.' or ' '
                || part.ContainsAny(InvalidRelativePathChars)
                || ServerName.IsWindowsDeviceName(part))
            {
                return false;
            }
        }

        normalized = string.Create(span.Length, span, static (dst, src) =>
        {
            src.CopyTo(dst);
            dst.Replace('/', Path.DirectorySeparatorChar);
            dst.Replace('\\', Path.DirectorySeparatorChar);
        });
        return true;
    }

    public static bool IsReparsePoint(string path)
    {
        try
        {
            // 不存在的路徑回傳 -1 而不擲例外
            FileAttributes attributes = new FileInfo(GetFullPath(path)).Attributes;
            return attributes != (FileAttributes)(-1) && (attributes & FileAttributes.ReparsePoint) != 0;
        }
        catch (Exception ex) when (ex is FileNotFoundException or DirectoryNotFoundException)
        {
            return false;
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            // 無法讀取屬性時視為 reparse point（失敗即拒絕）
            return true;
        }
    }

    /// <summary>確實讀到 reparse point 屬性才回傳 true；讀取失敗回傳 false（與 <see cref="IsReparsePoint"/> 的失敗即拒絕相反）</summary>
    public static bool IsConfirmedReparsePoint(string path)
    {
        try
        {
            return (File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0;
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or ArgumentException)
        {
            return false;
        }
    }

    /// <summary>在已驗證之基準目錄下解析目標路徑並確認邊界與 reparse point 安全</summary>
    internal static bool TryResolveWithinBase(
        string resolvedBaseDir,
        string targetPath,
        bool strict,
        out string resolvedTarget)
    {
        resolvedTarget = string.Empty;
        try
        {
            string target = GetFullPath(targetPath);
            if (!IsSameOrDescendant(resolvedBaseDir, target))
            {
                return false;
            }

            if (strict && !Path.Exists(target))
            {
                return false;
            }

            string? existingParent = Path.Exists(target)
                ? target
                : Path.GetDirectoryName(target);
            if (existingParent is null)
            {
                return false;
            }

            EnsureNoReparseAlongPath(existingParent, resolvedBaseDir);
            resolvedTarget = target;
            return true;
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            return false;
        }
    }

    public static bool IsPathWithin(string baseDirectory, string targetPath, bool strict = true)
    {
        try
        {
            string basePath = ResolveStableDirectory(baseDirectory);
            return TryResolveWithinBase(basePath, targetPath, strict, out _);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            return false;
        }
    }

    /// <summary>
    /// 負向邊界檢查專用：判斷 <paramref name="targetPath"/> 是否位於 <paramref name="baseDirectory"/> 之內，
    /// 或因路徑異常／包含 reparse point／I/O 存取失敗而無法確認安全（Fail-closed 一律回傳 <see langword="true"/>）。
    /// </summary>
    public static bool IsPathWithinOrUnsafe(string baseDirectory, string targetPath, bool strict = true)
    {
        try
        {
            string lexicalBase = GetFullPath(baseDirectory);
            string lexicalTarget = GetFullPath(targetPath);
            if (IsSameOrDescendant(lexicalBase, lexicalTarget))
            {
                return true;
            }

            string basePath = ResolveStableDirectory(baseDirectory);
            if (IsSameOrDescendant(basePath, lexicalTarget))
            {
                return true;
            }

            if (strict && !Path.Exists(lexicalTarget))
            {
                return true;
            }

            string? existingParent = Path.Exists(lexicalTarget)
                ? lexicalTarget
                : Path.GetDirectoryName(lexicalTarget);
            if (existingParent is null)
            {
                return true;
            }

            EnsureNoReparseAlongPath(existingParent, basePath);
            return false;
        }
        catch (Exception ex) when (ex is SafeFileSystemException or IOException or UnauthorizedAccessException or ArgumentException or NotSupportedException)
        {
            return true;
        }
    }

    private static bool IsSameOrDescendant(string root, string candidate)
    {
        string relative = Path.GetRelativePath(root, candidate);
        return relative == "." ||
            (!Path.IsPathFullyQualified(relative) &&
             !relative.Equals("..", StringComparison.Ordinal) &&
             !relative.StartsWith(".." + Path.DirectorySeparatorChar, StringComparison.Ordinal));
    }

    private static void EnsureNoReparseAlongPath(string path, string? stopBoundary = null)
    {
        string? boundary = string.IsNullOrEmpty(stopBoundary) ? null : GetFullPath(stopBoundary);
        var current = new DirectoryInfo(GetFullPath(path));
        while (current is not null)
        {
            if (boundary is not null && string.Equals(current.FullName, boundary, StringComparison.OrdinalIgnoreCase))
            {
                break;
            }

            if (current.Parent is null)
            {
                break;
            }

            if (IsExistingReparsePoint(current))
            {
                throw new SafeFileSystemException($"路徑不可包含 reparse point： {current.FullName}");
            }

            current = current.Parent;
        }
    }

    /// <summary>既有目錄是否為 reparse point</summary>
    private static bool IsExistingReparsePoint(DirectoryInfo directory)
    {
        try
        {
            FileAttributes attributes = directory.Attributes;
            return attributes != (FileAttributes)(-1) && (attributes & FileAttributes.ReparsePoint) != 0;
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            return directory.Exists && IsReparsePoint(directory.FullName);
        }
    }

    internal static void EnsureNotReparsePoint(string path)
    {
        if (IsReparsePoint(path))
        {
            throw new SafeFileSystemException($"路徑不可為 reparse point： {path}");
        }
    }

    private static string GetFullPath(string path)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(path);
        return Path.GetFullPath(path);
    }
}
