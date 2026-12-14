using System.Globalization;
using System.Text;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.Infrastructure.Java;

public sealed partial class JavaRuntimeDetector
{
    /// <summary>解析系統 PATH 環境變數中的所有有效目錄路徑</summary>
    private List<string> EnumeratePathDirectories()
    {
        string? pathEnv = _sources.GetEnvironmentVariable("PATH");
        if (string.IsNullOrWhiteSpace(pathEnv))
        {
            return [];
        }

        var list = new List<string>();
        foreach (var range in pathEnv.AsSpan().Split(Path.PathSeparator))
        {
            var folderSpan = pathEnv.AsSpan(range).Trim();
            if (!folderSpan.IsEmpty)
            {
                list.Add(folderSpan.ToString());
            }
        }

        return list;
    }

    /// <summary>候選來源指紋：環境變數、PATH 內 java.exe 是否存在、各安裝根目錄的修改時間；新增或移除 JDK 時改變</summary>
    private string ComputeCandidateFingerprint()
    {
        var builder = new StringBuilder();
        builder.AppendLine(_sources.GetEnvironmentVariable("JAVA_HOME"));
        foreach (string folder in EnumeratePathDirectories())
        {
            bool exists = SafeScriptValidator.IsLocalDriveAbsolutePath(folder) && SafeFileSystem.FileExists(Path.Combine(folder, "java.exe"));
            builder.Append(folder).Append('|').Append(exists ? '1' : '0').AppendLine();
        }

        foreach (string root in _sources.InstallRoots)
        {
            foreach (string vendor in CommonVendors)
            {
                AppendDirectoryStamp(builder, Path.Combine(root, vendor));
            }
        }

        if (!string.IsNullOrWhiteSpace(_sources.UserProfileDirectory))
        {
            AppendDirectoryStamp(builder, Path.Combine(_sources.UserProfileDirectory, ".jdks"));
        }

        return builder.ToString();
    }

    private static void AppendDirectoryStamp(StringBuilder builder, string directory)
    {
        DateTimeOffset? stamp = SafeFileSystem.DirectoryExists(directory) ? SafeFileSystem.TryGetDirectoryLastWriteTime(directory) : null;
        builder.Append(directory).Append('|').Append(stamp?.UtcTicks.ToString(CultureInfo.InvariantCulture) ?? "-").AppendLine();
    }

    private HashSet<string> EnumerateCandidates()
    {
        var candidates = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        string? javaHome = _sources.GetEnvironmentVariable("JAVA_HOME");
        if (!string.IsNullOrWhiteSpace(javaHome))
        {
            AddCandidate(candidates, Path.Combine(javaHome, "bin", "java.exe"));
        }

        foreach (string folder in EnumeratePathDirectories())
        {
            AddCandidate(candidates, Path.Combine(folder, "java.exe"));
        }

        // 安裝根目錄×廠牌平行探測（stat 與 FileVersionInfo），結果依原順序合併
        var vendorRoots = new List<string>();
        foreach (string root in _sources.InstallRoots)
        {
            foreach (string vendor in CommonVendors)
            {
                vendorRoots.Add(Path.Combine(root, vendor));
            }
        }

        var probed = new List<string>?[vendorRoots.Count];
        Parallel.For(0, vendorRoots.Count, i => probed[i] = ProbeVendorRoot(vendorRoots[i]));
        foreach (var paths in probed)
        {
            foreach (string path in paths ?? [])
            {
                candidates.Add(path);
            }
        }

        // 使用者目錄
        string? userProfile = _sources.UserProfileDirectory;
        if (!string.IsNullOrWhiteSpace(userProfile))
        {
            string jdksDir = Path.Combine(userProfile, ".jdks");
            if (SafeFileSystem.DirectoryExists(jdksDir))
            {
                try
                {
                    AddDirectoryCandidates(candidates, SafeFileSystem.ListBoundedDirectory(jdksDir, maxEntries: MaxJavaDirectoryEntries, rejectReparse: false));
                }
                catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
                {
                    Logger.Warning(ex, "列舉 JDK 目錄失敗: {Path}", jdksDir);
                }
            }
        }

        return candidates;
    }

