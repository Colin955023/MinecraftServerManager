using MinecraftServerManager.Infrastructure.Mods;

namespace MinecraftServerManager.UnitTests.Mods;

public sealed class PaperPluginYamlReaderTests
{
    [Fact]
    public void Parse_Utf8Bom_ReadsFirstKey()
    {
        var result = PaperPluginYamlReader.Parse("﻿name: BomPlugin\nversion: 1.0.0\n");

        Assert.Equal("BomPlugin", result.Name);
        Assert.Equal("1.0.0", result.Version);
    }

    [Fact]
    public void Parse_EmptyContent_ReturnsDefault() =>
        Assert.Equal(default, PaperPluginYamlReader.Parse("   \n"));

    [Fact]
    public void Parse_DoubleQuotedEscapes_AreDecoded()
    {
        var result = PaperPluginYamlReader.Parse("name: \"A \\\"Quoted\\\" \\\\ Name\"\ndescription: \"Line\\tTab\"\n");

        Assert.Equal("A \"Quoted\" \\ Name", result.Name);
        Assert.Equal("Line\tTab", result.Description);
    }

    [Fact]
    public void Parse_SingleQuotedEscapeAndInlineComment_AreHandled()
    {
        var result = PaperPluginYamlReader.Parse("name: 'It''s # not comment'\nversion: 2.0 # 註解\n");

        Assert.Equal("It's # not comment", result.Name);
        Assert.Equal("2.0", result.Version);
    }

    [Theory]
    [InlineData(">")]
    [InlineData(">-")]
    [InlineData(">+")]
    [InlineData("|-")]
    [InlineData("|+")]
    public void Parse_BlockDescriptionAtEndOfFile_JoinsIndentedLines(string indicator)
    {
        var result = PaperPluginYamlReader.Parse($"name: Block\ndescription: {indicator}\n  line one\n  line two\n");

        Assert.Equal("line one line two", result.Description);
    }

    [Fact]
    public void Parse_BlockDescriptionFollowedByKey_StopsAtTopLevelKey()
    {
        var result = PaperPluginYamlReader.Parse("description: |\n  first\n  second\nversion: 3.1\n");

        Assert.Equal("first second", result.Description);
        Assert.Equal("3.1", result.Version);
    }

    [Fact]
    public void Parse_DuplicateKeys_FirstValueWins()
    {
        var result = PaperPluginYamlReader.Parse("name: First\nname: Second\nversion: 1\nversion: 2\n");

        Assert.Equal("First", result.Name);
        Assert.Equal("1", result.Version);
    }

    [Fact]
    public void Parse_AuthorAndAuthors_AreDeduplicatedIgnoringCase()
    {
        var result = PaperPluginYamlReader.Parse("author: Alice\nauthors: [alice, \"Smith, J\", 'O''Neil']\n");

        Assert.Equal("Alice, Smith, J, O'Neil", result.Authors);
    }

    [Fact]
    public void Parse_AuthorsBlockList_ReadsEachItem()
    {
        var result = PaperPluginYamlReader.Parse("authors:\n  - Steve\n  - 'Alex' # 註解\n  - steve\nversion: 1.0\n");

        Assert.Equal("Steve, Alex", result.Authors);
        Assert.Equal("1.0", result.Version);
    }

    [Fact]
    public void Parse_AuthorsSingleScalar_IsAccepted() =>
        Assert.Equal("Steve", PaperPluginYamlReader.Parse("authors: Steve\n").Authors);

    [Fact]
    public void Parse_NestedKeys_AreIgnored()
    {
        var result = PaperPluginYamlReader.Parse("dependencies:\n  server:\n    name: Nested\nname: Root\n");

        Assert.Equal("Root", result.Name);
    }

    [Theory]
    [InlineData("api-version: '1.21'\n", "1.21")]
    [InlineData("api-version: not-a-version\n", null)]
    [InlineData("api-version: ''\n", null)]
    public void Parse_ApiVersion_ExtractsMinecraftVersionOrNull(string content, string? expected) =>
        Assert.Equal(expected, PaperPluginYamlReader.Parse(content).MinecraftVersion);

    [Fact]
    public void Parse_ExcessiveAuthors_CapsAtMaxAuthors()
    {
        string yaml = "authors:\n" + string.Concat(Enumerable.Range(1, 150).Select(i => $"  - Author{i}\n"));

        var result = PaperPluginYamlReader.Parse(yaml);

        Assert.NotNull(result.Authors);
        Assert.Equal(100, result.Authors.Split(", ").Length);
    }
}
