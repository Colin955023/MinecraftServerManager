using MinecraftServerManager.Presentation.Collections;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class ConsoleLogStreamModelTests
{
    [Fact]
    public void PostAndFlushPending_RespectsWatermarksAndFilters()
    {
        var displayed = new BulkObservableCollection<ConsoleLogEntry>();
        var model = new ConsoleLogStreamModel(displayed, highWatermark: 5, lowWatermark: 3);

        for (int i = 1; i <= 7; i++)
        {
            string level = i % 2 == 0 ? "WARN" : "INFO";
            model.Post(ConsoleLogEntry.Parse($"[12:00:00] [Server thread/{level}]: message {i}"));
        }

        Assert.True(model.FlushPending());
        Assert.Equal(0, model.PendingCount);
        Assert.Equal(3, model.TotalCount);
        Assert.Equal(3, displayed.Count);
        Assert.Contains("message 7", displayed[^1].Text);

        model.SetFilter("警告", "message 6");
        var filtered = Assert.Single(displayed);
        Assert.Contains("message 6", filtered.Text);
    }

    [Fact]
    public void PrependHistory_MergesBeforeCurrentLogsAndExports()
    {
        var displayed = new BulkObservableCollection<ConsoleLogEntry>();
        var model = new ConsoleLogStreamModel(displayed, highWatermark: 10, lowWatermark: 6);
        model.Post(ConsoleLogEntry.Parse("[12:00:02] [Server thread/INFO]: current"));
        model.FlushPending();

        model.PrependHistory(["[12:00:00] [Server thread/INFO]: old-1", "[12:00:01] [Server thread/INFO]: old-2"]);

        Assert.Equal(3, model.TotalCount);
        Assert.Contains("old-1", displayed[0].Text);
        Assert.Contains("current", displayed[2].Text);
        Assert.Contains("old-2", model.ExportAllText());

        model.Clear();
        Assert.Equal(0, model.TotalCount);
        Assert.Empty(displayed);
        Assert.Equal(string.Empty, model.ExportAllText());
    }
}
