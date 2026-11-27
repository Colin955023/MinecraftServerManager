using MinecraftServerManager.App.Controls;
using MinecraftServerManager.Infrastructure.FileSystem;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class TableCellTests : IDisposable
{
    private readonly TempDirectory _temp = new("msm-tablecell-");

    public void Dispose() => _temp.Dispose();

    [Theory]
    [InlineData(null, false)]
    [InlineData("", false)]
    [InlineData("   ", false)]
    [InlineData("SuccessTextBrush", true)]
    public void ShouldShowDot_BrushKey_ReturnsExpected(string? brushKey, bool expected) =>
        Assert.Equal(expected, TableCell.ShouldShowDot(brushKey));

    [Theory]
    [InlineData("自訂提示", "顯示文字", "自訂提示")]
    [InlineData(null, "顯示文字", "顯示文字")]
    [InlineData("", "   ", null)]
    [InlineData(null, null, null)]
    public void PickToolTip_Values_ReturnsExpected(string? toolTip, string? text, string? expected) =>
        Assert.Equal(expected, TableCell.PickToolTip(toolTip, text));

    [Theory]
    [InlineData(true, 1)]
    [InlineData(false, 0)]
    public void ToBorderThickness_ShowRightBorder_SetsRightEdgeOnly(bool showRightBorder, double expectedRight)
    {
        var thickness = TableCell.ToBorderThickness(showRightBorder);
        Assert.Equal(0, thickness.Left);
        Assert.Equal(0, thickness.Top);
        Assert.Equal(expectedRight, thickness.Right);
        Assert.Equal(0, thickness.Bottom);
    }

    [Fact]
    public async Task LocalFileSystem_GetLatestFilePathAsync_ReturnsNewestFileOrNull()
    {
        var fs = new LocalFileSystem();

        Assert.Null(await fs.GetLatestFilePathAsync(null, TestContext.Current.CancellationToken));
        Assert.Null(await fs.GetLatestFilePathAsync(_temp.Combine("missing"), TestContext.Current.CancellationToken));

        string emptyDir = _temp.CreateSubdirectory("empty");
        Assert.Null(await fs.GetLatestFilePathAsync(emptyDir, TestContext.Current.CancellationToken));

        string crashDir = _temp.CreateSubdirectory("crash-reports");
        Directory.CreateDirectory(Path.Combine(crashDir, "nested-dir"));
        string older = Path.Combine(crashDir, "crash-2026-01-01.txt");
        string newer = Path.Combine(crashDir, "crash-2026-01-02.txt");
        await File.WriteAllTextAsync(older, "old", TestContext.Current.CancellationToken);
        await File.WriteAllTextAsync(newer, "new", TestContext.Current.CancellationToken);
        File.SetLastWriteTimeUtc(older, new DateTime(2026, 1, 1, 0, 0, 0, DateTimeKind.Utc));
        File.SetLastWriteTimeUtc(newer, new DateTime(2026, 1, 2, 0, 0, 0, DateTimeKind.Utc));

        string? latest = await fs.GetLatestFilePathAsync(crashDir, TestContext.Current.CancellationToken);
        Assert.Equal(Path.GetFullPath(newer), latest);
    }
}
