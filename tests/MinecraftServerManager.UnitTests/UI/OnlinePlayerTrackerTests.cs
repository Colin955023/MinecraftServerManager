using MinecraftServerManager.Presentation.Collections;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class OnlinePlayerTrackerTests
{
    [Fact]
    public void ParseAndApply_JoinLeaveAndPlayerList_TracksCaseInsensitively()
    {
        var players = new BulkObservableCollection<string>();
        var tracker = new OnlinePlayerTracker(players);

        var joinEvt = OnlinePlayerTracker.Parse("[12:00:00] [Server thread/INFO]: Steve joined the game");
        Assert.NotNull(joinEvt);
        Assert.Equal("1 / 20", tracker.Apply(joinEvt.Value));
        Assert.Single(players);

        // 重複加入忽略（不分大小寫）
        var dupJoin = OnlinePlayerTracker.Parse("[12:00:01] [Server thread/INFO]: steve joined the game");
        Assert.NotNull(dupJoin);
        Assert.Null(tracker.Apply(dupJoin.Value));
        Assert.Single(players);

        var listEvt = OnlinePlayerTracker.Parse("[12:00:02] [Server thread/INFO]: There are 2 of a max of 40 players online: Steve, Alex");
        Assert.NotNull(listEvt);
        Assert.Equal("2 / 40", tracker.Apply(listEvt.Value));
        Assert.Equal(["Steve", "Alex"], players);

        var leaveEvt = OnlinePlayerTracker.Parse("[12:00:03] [Server thread/INFO]: STEVE left the game");
        Assert.NotNull(leaveEvt);
        Assert.Equal("1 / 40", tracker.Apply(leaveEvt.Value));
        Assert.Equal(["Alex"], players);

        Assert.Equal("0 / 40", tracker.Clear());
        Assert.Empty(players);
    }
}
