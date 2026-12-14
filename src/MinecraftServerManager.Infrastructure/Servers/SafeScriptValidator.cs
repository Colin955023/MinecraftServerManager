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

            if (isArgumentFile && !IsArgumentFileSafe(stableServerDir, targetFullPath))
            {
                return false;
            }
        }

        return true;
    }

    /// <summary>java 會展開引數檔內容為參數，須依 JEP 293 詞法解析、排除可執行外部命令的選項，並驗證路徑選項皆位於伺服器目錄內</summary>
    private static bool IsArgumentFileSafe(string stableServerDir, string argumentFilePath)
    {
        try
        {
            string content = SafeFileSystem.ReadAllText(argumentFilePath, Encoding.UTF8, MaxArgumentFileBytes);
            if (!TryTokenizeJavaArgumentFile(content, out List<string> tokens))
            {
                Logger.Warning("引數檔語法無效或含未閉合引號／非法控制字元: {Path}", argumentFilePath);
                return false;
            }

            for (int i = 0; i < tokens.Count; i++)
            {
                string token = tokens[i];
                if (JvmOptionPolicy.IsCommandExecutionOption(token))
                {
                    Logger.Warning("引數檔包含不允許的 JVM 選項: {Path}: {Option}", argumentFilePath, token);
                    return false;
                }

                // 拒絕嵌套引數檔，避免透過多層展開繞過邊界檢驗
                if (token.StartsWith('@') && token.Length > 1)
                {
                    Logger.Warning("引數檔不允許嵌套引用其他引數檔: {Path}: {Option}", argumentFilePath, token);
                    return false;
                }

                if (string.Equals(token, "-jar", StringComparison.OrdinalIgnoreCase))
                {
                    if (i + 1 >= tokens.Count || !IsArgumentPathWithinServer(stableServerDir, tokens[++i], allowWildcard: false))
                    {
                        Logger.Warning("引數檔之 -jar 路徑無效或超出伺服器目錄邊界: {Path}", argumentFilePath);
                        return false;
                    }

                    continue;
                }

                if (TryExtractPathListOptionValue(tokens, ref i, out string? pathList))
                {
                    if (pathList is null || !ArePathListEntriesWithinServer(stableServerDir, pathList))
                    {
                        Logger.Warning("引數檔之類別／模組路徑無效或超出伺服器目錄邊界: {Path}: {Option}", argumentFilePath, token);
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

    private static bool TryExtractPathListOptionValue(List<string> tokens, ref int index, out string? pathList)
    {
        string token = tokens[index];
        if (string.Equals(token, "-cp", StringComparison.OrdinalIgnoreCase)
            || string.Equals(token, "-classpath", StringComparison.OrdinalIgnoreCase)
            || string.Equals(token, "--class-path", StringComparison.OrdinalIgnoreCase)
            || string.Equals(token, "-p", StringComparison.OrdinalIgnoreCase)
            || string.Equals(token, "--module-path", StringComparison.OrdinalIgnoreCase))
        {
            pathList = index + 1 < tokens.Count ? tokens[++index] : null;
            return true;
        }

        if (TryTrimOptionPrefix(token, "--class-path=", out pathList)
            || TryTrimOptionPrefix(token, "--module-path=", out pathList)
            || TryTrimOptionPrefix(token, "-cp=", out pathList)
            || TryTrimOptionPrefix(token, "-classpath=", out pathList)
            || TryTrimOptionPrefix(token, "-p=", out pathList))
        {
            return true;
        }

        pathList = null;
        return false;
    }

    private static bool TryTrimOptionPrefix(string token, string prefix, out string? value)
    {
        if (token.StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
        {
            value = token[prefix.Length..];
            return true;
        }

        value = null;
        return false;
    }

    private static bool ArePathListEntriesWithinServer(string stableServerDir, string rawPathList)
    {
        if (string.IsNullOrWhiteSpace(rawPathList))
        {
            return false;
        }

        string[] entries = rawPathList.Split(';', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
        if (entries.Length == 0)
        {
            return false;
        }

        foreach (string entry in entries)
        {
            if (!IsArgumentPathWithinServer(stableServerDir, entry, allowWildcard: true))
            {
                return false;
            }
        }

        return true;
    }

    private static bool IsArgumentPathWithinServer(string stableServerDir, string rawTarget, bool allowWildcard)
    {
        string target = rawTarget.Trim().Trim('"');
        if (string.IsNullOrEmpty(target)
            || target.StartsWith(@"\\", StringComparison.Ordinal)
            || target.StartsWith("//", StringComparison.Ordinal))
        {
            return false;
        }

        if (allowWildcard)
        {
            if (target == "*")
            {
                return true;
            }

            if (target.EndsWith(@"\*", StringComparison.Ordinal) || target.EndsWith("/*", StringComparison.Ordinal))
            {
                target = target[..^2];
            }
        }

        if (target.StartsWith(ScriptDirectoryToken, StringComparison.OrdinalIgnoreCase))
        {
            target = target[ScriptDirectoryToken.Length..];
        }

        string fullPath;
        try
        {
            fullPath = Path.GetFullPath(target, stableServerDir);
        }
        catch (Exception ex) when (ex is ArgumentException or NotSupportedException or PathTooLongException)
        {
            Logger.Warning(ex, "引數檔引用之檔案路徑無效: {Target}", target);
            return false;
        }

        return SafeFileSystem.IsPathWithin(stableServerDir, fullPath, strict: false)
            && !SafeFileSystem.IsReparsePoint(fullPath);
    }

    /// <summary>依 OpenJDK JEP 293 (@argfile / libjli/args.c) 規則解析引數檔，還原引號內反斜線逸出與跨行續行；未閉合引號回傳 false</summary>
    internal static bool TryTokenizeJavaArgumentFile(string content, out List<string> tokens)
    {
        tokens = [];
        if (string.IsNullOrEmpty(content))
        {
            return true;
        }

        var current = new StringBuilder();
        bool inToken = false;
        char quote = '\0';

        for (int i = 0; i < content.Length; i++)
        {
            char c = content[i];

            // 拒絕非標準空白之 C0 控制字元（含 \0、\v 0x0B），避免不同 JDK 實作詞法解析脫鉤
            if (c is < (char)0x20 and not ('\t' or '\r' or '\n' or '\f'))
            {
                tokens.Clear();
                return false;
            }

            if (quote != '\0')
            {
                if (c == quote)
                {
                    quote = '\0';
                    continue;
                }

                if (c == '\\')
                {
                    if (i + 1 >= content.Length)
                    {
                        tokens.Clear();
                        return false;
                    }

                    char next = content[++i];
                    switch (next)
                    {
                        case 'n':
                            current.Append('\n');
                            break;
                        case 'r':
                            current.Append('\r');
                            break;
                        case 't':
                            current.Append('\t');
                            break;
                        case 'f':
                            current.Append('\f');
                            break;
                        case '\r':
                            if (i + 1 < content.Length && content[i + 1] == '\n')
                            {
                                i++;
                            }

                            SkipLeadingHorizontalWhitespace(content, ref i);
                            break;
                        case '\n':
                            SkipLeadingHorizontalWhitespace(content, ref i);
                            break;
                        default:
                            current.Append(next);
                            break;
                    }

                    continue;
                }

                // 依 JEP 293，未經行尾反斜線續行的換行會直接結束引號；採 Fail-closed 拒絕避免與 java.exe 脫鉤
                if (c is '\r' or '\n')
                {
                    tokens.Clear();
                    return false;
                }

                current.Append(c);
                continue;
            }

            if (c is ' ' or '\t' or '\r' or '\n' or '\f')
            {
                if (inToken)
                {
                    tokens.Add(current.ToString());
                    current.Clear();
                    inToken = false;
                }

                continue;
            }

            // 引號外且位於權杖起始處的 # 視為整行註解
            if (c == '#' && !inToken)
            {
                while (i + 1 < content.Length && content[i + 1] is not ('\r' or '\n'))
                {
                    i++;
                }

                continue;
            }

            if (c is '"' or '\'')
            {
                quote = c;
                inToken = true;
                continue;
            }

            current.Append(c);
            inToken = true;
        }

        if (quote != '\0')
        {
            tokens.Clear();
            return false;
        }

        if (inToken)
        {
            tokens.Add(current.ToString());
        }

        return true;
    }

    private static void SkipLeadingHorizontalWhitespace(string content, ref int index)
    {
        while (index + 1 < content.Length && content[index + 1] is ' ' or '\t')
        {
            index++;
        }
    }
}
