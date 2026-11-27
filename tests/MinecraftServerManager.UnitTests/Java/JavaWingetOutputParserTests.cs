using MinecraftServerManager.Infrastructure.Java;

namespace MinecraftServerManager.UnitTests.Java;

public sealed class JavaWingetOutputParserTests
{
    [Fact]
    public void ParseListOutput_EnglishFourColumns_ReturnsUpToDateEntry()
    {
        const string output =
            "   - \r   \\ \r   | \r   / \r" +
            """
            Name                           Id                           Version    Source
            -------------------------------------------------------------------------------
            Microsoft Build of OpenJDK 21  Microsoft.OpenJDK.21         21.0.5.11  winget
            """;

        var entry = JavaWingetOutputParser.ParseListOutput(output, "Microsoft.OpenJDK.21");

        Assert.NotNull(entry);
        Assert.Equal("Microsoft.OpenJDK.21", entry.PackageId);
        Assert.Equal("21.0.5.11", entry.InstalledVersion);
        Assert.Null(entry.AvailableVersion);
        Assert.False(entry.HasUpdate);
        Assert.Equal("winget", entry.Source);
    }

    [Fact]
    public void ParseListOutput_EnglishFiveColumns_ReturnsUpdateAvailableEntry()
    {
        const string output =
            """
            -
            \
            Name                           Id                           Version    Available  Source
            ------------------------------------------------------------------------------------------
            Microsoft Build of OpenJDK 21  Microsoft.OpenJDK.21         21.0.4.7   21.0.5.11  winget
            """;

        var entry = JavaWingetOutputParser.ParseListOutput(output, "Microsoft.OpenJDK.21");

        Assert.NotNull(entry);
        Assert.Equal("Microsoft.OpenJDK.21", entry.PackageId);
        Assert.Equal("21.0.4.7", entry.InstalledVersion);
        Assert.Equal("21.0.5.11", entry.AvailableVersion);
        Assert.True(entry.HasUpdate);
        Assert.Equal("winget", entry.Source);
    }

    [Fact]
    public void ParseListOutput_TraditionalChineseFiveColumnsWithCjkWidthOffset_ReturnsUpdateAvailableEntry()
    {
        const string output =
            """
            名稱                        識別碼                       版本        可用        來源
            ---------------------------------------------------------------------------------------
            Microsoft Build of OpenJDK  Microsoft.OpenJDK.21         21.0.4.7    21.0.5.11   winget
            """;

        var entry = JavaWingetOutputParser.ParseListOutput(output, "Microsoft.OpenJDK.21");

        Assert.NotNull(entry);
        Assert.Equal("Microsoft.OpenJDK.21", entry.PackageId);
        Assert.Equal("21.0.4.7", entry.InstalledVersion);
        Assert.Equal("21.0.5.11", entry.AvailableVersion);
        Assert.True(entry.HasUpdate);
    }

    [Fact]
    public void ParseListOutput_JapaneseFourColumnsWithoutExpectedId_ReturnsUpToDateEntry()
    {
        const string output =
            """
            名前                                  ID                              バージョン    ソース
            ---------------------------------------------------------------------------------------------
            Eclipse Temurin JDK with Hotspot 21   EclipseAdoptium.Temurin.21.JDK  21.0.5+11     winget
            """;

        var entry = JavaWingetOutputParser.ParseListOutput(output);

        Assert.NotNull(entry);
        Assert.Equal("EclipseAdoptium.Temurin.21.JDK", entry.PackageId);
        Assert.Equal("21.0.5+11", entry.InstalledVersion);
        Assert.Null(entry.AvailableVersion);
        Assert.False(entry.HasUpdate);
    }

    [Fact]
    public void ParseListOutput_TruncatedNameAndAvailableVersion_StillDetectsUpdate()
    {
        const string output =
            """
            Name                           Id                              Version    Available  Source
            ---------------------------------------------------------------------------------------------
            Eclipse Temurin JDK with Hot…  EclipseAdoptium.Temurin.21.JDK  21.0.4.7   21.0.5.1…  winget
            """;

        var entry = JavaWingetOutputParser.ParseListOutput(output, "EclipseAdoptium.Temurin.21.JDK");

        Assert.NotNull(entry);
        Assert.Equal("21.0.4.7", entry.InstalledVersion);
        Assert.Equal("21.0.5.1\u2026", entry.AvailableVersion);
        Assert.True(entry.HasUpdate);
    }

    [Fact]
    public void ParseListOutput_TruncatedPackageId_MatchesExpectedPrefix()
    {
        const string output =
            """
            Name                 Id                         Version    Available  Source
            ------------------------------------------------------------------------------
            Eclipse Temurin 21   EclipseAdoptium.Temur…     21.0.4.7   21.0.5.11  winget
            """;

        var entry = JavaWingetOutputParser.ParseListOutput(output, "EclipseAdoptium.Temurin.21.JDK");

        Assert.NotNull(entry);
        Assert.Equal("EclipseAdoptium.Temurin.21.JDK", entry.PackageId);
        Assert.Equal("21.0.4.7", entry.InstalledVersion);
        Assert.Equal("21.0.5.11", entry.AvailableVersion);
    }

