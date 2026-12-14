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

    [Fact]
    public void FlushPending_FilterActiveAndOverHighWatermark_TrimsIncrementally()
    {
        var displayed = new BulkObservableCollection<ConsoleLogEntry>();
        var model = new ConsoleLogStreamModel(displayed, highWatermark: 5, lowWatermark: 3);
        model.SetFilter("警告", string.Empty);

        // 先寫入 4 筆（未超過高水位）：WARN(1), INFO(2), WARN(3), INFO(4)
        model.Post(ConsoleLogEntry.Parse("[12:00:00] [Server thread/WARN]: w1"));
        model.Post(ConsoleLogEntry.Parse("[12:00:01] [Server thread/INFO]: i2"));
        model.Post(ConsoleLogEntry.Parse("[12:00:02] [Server thread/WARN]: w3"));
        model.Post(ConsoleLogEntry.Parse("[12:00:03] [Server thread/INFO]: i4"));
        Assert.True(model.FlushPending());
        Assert.Equal(2, displayed.Count);

        // 再寫入 2 筆（總數 6 > 5，修剪至 3 筆：移除舊前 3 筆 w1/i2/w3，保留 i4 + w5 + i6）
        int eventCount = 0;
        displayed.CollectionChanged += (_, _) => eventCount++;
        model.Post(ConsoleLogEntry.Parse("[12:00:04] [Server thread/WARN]: w5"));
        model.Post(ConsoleLogEntry.Parse("[12:00:05] [Server thread/INFO]: i6"));
        Assert.True(model.FlushPending());

        Assert.Equal(3, model.TotalCount);
        Assert.Equal(1, eventCount);
        var only = Assert.Single(displayed);
        Assert.Contains("w5", only.Text);

        // 繼續寫入不符篩選的 INFO 直到再次超標，且被裁掉項目中亦無符合項（只有 i4/w5/i6 → 加 i7/i8/i9，裁掉前 3 筆含 w5 會觸發 1 次；再加純 INFO 不含 WARN 則 0 次）
        model.Post(ConsoleLogEntry.Parse("[12:00:06] [Server thread/INFO]: i7"));
        model.Post(ConsoleLogEntry.Parse("[12:00:07] [Server thread/INFO]: i8"));
        model.Post(ConsoleLogEntry.Parse("[12:00:08] [Server thread/INFO]: i9"));
        Assert.True(model.FlushPending());
        Assert.Empty(displayed);

        eventCount = 0;
        model.Post(ConsoleLogEntry.Parse("[12:00:09] [Server thread/INFO]: i10"));
        model.Post(ConsoleLogEntry.Parse("[12:00:10] [Server thread/INFO]: i11"));
        model.Post(ConsoleLogEntry.Parse("[12:00:11] [Server thread/INFO]: i12"));
        Assert.True(model.FlushPending());
        Assert.Equal(0, eventCount);
        Assert.Empty(displayed);
    }

    [Fact]
    public void FlushPending_FilterActiveAndSingleBurstExceedsLowWatermark_KeepsLatestMatches()
    {
        var displayed = new BulkObservableCollection<ConsoleLogEntry>();
        var model = new ConsoleLogStreamModel(displayed, highWatermark: 5, lowWatermark: 3);
        model.SetFilter("錯誤", string.Empty);

        model.Post(ConsoleLogEntry.Parse("[12:00:00] [Server thread/ERROR]: old-err"));
        Assert.True(model.FlushPending());
        Assert.Single(displayed);

        // 單批灌入 5 筆（總數 6 > 5，修剪至最新 3 筆：e4, i5, e6）
        model.Post(ConsoleLogEntry.Parse("[12:00:01] [Server thread/ERROR]: e2"));
        model.Post(ConsoleLogEntry.Parse("[12:00:02] [Server thread/INFO]: i3"));
        model.Post(ConsoleLogEntry.Parse("[12:00:03] [Server thread/ERROR]: e4"));
        model.Post(ConsoleLogEntry.Parse("[12:00:04] [Server thread/INFO]: i5"));
        model.Post(ConsoleLogEntry.Parse("[12:00:05] [Server thread/ERROR]: e6"));
        Assert.True(model.FlushPending());

        Assert.Equal(3, model.TotalCount);
        Assert.Equal(2, displayed.Count);
        Assert.Contains("e4", displayed[0].Text);
        Assert.Contains("e6", displayed[1].Text);
    }
}
