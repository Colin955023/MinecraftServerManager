using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Servers;

public sealed class ServerPlayerConfigStore : IServerPlayerConfigStore
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ServerPlayerConfigStore));
    private const string OpsFileName = ServerDefaults.OpsFileName;
    private const string WhitelistFileName = ServerDefaults.WhitelistFileName;
    private const string BannedPlayersFileName = ServerDefaults.BannedPlayersFileName;
    private const string BannedIpsFileName = ServerDefaults.BannedIpsFileName;
    private const string UserCacheFileName = ServerDefaults.UserCacheFileName;

    public async Task<ServerPlayerConfigBundle> LoadBundleAsync(string serverPath, CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverPath);
        cancellationToken.ThrowIfCancellationRequested();

        return await Task.Run(() =>
        {
            var userCache = ReadJsonFile<ServerUserCacheEntry>(serverPath, UserCacheFileName, requiredForEditing: false);
            var ops = ReadJsonFile<ServerOperatorEntry>(serverPath, OpsFileName, requiredForEditing: true);
            var whitelist = ReadJsonFile<ServerWhitelistEntry>(serverPath, WhitelistFileName, requiredForEditing: true);
            var bannedPlayers = ReadJsonFile<ServerBannedPlayerEntry>(serverPath, BannedPlayersFileName, requiredForEditing: true);
            var bannedIps = ReadJsonFile<ServerBannedIpEntry>(serverPath, BannedIpsFileName, requiredForEditing: true);

            return new ServerPlayerConfigBundle(
                UserCache: userCache,
                Operators: ops,
                Whitelist: whitelist,
                BannedPlayers: bannedPlayers,
                BannedIps: bannedIps);
        }, cancellationToken).ConfigureAwait(false);
    }

    public async Task SaveBundleAsync(string serverPath, ServerPlayerConfigBundle bundle, CancellationToken cancellationToken = default)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(serverPath);
        ArgumentNullException.ThrowIfNull(bundle);
        cancellationToken.ThrowIfCancellationRequested();

        await Task.Run(() =>
        {
            WriteJsonFile(serverPath, OpsFileName, bundle.Operators);
            WriteJsonFile(serverPath, WhitelistFileName, bundle.Whitelist);
            WriteJsonFile(serverPath, BannedPlayersFileName, bundle.BannedPlayers);
            WriteJsonFile(serverPath, BannedIpsFileName, bundle.BannedIps);
        }, cancellationToken).ConfigureAwait(false);
    }

    private static List<T> ReadJsonFile<T>(string serverPath, string fileName, bool requiredForEditing)
    {
        string targetPath = Path.Combine(serverPath, fileName);
        try
        {
            if (!SafeFileSystem.FileExists(targetPath) && !SafeFileSystem.IsConfirmedReparsePoint(targetPath))
            {
                return [];
            }

            byte[]? bytes = SafeFileSystem.ReadRegularFile(targetPath, JsonCodec.DefaultMaxBytes);
            if (bytes is null)
            {
                if (requiredForEditing)
                {
                    throw new IOException($"無法讀取玩家設定檔「{fileName}」（檔案過大、為符號連結或無存取權限）");
                }

                Logger.Warning("無法讀取唯讀玩家快取檔 {FileName}，已降級為空清單", fileName);
                return [];
            }

            if (bytes.Length == 0)
            {
                return [];
            }

            var items = JsonCodec.Deserialize<List<T>>(bytes);
            if (items is null)
            {
                Logger.Warning("伺服器玩家設定檔內容無法解析，已另存為 .bad: {FileName}", fileName);
                SafeFileSystem.TryPreserveCorruptFile(targetPath, Logger);
                if (requiredForEditing)
                {
                    throw new InvalidDataException($"玩家設定檔 {fileName} 格式損毀，已另存為 .bad，請檢查後再管理名單");
                }

                return [];
            }

            return items;
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            if (ex is InvalidDataException || (ex is IOException && requiredForEditing))
            {
                throw;
            }

            Logger.Warning(ex, "讀取伺服器玩家設定檔失敗: {FileName}", fileName);
            if (requiredForEditing)
            {
                throw new IOException($"無法讀取玩家設定檔「{fileName}」：{ex.Message}", ex);
            }

            return [];
        }
    }

    private static void WriteJsonFile<T>(string serverPath, string fileName, IReadOnlyList<T> items)
    {
        string targetPath = Path.Combine(serverPath, fileName);
        var list = items is List<T> concreteList ? concreteList : [.. items];
        AtomicFileWriter.WriteJsonOrThrow(targetPath, list, indented: true);
    }
}
