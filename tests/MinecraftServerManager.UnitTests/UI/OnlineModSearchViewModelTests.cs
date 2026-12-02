using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Presentation.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class OnlineModSearchViewModelTests
{
    [Fact]
    public async Task SearchOnlineModsAsync_PopulatesSortsAndHandlesEmptyAndErrors()
    {
        var context = new ModsContext();
        context.SetServer(TestServerConfigs.Create("FabricSrv", loader: LoaderKind.Fabric, loaderVersion: "0.16.0"));
        var ui = new ManualUiService();
        var modrinth = new StubModrinthClient
        {
            SearchResults =
            [
                new OnlineModInfo("p1", "mod-b", "Mod 10", "Auth1", "Desc1", "1.0", Downloads: 500, ServerSide: "required"),
                new OnlineModInfo("p2", "mod-a", "Mod 2", "Auth2", "Desc2", "2.0", Downloads: 2000, ServerSide: "optional")
            ]
        };
        var launcher = new RecordingLauncher();

        using var vm = new OnlineModSearchViewModel(context, ui, modrinth, launcher);
        Assert.Equal("開啟 Modrinth 頁面", vm.OpenPlatformPageButtonText);
        Assert.Contains("相關性", vm.OnlineSortOptions);

        // 空白查詢預載推薦
        await vm.SearchOnlineModsAsync();
        Assert.Equal(2, vm.OnlineMods.Count);
        Assert.Equal("Mod 10", vm.SelectedOnlineMod!.Title);
        Assert.Contains("預載", vm.OnlineResultHint, StringComparison.Ordinal);

        // 本地排序：下載量、名稱
        vm.SelectedOnlineSort = "下載量";
        Assert.Equal(["Mod 2", "Mod 10"], vm.OnlineMods.Select(static m => m.Title));
        vm.SelectedOnlineSort = "名稱";
        Assert.Equal(["Mod 2", "Mod 10"], vm.OnlineMods.Select(static m => m.Title));

        // 關鍵字查詢與伺服端排序索引
        vm.OnlineSearchText = "sodium";
        vm.SelectedOnlineSort = "最新發布";
        await vm.SearchOnlineModsAsync();
        Assert.Contains("newest", modrinth.SearchSortIndices);
        Assert.Contains("在 Modrinth 找到", vm.OnlineResultHint, StringComparison.Ordinal);

        vm.SelectedOnlineSort = "最近更新";
        await vm.SearchOnlineModsAsync();
        Assert.Contains("updated", modrinth.SearchSortIndices);

        // 無結果
        modrinth.SearchResults = [];
        await vm.SearchOnlineModsAsync();
        Assert.Empty(vm.OnlineMods);
        Assert.Contains("未找到相符", vm.OnlineResultHint, StringComparison.Ordinal);

        // 例外
        modrinth.SearchException = new HttpRequestException("網路失敗");
        await vm.SearchOnlineModsAsync();
        Assert.Equal(NotificationType.Error, ui.LastNotification!.Value.Type);
        Assert.Contains("網路失敗", ui.LastNotification!.Value.Message, StringComparison.Ordinal);
    }

    [Fact]
    public async Task SetActiveTab_ServerChange_AndOpenPlatformPage_WorkAcrossPlatforms()
    {
        var context = new ModsContext();
        var ui = new ManualUiService();
        var modrinth = new StubModrinthClient
        {
            SearchResults = [new OnlineModInfo("proj-id", "my-slug", "MyMod", "Author")]
        };
        var launcher = new RecordingLauncher();

        using var vm = new OnlineModSearchViewModel(context, ui, modrinth, launcher);

        // 未選取項目警告
        vm.OpenModPlatformPageCommand.Execute(null);
        Assert.Equal(NotificationType.Warning, ui.LastNotification!.Value.Type);

        // 首次切入分頁自動預載
        vm.SetActiveTab(true);
        await TestWait.UntilAsync(() => vm.OnlineMods.Count == 1, "首次切入線上分頁自動預載");
        Assert.True(vm.IsActiveTab);

        // 切換伺服器更新提示與自動重搜
        context.SetServer(TestServerConfigs.Create("Srv1", loader: LoaderKind.Fabric, loaderVersion: "0.16.0"));
        await TestWait.UntilAsync(() => vm.OnlineMods.Count == 1 && vm.OnlineFilterHint.Contains("Fabric", StringComparison.Ordinal), "切換伺服器後更新提示與結果");

        // Modrinth URL
        vm.OpenModPlatformPageCommand.Execute(null);
        Assert.Equal("https://modrinth.com/mod/proj-id", launcher.OpenedUrls.Last());

        // 切至 CurseForge 再切回 Modrinth
        vm.SelectedPlatform = "CurseForge";
        Assert.Equal("開啟 CurseForge 頁面", vm.OpenPlatformPageButtonText);
        vm.SelectedOnlineMod = new OnlineModRowItem { Id = "cf-id", Slug = "cf-slug", Title = "CFMod" };
        vm.OpenModPlatformPageCommand.Execute(null);
        Assert.Equal("https://www.curseforge.com/minecraft/mc-mods/cf-slug", launcher.OpenedUrls.Last());

        vm.SelectedOnlineMod = new OnlineModRowItem { Id = "cf-only-id", Slug = "", Title = "CFMod2" };
        vm.OpenModPlatformPageCommand.Execute(null);
        Assert.Equal("https://www.curseforge.com/minecraft/mc-mods/cf-only-id", launcher.OpenedUrls.Last());

        vm.SelectedPlatform = "Modrinth";
        await TestWait.UntilAsync(() => vm.OnlineMods.Count == 1, "切回 Modrinth 自動重搜");

        // 清除伺服器
        context.SetServer(null);
        Assert.Contains("請先選擇伺服器", vm.OnlineFilterHint, StringComparison.Ordinal);

        vm.Dispose(); // 重複釋放冪等
    }
}
