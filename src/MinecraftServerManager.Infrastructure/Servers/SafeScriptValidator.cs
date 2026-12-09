using System.Collections.Frozen;
using System.Text;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Logging;

namespace MinecraftServerManager.Infrastructure.Servers;

/// <summary>伺服器啟動腳本與指令安全性檢驗器</summary>
public static partial class SafeScriptValidator
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(SafeScriptValidator));

    private const string ScriptDirectoryToken = "%~dp0";
    private const long MaxArgumentFileBytes = 1024 * 1024;

    private static readonly FrozenSet<string> ValidJavaExecutables = FrozenSet.Create(
        StringComparer.OrdinalIgnoreCase,
        ServerDefaults.DefaultJavaCommand,
        "java.exe",
        "javaw",
        "javaw.exe");

    /// <summary>純檔名是否為允許的 Java 執行檔名稱（java／javaw，含 .exe）</summary>
    internal static bool IsJavaExecutableName(string fileName) => ValidJavaExecutables.Contains(fileName);

    /// <summary>僅允許標準本機磁碟機絕對路徑（例如 C:\...），拒絕 UNC（\\server\share）與裝置路徑（\\?\、\\.\）</summary>
    internal static bool IsLocalDriveAbsolutePath(string? path)
    {
        if (string.IsNullOrWhiteSpace(path) || path.Length < 3)
        {
            return false;
        }

        if (path.StartsWith(@"\\", StringComparison.Ordinal) || path.StartsWith("//", StringComparison.Ordinal))
        {
            return false;
        }

        return char.IsAsciiLetter(path[0])
            && path[1] == ':'
            && (path[2] is '\\' or '/')
            && Path.IsPathFullyQualified(path);
    }

    /// <summary>Java 路徑須為實體 java 執行檔；純檔名只接受 java 系列名稱，不符合時擲出 <see cref="InvalidOperationException"/></summary>
    internal static void ValidateJavaPath(string javaPath)
    {
        string trimmedJava = javaPath.Trim();
        bool isBareName = Path.GetFileName(trimmedJava) == trimmedJava;
        if (isBareName ? !IsJavaExecutableName(trimmedJava) : !IsSafeJavaExecutable(trimmedJava))
        {
            throw new InvalidOperationException($"指定的 Java 執行檔未通過安全性檢驗：{javaPath}");
        }
    }

    internal static bool IsSafeJavaExecutable(string javaPath)
    {
        if (!IsLocalDriveAbsolutePath(javaPath))
        {
            return false;
        }

        try
        {
            string fullPath = Path.GetFullPath(javaPath);
            if (!SafeFileSystem.FileExists(fullPath))
            {
                Logger.Warning("Java 執行檔不存在: {Path}", fullPath);
                return false;
            }

            if (HasReparsePointAlongPath(fullPath))
            {
                Logger.Warning("拒絕使用符號連結或 Reparse Point 之 Java 執行檔: {Path}", fullPath);
                return false;
            }

            return IsJavaExecutableName(Path.GetFileName(fullPath));
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "檢驗 Java 執行檔時發生例外");
            return false;
        }
    }

    private static bool HasReparsePointAlongPath(string path)
    {
        if (SafeFileSystem.IsReparsePoint(path))
        {
            return true;
        }

        for (string? parent = Path.GetDirectoryName(path); !string.IsNullOrEmpty(parent); parent = Path.GetDirectoryName(parent))
        {
            if (SafeFileSystem.IsReparsePoint(parent))
            {
                return true;
            }
        }

        return false;
    }

    /// <summary>驗證啟動參數引用的 JAR 與引數檔位於伺服器目錄內</summary>
    public static bool ValidateCommandInputs(string serverDirectory, IReadOnlyList<string> arguments)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverDirectory);
        ArgumentNullException.ThrowIfNull(arguments);

        string stableServerDir = SafeFileSystem.ResolveStableDirectory(serverDirectory);
        return ValidateLaunchReferences(stableServerDir, arguments, requireExists: true);
    }

    /// <summary>檢查 <c>-jar</c> 與 <c>@argfile</c> 引用位於伺服器目錄內，並掃描引數檔內容；<paramref name="requireExists"/> 為 false 時允許引用檔尚不存在</summary>
    private static bool ValidateLaunchReferences(string stableServerDir, IReadOnlyList<string> arguments, bool requireExists)
    {
        for (int i = 0; i < arguments.Count; i++)
        {
            string arg = arguments[i];
            string? targetRelativePath = null;
            bool isArgumentFile = false;

            if (arg.StartsWith('@') && arg.Length > 1)
            {
                targetRelativePath = arg[1..].Trim('"');
                isArgumentFile = true;
            }
            else if (string.Equals(arg, "-jar", StringComparison.OrdinalIgnoreCase) && i + 1 < arguments.Count)
            {
                targetRelativePath = arguments[++i].Trim('"');
            }

            if (string.IsNullOrWhiteSpace(targetRelativePath))
            {
                continue;
            }

            // %~dp0 展開為腳本所在目錄（含結尾反斜線），即伺服器目錄
            if (targetRelativePath.StartsWith(ScriptDirectoryToken, StringComparison.OrdinalIgnoreCase))
            {
                targetRelativePath = targetRelativePath[ScriptDirectoryToken.Length..];
            }

            string targetFullPath;
            try
            {
                targetFullPath = Path.GetFullPath(targetRelativePath, stableServerDir);
            }
            catch (Exception ex) when (ex is ArgumentException or NotSupportedException or PathTooLongException)
            {
                Logger.Warning(ex, "啟動參數引用之檔案路徑無效: {Target}", targetRelativePath);
                return false;
            }

            if (!SafeFileSystem.IsPathWithin(stableServerDir, targetFullPath, strict: false))
            {
                Logger.Warning("啟動參數引用之檔案路徑超出邊界: {Target} (伺服器目錄: {ServerDir})", targetFullPath, stableServerDir);
                return false;
            }

            if (SafeFileSystem.IsReparsePoint(targetFullPath))
            {
                Logger.Warning("啟動參數引用之檔案為 Reparse Point: {Target}", targetFullPath);
                return false;
            }

            if (!SafeFileSystem.FileExists(targetFullPath))
            {
                if (requireExists)
                {
                    Logger.Warning("啟動參數引用之檔案不存在: {Target}", targetFullPath);
                    return false;
                }

                continue;
            }

            if (isArgumentFile && !IsArgumentFileSafe(targetFullPath))
            {
                return false;
            }
        }

        return true;
    }

    /// <summary>java 會展開引數檔內容為參數，須同樣排除可執行外部命令的選項</summary>
    private static bool IsArgumentFileSafe(string argumentFilePath)
    {
        try
        {
            foreach (string rawLine in SafeFileSystem.ReadAllLines(argumentFilePath, Encoding.UTF8, MaxArgumentFileBytes))
            {
                ReadOnlySpan<char> line = rawLine.AsSpan().Trim();
                if (line.IsEmpty || line[0] == '#')
                {
                    continue;
                }

                foreach (string token in JvmOptionPolicy.NormalizeJvmArgs(line.ToString()))
                {
                    if (JvmOptionPolicy.IsCommandExecutionOption(token))
                    {
                        Logger.Warning("引數檔包含不允許的 JVM 選項: {Path}: {Option}", argumentFilePath, token);
                        return false;
                    }
                }
            }

            return true;
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or InvalidDataException or ArgumentException or NotSupportedException)
        {
            Logger.Warning(ex, "讀取引數檔失敗: {Path}", argumentFilePath);
            return false;
        }
    }
}
