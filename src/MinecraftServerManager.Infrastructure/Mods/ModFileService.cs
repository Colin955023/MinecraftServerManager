using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.FileSystem;

namespace MinecraftServerManager.Infrastructure.Mods;

/// <summary>呈現層模組／外掛檔案輔助服務：路徑解析、暫存清理與官方來源判定</summary>
public sealed class ModFileService : IModFileService
{
    public bool IsOfficialModrinthSource(string? url) => ModDownloadInstaller.IsOfficialModrinthSource(url);

    public Task CleanupStagingDirectoryAsync(
        string serverPath,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default)
    {
        if (string.IsNullOrWhiteSpace(serverPath))
        {
            return Task.CompletedTask;
        }

        return Task.Run(() => ModDownloadInstaller.CleanupStagingDirectory(ResolveTargetDirectory(serverPath, loader)), cancellationToken);
    }

    public Task<string> EnsureModsDirectoryAsync(
        string serverPath,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverPath);
        return Task.Run(() => SafeFileSystem.CreateDirectory(ResolveTargetDirectory(serverPath, loader)), cancellationToken);
    }

    public Task<string> ResolveModFilePathAsync(
        string serverPath,
        string fileName,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverPath);
        return Task.Run(() => ResolveModFilePath(serverPath, fileName, loader), cancellationToken);
    }

    public Task DeleteModFileVariantsAsync(
        string serverPath,
        string fileName,
        LoaderKind loader = LoaderKind.Unknown,
        CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverPath);
        ArgumentException.ThrowIfNullOrWhiteSpace(fileName);
        return Task.Run(() => DeleteModFileVariants(serverPath, fileName, loader), cancellationToken);
    }

    private static string ResolveTargetDirectory(string serverPath, LoaderKind loader) =>
        Path.Combine(serverPath, ServerDefaults.GetModsOrPluginsDirectoryName(loader));

    private static string ResolveModFilePath(string serverPath, string fileName, LoaderKind loader)
    {
        string targetDir = ResolveTargetDirectory(serverPath, loader);
        if (!ModFileVariants.TryGetPaths(targetDir, fileName, out string? enabledPath, out string? disabledPath))
        {
            return targetDir;
        }

        return SafeFileSystem.FileExists(enabledPath) ? enabledPath
            : SafeFileSystem.FileExists(disabledPath) ? disabledPath
            : targetDir;
    }

    private static void DeleteModFileVariants(string serverPath, string fileName, LoaderKind loader)
    {
        string targetPath = ResolveTargetDirectory(serverPath, loader);
        if (!SafeFileSystem.DirectoryExists(targetPath))
        {
            return;
        }

        string stableDir = SafeFileSystem.ResolveStableDirectory(targetPath);
        if (ModFileVariants.TryGetPaths(stableDir, fileName, out string? enabledPath, out string? disabledPath))
        {
            ModFileVariants.DeleteVariants(stableDir, enabledPath, disabledPath);
        }
    }
}
