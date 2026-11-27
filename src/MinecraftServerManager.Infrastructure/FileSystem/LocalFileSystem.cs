using MinecraftServerManager.Core.Ports;

namespace MinecraftServerManager.Infrastructure.FileSystem;

/// <summary>以背景執行緒執行之呈現層檔案系統操作</summary>
public sealed class LocalFileSystem : ILocalFileSystem
{
    public Task<bool> FileExistsAsync(string? path, CancellationToken cancellationToken = default) =>
        string.IsNullOrWhiteSpace(path)
            ? Task.FromResult(false)
            : Task.Run(() => SafeFileSystem.FileExists(path), cancellationToken);

    public Task<bool> DirectoryExistsAsync(string? path, CancellationToken cancellationToken = default) =>
        string.IsNullOrWhiteSpace(path)
            ? Task.FromResult(false)
            : Task.Run(() => SafeFileSystem.DirectoryExists(path), cancellationToken);

    public Task CreateDirectoryAsync(string path, CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(path);
        return Task.Run(() => SafeFileSystem.CreateDirectory(path), cancellationToken);
    }

    public Task<DateTimeOffset?> GetDirectoryLastWriteTimeAsync(string path, CancellationToken cancellationToken = default) =>
        string.IsNullOrWhiteSpace(path)
            ? Task.FromResult<DateTimeOffset?>(null)
            : Task.Run(
                () => SafeFileSystem.TryGetDirectoryLastWriteTime(path),
                cancellationToken);

    public Task<string?> GetLatestFilePathAsync(string? directoryPath, CancellationToken cancellationToken = default) =>
        string.IsNullOrWhiteSpace(directoryPath)
            ? Task.FromResult<string?>(null)
            : Task.Run(() => FindLatestFilePath(directoryPath), cancellationToken);

    private static string? FindLatestFilePath(string directoryPath)
    {
        if (!SafeFileSystem.DirectoryExists(directoryPath))
        {
            return null;
        }

        try
        {
            string? latestPath = null;
            DateTime latestWriteTimeUtc = DateTime.MinValue;
            foreach (var entry in SafeFileSystem.ListBoundedDirectory(directoryPath, rejectReparse: false))
            {
                if (entry.IsDirectory)
                {
                    continue;
                }

                if (latestPath is null
                    || entry.LastWriteTimeUtc > latestWriteTimeUtc
                    || (entry.LastWriteTimeUtc == latestWriteTimeUtc && StringComparer.OrdinalIgnoreCase.Compare(entry.FullPath, latestPath) > 0))
                {
                    latestWriteTimeUtc = entry.LastWriteTimeUtc;
                    latestPath = entry.FullPath;
                }
            }

            return latestPath;
        }
        catch (Exception ex) when (ex is SafeFileSystemException or IOException or UnauthorizedAccessException)
        {
            return null;
        }
    }
}
