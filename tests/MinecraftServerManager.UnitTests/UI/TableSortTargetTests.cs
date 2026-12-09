using System.Collections.ObjectModel;
using System.ComponentModel;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Presentation.Collections;
using MinecraftServerManager.Presentation.Sorting;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class TableSortTargetTests
{
    private sealed record Row(string Name);

    private static readonly SortKeyMap<Row> Keys = new(("Name", static r => r.Name));

    [Fact]
    public void Attach_AfterDetach_ResortsOnAdd()
    {
        var items = new ObservableCollection<Row> { new("b"), new("a") };
        var pending = new Queue<Action>();
        var target = new CollectionSortController<Row>(() => items, Keys, action => Schedule(pending, action));

        target.Sort("Name", ListSortDirection.Ascending);
        target.Detach();
        target.Attach();

        items.Add(new Row("0"));
        DrainAll(pending);

        Assert.Equal(new[] { "0", "a", "b" }, items.Select(r => r.Name).ToArray());
    }

    [Fact]
    public void Detach_ThenAdd_DoesNotScheduleResort()
    {
        var items = new ObservableCollection<Row> { new("b"), new("a") };
        var pending = new Queue<Action>();
        var target = new CollectionSortController<Row>(() => items, Keys, action => Schedule(pending, action));

        target.Sort("Name", ListSortDirection.Ascending);
        target.Detach();

        items.Add(new Row("0"));

        Assert.Empty(pending);
        Assert.Equal(new[] { "a", "b", "0" }, items.Select(r => r.Name).ToArray());
    }

    [Fact]
    public void Attach_WithoutSort_DoesNotSubscribeOrSort()
    {
        var items = new ObservableCollection<Row> { new("b"), new("a") };
        var pending = new Queue<Action>();
        var target = new CollectionSortController<Row>(() => items, Keys, action => Schedule(pending, action));

        target.Attach();
        items.Add(new Row("0"));

        Assert.Empty(pending);
        Assert.Equal(new[] { "b", "a", "0" }, items.Select(r => r.Name).ToArray());
    }

    private static bool Schedule(Queue<Action> pending, Action action)
    {
        pending.Enqueue(action);
        return true;
    }

    private static void DrainAll(Queue<Action> pending)
    {
        while (pending.Count > 0)
        {
            pending.Dequeue()();
        }
    }

    [Fact]
    public void TableSortKeys_AllTables_ResolveSelectorsAndDisplayTexts()
    {
        AssertColumns(TableSortKeys.Servers, new ServerRowItem { Name = "S1", Version = "1.21.4", Loader = "Fabric", Status = "已停止", Size = "10 MB", RawSizeBytes = 10, LastModified = "今天", RawLastModifiedTicks = 100, RelativePath = "S1" },
            ["Name", "Version", "Loader", "Status", "Size", "LastModified", "BackupStatus", "RelativePath"]);

        AssertColumns(TableSortKeys.LocalMods, new LocalModRowItem { IsEnabled = true, Name = "Sodium", Version = "0.6", Author = "A", LoaderType = "Fabric", SourcePlatform = "Modrinth", FileSize = "1 MB", RawFileSize = 1024, ModifiedTime = "2026-01-01", Description = "D" },
            ["IsEnabled", "Name", "Version", "Author", "LoaderType", "SourcePlatform", "FileSize", "ModifiedTime", "Description"]);

        AssertColumns(TableSortKeys.OnlineMods, new OnlineModRowItem { Title = "Sodium", Author = "A", Downloads = "1,000", DownloadCountRaw = 1000, LatestVersion = "0.6", Description = "D" },
            ["Title", "Author", "Downloads", "LatestVersion", "Description"]);

        AssertColumns(TableSortKeys.InstallQueue, new ModInstallQueueItem { Title = "Sodium", VersionNumber = "0.6", FileName = "s.jar", Reason = "全新安裝" },
            ["ActionText", "Title", "VersionDisplay", "FileName", "Reason"]);

        AssertColumns(TableSortKeys.UpdateCandidates, new ModUpdateCandidateItem { IsSelected = true, ModName = "Sodium", CurrentVersion = "0.5", NewVersion = "0.6", FileName = "s.jar", SourcePlatform = "Modrinth" },
            ["IsSelected", "ModName", "CurrentVersion", "NewVersion", "FileName", "SourcePlatform"]);

        AssertColumns(TableSortKeys.ModVersions, new ModVersionDisplayItem { VersionNumber = "0.6", GameVersions = "1.21.4", Loaders = "fabric", DatePublished = "2026-01-01", FileName = "s.jar" },
            ["VersionNumber", "GameVersions", "Loaders", "DatePublished", "FileName"]);

        AssertColumns(TableSortKeys.Javas, new JavaItemViewModel { DisplayName = "Java 21", MajorVersion = 21, DetailedVersion = "21.0.5", Vendor = "Temurin", StatusText = "就緒", UpdateStatusText = "最新", ExecutablePath = @"C:\jdk\java.exe" },
            ["MajorVersion", "DetailedVersion", "Vendor", "StatusText", "UpdateStatusText", "ExecutablePath"]);

        AssertColumns(TableSortKeys.Backups, new BackupDisplayItem("bak.zip", 2048, DateTimeOffset.UtcNow),
            ["FileName", "SizeFormatted", "CreatedAtFormatted"]);

        AssertColumns(TableSortKeys.Operators, new OperatorRowItem("Steve", "u1", true, 4, true, static () => { }),
            ["IsOp", "Name", "Level", "BypassesPlayerLimit", "Uuid"]);

        AssertColumns(TableSortKeys.Whitelist, new ServerWhitelistEntry("u1", "Steve"),
            ["Name", "Uuid"]);

        AssertColumns(TableSortKeys.BannedPlayers, new ServerBannedPlayerEntry("u1", "Griefer", "2026-01-01 00:00:00 +0000", "Op", "forever", "Bad"),
            ["Name", "Reason", "Created", "Uuid"]);

        AssertColumns(TableSortKeys.BannedIps, new ServerBannedIpEntry("1.2.3.4", "2026-01-01 00:00:00 +0000", "Op", "forever", "Bad"),
            ["Ip", "Reason", "Created"]);

        // 驗證 BulkObservableCollection 降序與未登錄欄位安全忽略
        var bulk = new BulkObservableCollection<Row> { new("a"), new("c"), new("b") };
        bulk.SortBy(Keys, "Name", ListSortDirection.Descending);
        Assert.Equal(["c", "b", "a"], bulk.Select(static r => r.Name));
        bulk.SortBy(Keys, "UnknownColumn", ListSortDirection.Ascending);
        Assert.Equal(["c", "b", "a"], bulk.Select(static r => r.Name));
        Assert.Empty(Keys.GetDisplayTexts(bulk, "UnknownColumn"));
    }

    private static void AssertColumns<T>(SortKeyMap<T> map, T sample, string[] columns)
    {
        foreach (string column in columns)
        {
            Assert.True(map.TryGetSelector(column, out var selector), $"缺少欄位 {column}");
            _ = selector(sample);
            Assert.Single(map.GetDisplayTexts([sample], column));
        }

        Assert.False(map.TryGetSelector("__NonExistent__", out _));
    }

    private sealed record TypedRow(string Name, long Size, bool Enabled);

    [Fact]
    public void TypedSortKeyMap_SortsStringsNaturallyAndPrimitivesWithoutBoxing()
    {
        var typedMap = SortKeyMap.Create<TypedRow>()
            .AddString("Name", static r => r.Name)
            .Add("Size", static r => r.Size)
            .Add("Enabled", static r => r.Enabled)
            .Build();

        var items = new BulkObservableCollection<TypedRow>
        {
            new("item-10", 300L, false),
            new("item-2", 100L, true),
            new("item-1", 200L, false),
        };

        items.SortBy(typedMap, "Name", ListSortDirection.Ascending);
        Assert.Equal(["item-1", "item-2", "item-10"], items.Select(static r => r.Name));

        items.SortBy(typedMap, "Size", ListSortDirection.Descending);
        Assert.Equal([300L, 200L, 100L], items.Select(static r => r.Size));

        items.SortBy(typedMap, "Enabled", ListSortDirection.Descending);
        Assert.True(items[0].Enabled);
    }
}
