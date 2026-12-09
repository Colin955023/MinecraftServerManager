using MinecraftServerManager.Infrastructure.Mods;

namespace MinecraftServerManager.UnitTests.Mods;

public sealed class ModrinthBatchExecutorTests
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ModrinthBatchExecutorTests));

    [Fact]
    public async Task ExecuteAsync_SplitsInto50ItemChunksAndCountsFailures()
    {
        var chunkSizes = new List<int>();
        int callIndex = 0;

        int failedBatches = await ModrinthBatchExecutor.ExecuteAsync(
            Enumerable.Range(1, 120),
            (chunk, _) =>
            {
                chunkSizes.Add(chunk.Length);
                int current = callIndex++;
                if (current == 1)
                {
                    return Task.FromResult(false);
                }

                if (current == 2)
                {
                    throw new InvalidOperationException("模擬單批例外");
                }

                return Task.FromResult(true);
            },
            Logger,
            "批次測試失敗",
            TestContext.Current.CancellationToken);

        Assert.Equal([50, 50, 20], chunkSizes);
        Assert.Equal(2, failedBatches);
    }
}
