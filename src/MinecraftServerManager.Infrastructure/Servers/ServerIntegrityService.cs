using System.IO.Compression;
using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Logging;

namespace MinecraftServerManager.Infrastructure.Servers;

public sealed class ServerIntegrityService : IServerIntegrityService
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ServerIntegrityService));
    private static readonly string[] EmptyList = [];
    private static readonly string[] DirectoryNotFoundMissingList = ["伺服器目錄不存在"];
    private static readonly string[] ArchiveNotFoundMissingList = ["備份壓縮檔不存在"];
    private static readonly string[] ArchiveInvalidMissingList = ["備份壓縮檔損毀或格式無效"];
    private static readonly string[] UnexpectedErrorMissingList = ["未預期的檔案系統錯誤"];

    public Task<ServerIntegrityResult> CheckImportantFilesAsync(string serverPath, LoaderKind loader, CancellationToken cancellationToken = default) =>
        Task.Run(() => CheckImportantFiles(serverPath, loader), cancellationToken);

    public Task<ServerIntegrityResult> CheckArchiveImportantFilesAsync(string archivePath, LoaderKind loader, CancellationToken cancellationToken = default) =>
        Task.Run(() => CheckArchiveImportantFiles(archivePath, loader), cancellationToken);

    private static ServerIntegrityResult CheckImportantFiles(string serverPath, LoaderKind loader)
    {
        if (string.IsNullOrWhiteSpace(serverPath) || !SafeFileSystem.DirectoryExists(serverPath))
        {
            return new ServerIntegrityResult(true, DirectoryNotFoundMissingList);
        }

        try
        {
            return CheckStructure(new DirectoryProbe(serverPath), loader);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "檢查伺服器完整性時發生非預期例外: {Path}", serverPath);
            return new ServerIntegrityResult(true, UnexpectedErrorMissingList);
        }
    }

    private static ServerIntegrityResult CheckArchiveImportantFiles(string archivePath, LoaderKind loader)
    {
        if (string.IsNullOrWhiteSpace(archivePath) || !SafeFileSystem.FileExists(archivePath))
        {
            return new ServerIntegrityResult(true, ArchiveNotFoundMissingList);
        }

        try
        {
            using ZipArchive archive = SafeZipArchive.OpenReadForMetadata(archivePath);
            return CheckStructure(new ArchiveProbe(archive), loader);
        }
        catch (Exception ex) when (ex is SafeArchiveException or InvalidDataException)
        {
            Logger.Warning(ex, "檢查備份壓縮檔結構失敗: {Path}", archivePath);
            return new ServerIntegrityResult(true, ArchiveInvalidMissingList);
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "檢查備份壓縮檔完整性時發生非預期例外: {Path}", archivePath);
            return new ServerIntegrityResult(true, UnexpectedErrorMissingList);
        }
    }

    private static ServerIntegrityResult CheckStructure(IIntegrityProbe probe, LoaderKind loader)
    {
        var missing = new List<string>();
        switch (loader)
        {
            case LoaderKind.Paper:
                {
                    IReadOnlyList<string> topFiles = probe.GetTopLevelNonEmptyFileNames();
                    bool hasPaper = topFiles.Any(static f =>
                        ModHelpers.IsJarFileName(f) &&
                        (LoaderLayout.IsPaperJarName(f) || string.Equals(f, ServerDefaults.ServerJarFileName, StringComparison.OrdinalIgnoreCase)));
                    if (!hasPaper)
                    {
                        missing.Add($"{LoaderLayout.For(LoaderKind.Paper).LaunchJarPrefix}.jar");
                    }

                    CheckConditionalBundlerLibraries(probe, missing);
                    break;
                }

            case LoaderKind.Vanilla:
                {
                    IReadOnlyList<string> topFiles = probe.GetTopLevelNonEmptyFileNames();
                    if (!topFiles.Any(static f => ModHelpers.IsJarFileName(f) && LoaderLayout.IsVanillaServerJarName(f)))
                    {
                        missing.Add(ServerDefaults.ServerJarFileName);
                    }

                    CheckConditionalBundlerLibraries(probe, missing);
                    break;
                }

            // Fabric 與 Quilt 皆由啟動器 JAR 搭配原版 server.jar 與 libraries/ 啟動
            case LoaderKind.Fabric:
            case LoaderKind.Quilt:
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

                    CheckLoaderLibraryJars(probe, layout, missing);
                    break;
                }

            case LoaderKind.NeoForge:
                CheckModernForgeLike(probe, LoaderKind.NeoForge, missing);
                break;

            case LoaderKind.Forge:
                CheckForge(probe, missing);
                break;

            default:
                CheckUnknownLoader(probe, missing);
                break;
        }

        if (!probe.HasNonEmptyFile(ServerDefaults.EulaFileName))
        {
            missing.Add(ServerDefaults.EulaFileName);
        }

        return missing.Count == 0
            ? new ServerIntegrityResult(false, EmptyList)
            : new ServerIntegrityResult(true, missing);
    }

    private static void CheckForge(IIntegrityProbe probe, List<string> missing)
    {
        var layout = LoaderLayout.For(LoaderKind.Forge);
        IReadOnlyList<string> topFiles = probe.GetTopLevelNonEmptyFileNames();
        bool hasShimJar = topFiles.Any(f => ModHelpers.IsJarFileName(f) && layout.IsLaunchJarName(f) && LoaderLayout.IsShimJar(f));
        bool hasLegacyForgeJar = topFiles.Any(f => ModHelpers.IsJarFileName(f) && layout.IsLaunchJarName(f) && !LoaderLayout.IsShimJar(f));
        bool hasWinArgs = probe.HasAnyNonEmptyFileInSubtree(layout.LibraryRelativePath, IsWinArgsFileName);

        // 1.17+ 現代 Forge（含 1.20.3+／26.x 的 -shim.jar 配置）一律須驗證腳本、user_jvm_args.txt、libraries 與 win_args.txt
        if (!hasLegacyForgeJar || hasShimJar || hasWinArgs)
        {
            CheckModernForgeLike(probe, LoaderKind.Forge, missing);
            return;
        }

        // 舊版 Forge（<= 1.16.5）除了 forge*.jar 外，仍須具備原版基底 JAR 與 libraries/*.jar
        if (!topFiles.Any(static f => ModHelpers.IsJarFileName(f) && LoaderLayout.IsVanillaServerJarName(f)))
        {
            missing.Add(ServerDefaults.ServerJarFileName);
        }

        CheckLibrariesDirectory(probe, missing);
    }

    private static void CheckUnknownLoader(IIntegrityProbe probe, List<string> missing)
    {
        IReadOnlyList<string> topFiles = probe.GetTopLevelNonEmptyFileNames();
        bool hasRunnableRootJar = topFiles.Any(static f =>
            ModHelpers.IsJarFileName(f) && !LoaderLayout.IsInstallerJar(f) && !LoaderLayout.IsShimJar(f));
        bool hasWinArgs = probe.HasAnyNonEmptyFileInSubtree(ServerDefaults.LibrariesDirectoryName, IsWinArgsFileName);

        if (hasWinArgs)
        {
            if (!HasRunScript(probe))
            {
                missing.Add($"{ServerDefaults.StartServerBatFileName} / {ServerDefaults.RunBatFileName}");
            }

            if (!probe.HasNonEmptyFile(ServerDefaults.UserJvmArgsFileName))
            {
                missing.Add(ServerDefaults.UserJvmArgsFileName);
            }

            CheckLibrariesDirectory(probe, missing);
            return;
        }

        if (hasRunnableRootJar)
        {
            CheckConditionalBundlerLibraries(probe, missing);
            return;
        }

        missing.Add(ServerDefaults.ServerJarFileName);
        if (probe.DirectoryExists(ServerDefaults.LibrariesDirectoryName))
        {
            CheckLibrariesDirectory(probe, missing);
        }
    }

    /// <summary>檢查 Windows 啟動腳本、user_jvm_args.txt、函式庫 JAR 與 win_args.txt</summary>
    private static void CheckModernForgeLike(IIntegrityProbe probe, LoaderKind loader, List<string> missing)
    {
        if (!HasRunScript(probe))
        {
            missing.Add($"{ServerDefaults.StartServerBatFileName} / {ServerDefaults.RunBatFileName}");
        }

        if (!probe.HasNonEmptyFile(ServerDefaults.UserJvmArgsFileName))
        {
            missing.Add(ServerDefaults.UserJvmArgsFileName);
        }

        var layout = LoaderLayout.For(loader);
        CheckLoaderLibraryJars(probe, layout, missing);
        if (!probe.HasAnyNonEmptyFileInSubtree(layout.LibraryRelativePath, IsWinArgsFileName))
        {
            missing.Add(ServerDefaults.WinArgsFileName);
        }
    }

    private static void CheckLoaderLibraryJars(IIntegrityProbe probe, LoaderLayout layout, List<string> missing)
    {
        if (!CheckLibrariesDirectory(probe, missing))
        {
            return;
        }

        if (!probe.HasAnyNonEmptyFileInSubtree(layout.LibraryRelativePath, static f => ModHelpers.IsJarFileName(f)))
        {
            missing.Add(layout.LibraryRelativePath);
        }
    }

    private static void CheckConditionalBundlerLibraries(IIntegrityProbe probe, List<string> missing)
    {
        // Paper 1.18+ 與原版 1.18+ 初次啟動後會解包出 versions/ 與 libraries/；已解包或存在 libraries/ 時須含有效 JAR
        if (probe.DirectoryExists(ServerDefaults.VersionsDirectoryName) || probe.DirectoryExists(ServerDefaults.LibrariesDirectoryName))
        {
            CheckLibrariesDirectory(probe, missing);
        }
    }

    private static bool CheckLibrariesDirectory(IIntegrityProbe probe, List<string> missing)
    {
        if (probe.HasAnyNonEmptyFileInSubtree(ServerDefaults.LibrariesDirectoryName, static f => ModHelpers.IsJarFileName(f)))
        {
            return true;
        }

        missing.Add(ServerDefaults.LibrariesDirectoryName);
        return false;
    }

    private static bool HasRunScript(IIntegrityProbe probe) =>
        probe.HasNonEmptyFile(ServerDefaults.StartServerBatFileName) ||
        probe.HasNonEmptyFile(ServerDefaults.RunBatFileName);

    private static bool IsWinArgsFileName(string fileName) =>
        string.Equals(fileName, ServerDefaults.WinArgsFileName, StringComparison.OrdinalIgnoreCase);

    private interface IIntegrityProbe
    {
        public bool HasNonEmptyFile(string relativePath);
        public bool DirectoryExists(string relativeDirectory);
        public IReadOnlyList<string> GetTopLevelNonEmptyFileNames();
        public bool HasAnyNonEmptyFileInSubtree(string relativeDirectory, Func<string, bool> fileNamePredicate);
    }

    private sealed class DirectoryProbe(string serverPath) : IIntegrityProbe
    {
        private IReadOnlyList<string>? _topFiles;

        public bool HasNonEmptyFile(string relativePath)
        {
            string fullPath = CombineRelative(serverPath, relativePath);
            return SafeFileSystem.TryGetFileMetadata(fullPath) is { Length: > 0 };
        }

        public bool DirectoryExists(string relativeDirectory) =>
            SafeFileSystem.DirectoryExists(CombineRelative(serverPath, relativeDirectory));

        public IReadOnlyList<string> GetTopLevelNonEmptyFileNames()
        {
            if (_topFiles is not null)
            {
                return _topFiles;
            }

            _topFiles = [.. SafeFileSystem.ListBoundedDirectory(serverPath, rejectReparse: false)
                .Where(static e => !e.IsDirectory && e.Length > 0)
                .Select(static e => Path.GetFileName(e.FullPath))];
            return _topFiles;
        }

        public bool HasAnyNonEmptyFileInSubtree(string relativeDirectory, Func<string, bool> fileNamePredicate)
        {
            string fullDir = CombineRelative(serverPath, relativeDirectory);
            if (!SafeFileSystem.DirectoryExists(fullDir))
            {
                return false;
            }

            try
            {
                return SafeFileSystem.EnumerateBoundedTree(fullDir, rejectReparse: false)
                    .Any(e => !e.IsDirectory && e.Length > 0 && fileNamePredicate(Path.GetFileName(e.FullPath)));
            }
            catch (Exception ex) when (ex is SafeFileSystemException or IOException or UnauthorizedAccessException)
            {
                return false;
            }
        }

        private static string CombineRelative(string root, string relative) =>
            Path.Combine([root, .. relative.Split('/', '\\', StringSplitOptions.RemoveEmptyEntries)]);
    }

    private sealed class ArchiveProbe : IIntegrityProbe
    {
        private readonly List<(string NormalizedPath, long Length)> _files = [];
        private readonly HashSet<string> _directories = new(StringComparer.OrdinalIgnoreCase);
        private IReadOnlyList<string>? _topFiles;

        public ArchiveProbe(ZipArchive archive)
        {
            foreach (ZipArchiveEntry entry in archive.Entries)
            {
                string normalized = entry.FullName.Replace('\\', '/').TrimStart('/');
                if (normalized.Length == 0)
                {
                    continue;
                }

                if (normalized.EndsWith('/'))
                {
                    string dir = normalized.TrimEnd('/');
                    if (dir.Length > 0)
                    {
                        AddDirectoryHierarchy(dir);
                    }

                    continue;
                }

                _files.Add((normalized, entry.Length));
                int lastSlash = normalized.LastIndexOf('/');
                if (lastSlash > 0)
                {
                    AddDirectoryHierarchy(normalized[..lastSlash]);
                }
            }
        }

        public bool HasNonEmptyFile(string relativePath)
        {
            string target = relativePath.Replace('\\', '/').Trim('/');
            return _files.Any(f => f.Length > 0 && string.Equals(f.NormalizedPath, target, StringComparison.OrdinalIgnoreCase));
        }

        public bool DirectoryExists(string relativeDirectory) =>
            _directories.Contains(relativeDirectory.Replace('\\', '/').Trim('/'));

        public IReadOnlyList<string> GetTopLevelNonEmptyFileNames()
        {
            if (_topFiles is not null)
            {
                return _topFiles;
            }

            _topFiles = [.. _files
                .Where(static f => f.Length > 0 && !f.NormalizedPath.Contains('/', StringComparison.Ordinal))
                .Select(static f => f.NormalizedPath)];
            return _topFiles;
        }

        public bool HasAnyNonEmptyFileInSubtree(string relativeDirectory, Func<string, bool> fileNamePredicate)
        {
            string prefix = relativeDirectory.Replace('\\', '/').Trim('/') + "/";
            foreach ((string path, long length) in _files)
            {
                if (length <= 0 || !path.StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
                {
                    continue;
                }

                int slash = path.LastIndexOf('/');
                string fileName = slash >= 0 ? path[(slash + 1)..] : path;
                if (fileNamePredicate(fileName))
                {
                    return true;
                }
            }

            return false;
        }

        private void AddDirectoryHierarchy(string dirPath)
        {
            string current = dirPath;
            while (current.Length > 0 && _directories.Add(current))
            {
                int slash = current.LastIndexOf('/');
                current = slash > 0 ? current[..slash] : string.Empty;
            }
        }
    }
}