    /// <summary>列出廠牌目錄下各 JDK 的有效 java.exe；可平行呼叫（不共用可變狀態）</summary>
    private static List<string>? ProbeVendorRoot(string vendorRoot)
    {
        if (!SafeFileSystem.DirectoryExists(vendorRoot))
        {
            return null;
        }

        IReadOnlyList<FileSystemEntry> entries;
        try
        {
            // 只取子目錄；單一 reparse 子項不應使整個廠牌目錄被略過，改為逐項跳過
            entries = SafeFileSystem.ListBoundedDirectory(vendorRoot, maxEntries: MaxJavaDirectoryEntries, rejectReparse: false);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            Logger.Warning(ex, "列舉 Java 廠牌目錄失敗: {Path}", vendorRoot);
            return null;
        }

        var paths = new List<string>();
        foreach (var entry in entries)
        {
            if (entry.IsDirectory && !entry.IsReparsePoint && TryNormalizeCandidate(Path.Combine(entry.FullPath, "bin", "java.exe")) is { } path)
            {
                paths.Add(path);
            }
        }

        return paths;
    }

    private static void AddDirectoryCandidates(HashSet<string> candidates, IReadOnlyList<FileSystemEntry> entries)
    {
        foreach (var entry in entries)
        {
            if (entry.IsDirectory && !entry.IsReparsePoint)
            {
                AddCandidate(candidates, Path.Combine(entry.FullPath, "bin", "java.exe"));
            }
        }
    }

    private static void AddCandidate(HashSet<string> candidates, string path)
    {
        if (string.IsNullOrWhiteSpace(path) || !SafeScriptValidator.IsLocalDriveAbsolutePath(path))
        {
            return;
        }

        // 已收錄者略過，避免重複讀取版本資訊
        string fullPath = Path.GetFullPath(path);
        if (!candidates.Contains(fullPath) && TryNormalizeCandidate(fullPath) is { } valid)
        {
            candidates.Add(valid);
        }
    }

    /// <summary>有效候選回傳完整路徑；FileExists 經穩定路徑檢查，路徑或任一上層為 reparse point 時視為無效</summary>
    private static string? TryNormalizeCandidate(string path)
    {
        if (string.IsNullOrWhiteSpace(path) || !SafeScriptValidator.IsLocalDriveAbsolutePath(path))
        {
            return null;
        }

        string fullPath = Path.GetFullPath(path);
        return !IsIgnoredJavaPath(fullPath) && SafeFileSystem.FileExists(fullPath) && !IsShimLauncher(fullPath) ? fullPath : null;
    }

    private static bool IsIgnoredJavaPath(string path) =>
        path.Contains(@"\Oracle\Java\javapath", StringComparison.OrdinalIgnoreCase) ||
        path.Contains(@"\Oracle\Java\java8path", StringComparison.OrdinalIgnoreCase) ||
        path.Contains(@"\Common Files\Oracle\Java\", StringComparison.OrdinalIgnoreCase);

    /// <summary>呼叫端須先確認檔案存在</summary>
    private static bool IsShimLauncher(string path)
    {
        try
        {
            var vi = System.Diagnostics.FileVersionInfo.GetVersionInfo(path);
            if (string.Equals(vi.OriginalFilename, "shimconsole.exe", StringComparison.OrdinalIgnoreCase) ||
                string.Equals(vi.OriginalFilename, "shim.exe", StringComparison.OrdinalIgnoreCase) ||
                string.Equals(vi.InternalName, "Shim Console Launcher", StringComparison.OrdinalIgnoreCase))
            {
                return true;
            }
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "檢查 Shim 可執行檔資訊失敗: {Path}", path);
        }

        return false;
    }
}