    [Theory]
    [InlineData(
        """
        名稱                                         識別碼               版本
        ----------------------------------------------------------------------------
        Microsoft Build of OpenJDK  25.0.5.1+2 (x64) Microsoft.OpenJDK.25 25.0.5.102
        """,
        "Microsoft.OpenJDK.25",
        "25.0.5.102")]
    [InlineData(
        """
        名稱                       識別碼                        版本
        -------------------------------------------------------------------
        Java 8 Update 513 (64-bit) Oracle.JavaRuntimeEnvironment 8.0.5130.4
        """,
        "Oracle.JavaRuntimeEnvironment",
        "8.0.5130.4")]
    public void ParseListOutput_SourceFilteredWithoutSourceColumn_ReturnsUpToDateEntry(string output, string packageId, string installed)
    {
        var entry = JavaWingetOutputParser.ParseListOutput(output, packageId);

        Assert.NotNull(entry);
        Assert.Equal(packageId, entry.PackageId);
        Assert.Equal(installed, entry.InstalledVersion);
        Assert.False(entry.HasUpdate);
        Assert.Null(entry.Source);
    }

    [Fact]
    public void ParseListOutput_SourceFilteredWithAvailableColumn_ReturnsUpdateAvailableEntry()
    {
        const string output =
            """
            名稱                                         識別碼               版本       可用
            ---------------------------------------------------------------------------------------
            Microsoft Build of OpenJDK  25.0.4.7 (x64)   Microsoft.OpenJDK.25 25.0.4.7   25.0.5.102
            """;

        var entry = JavaWingetOutputParser.ParseListOutput(output, "Microsoft.OpenJDK.25");

        Assert.NotNull(entry);
        Assert.Equal("25.0.4.7", entry.InstalledVersion);
        Assert.Equal("25.0.5.102", entry.AvailableVersion);
        Assert.True(entry.HasUpdate);
        Assert.Null(entry.Source);
    }

    [Theory]
    [InlineData("Name                 Id                    Version\n-------------------------------------------------\nMicrosoft OpenJDK 21 Microsoft.OpenJDK.21  21.0.5.11", "21.0.5.11", null)]
    [InlineData("Name                 Id                    Version    Available\n-------------------------------------------------------------\nMicrosoft OpenJDK 21 Microsoft.OpenJDK.21  21.0.4.7   21.0.5.11", "21.0.4.7", "21.0.5.11")]
    public void ParseListOutput_SourceFilteredWithoutExpectedId_LocatesColumnsFromRight(string output, string installed, string? available)
    {
        var entry = JavaWingetOutputParser.ParseListOutput(output);

        Assert.NotNull(entry);
        Assert.Equal("Microsoft.OpenJDK.21", entry.PackageId);
        Assert.Equal(installed, entry.InstalledVersion);
        Assert.Equal(available, entry.AvailableVersion);
    }

    [Fact]
    public void ParseListOutput_ApproximateInstalledVersion_MergesComparisonPrefix()
    {
        const string output =
            """
            Name                       Id                    Version     Available
            ------------------------------------------------------------------------
            Eclipse Temurin JDK 21     Microsoft.OpenJDK.21  < 21.0.5    21.0.5.11
            """;

        var entry = JavaWingetOutputParser.ParseListOutput(output, "Microsoft.OpenJDK.21");

        Assert.NotNull(entry);
        Assert.Equal("< 21.0.5", entry.InstalledVersion);
        Assert.Equal("21.0.5.11", entry.AvailableVersion);
    }

    [Theory]
    [InlineData("-")]
    [InlineData("N/A")]
    [InlineData("21.0.5.11")]
    [InlineData("21.0.4.0")]
    public void ParseListOutput_NonNewerAvailableColumn_TreatsAsUpToDate(string availableCell)
    {
        string output =
            $"""
            Name                           Id                           Version    Available   Source
            -------------------------------------------------------------------------------------------
            Microsoft Build of OpenJDK 21  Microsoft.OpenJDK.21         21.0.5.11  {availableCell}  winget
            """;

        var entry = JavaWingetOutputParser.ParseListOutput(output, "Microsoft.OpenJDK.21");

        Assert.NotNull(entry);
        Assert.Null(entry.AvailableVersion);
        Assert.False(entry.HasUpdate);
    }

    [Theory]
    [InlineData(null)]
    [InlineData("")]
    [InlineData("   \r\n   ")]
    [InlineData("找不到符合輸入準則的已安裝套件。")]
    [InlineData("No installed package found matching input criteria.")]
    [InlineData("Name  Id  Version  Source\n-----------------------------")]
    public void ParseListOutput_EmptyOrNoDataRows_ReturnsNull(string? output) =>
        Assert.Null(JavaWingetOutputParser.ParseListOutput(output, "Microsoft.OpenJDK.21"));
}
