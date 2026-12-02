using MinecraftServerManager.Infrastructure.Logging;

namespace MinecraftServerManager.Infrastructure.Mods;

/// <summary>Modrinth API 批次分塊執行器：依單次上限分批送出並統計失敗批數</summary>
internal static class ModrinthBatchExecutor
{
    /// <summary>Modrinth 批次查詢單次上限</summary>
    internal const int MaxBatchSize = 50;

    /// <summary>依 <see cref="MaxBatchSize"/> 分批執行批次非同步查詢並處理例外；回傳失敗的批次數</summary>
    public static async Task<int> ExecuteAsync<TItem>(
        IEnumerable<TItem> items,
        Func<TItem[], CancellationToken, Task<bool>> processBatchAsync,
        ComponentLogger logger,
        string warningMessage,
        CancellationToken cancellationToken)
    {
        ArgumentNullException.ThrowIfNull(items);
        ArgumentNullException.ThrowIfNull(processBatchAsync);
        ArgumentNullException.ThrowIfNull(logger);

        int failedBatches = 0;
        foreach (TItem[] chunk in items.Chunk(MaxBatchSize))
        {
            cancellationToken.ThrowIfCancellationRequested();
            try
            {
                if (!await processBatchAsync(chunk, cancellationToken).ConfigureAwait(false))
                {
                    failedBatches++;
                }
            }
            catch (Exception ex) when (ex is not OperationCanceledException)
            {
                logger.Warning(ex, warningMessage);
                failedBatches++;
            }
        }

        return failedBatches;
    }
}
