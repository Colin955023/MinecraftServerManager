using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Domain.Mods;

namespace MinecraftServerManager.UnitTests.Mods;

public sealed class ModHelpersTests
{
    [Fact]
    public void ResolveHash_UpperCaseAlgorithmKeys_ResolvesWithoutLinearScan()
    {
        var file = new ModFile("a.jar", Hashes: new Dictionary<string, string>(StringComparer.Ordinal)
        {
            ["SHA512"] = "abc512",
            ["sha512"] = "ignored-duplicate",
            ["Sha1"] = "abc1",
        });

        Assert.Equal("abc512", ModHelpers.ResolveHash(file, out string algorithm));
        Assert.Equal("sha512", algorithm);
        Assert.True(ModHelpers.HashMatches(file, "ABC1"));
        Assert.Same(StringComparer.OrdinalIgnoreCase, ((Dictionary<string, string>)file.Hashes!).Comparer);
    }

    [Theory]
    [InlineData("Normal text", "Normal text")]
    [InlineData("\u001b[32mGreen\u001b[0m", "Green")]
    [InlineData("\u001b[1;31mBold Red\u001b[0m", "Bold Red")]
    [InlineData("§aGreen §cRed §lBold§r Normal", "Green Red Bold Normal")]
    [InlineData("§x§1§2§3§4§5§6Custom Hex Color", "Custom Hex Color")]
    [InlineData("\\u00a7eYellow\\u00a7r Text", "Yellow Text")]
    [InlineData("\\u001b[31mRed\\u001b[0m", "Red")]
    [InlineData("", "")]
    [InlineData(null, "")]
    public void StripColorAndFormattingCodes_FormattedText_RemovesCodes(string? input, string expected)
    {
        string actual = ModHelpers.StripColorAndFormattingCodes(input);
        Assert.Equal(expected, actual);
    }

    [Theory]
    [InlineData("Connector-1.0.0-beta.46+1.20.1.jar", "Connector")]
    [InlineData("jei-1.20.1-forge-15.2.0.27.jar", "jei")]
    [InlineData("Jade-1.20.1-Forge-11.8.0.jar", "Jade")]
    [InlineData("fabric-api-0.92.0+1.20.1.jar", "api")]
    [InlineData("appleskin-fabric-mc1.20.1-2.5.1.jar", "appleskin")]
    public void NormalizeModSearchQuery_RawQuery_ProducesCleanKeywords(string input, string expected)
    {
        string actual = ModHelpers.NormalizeModSearchQuery(input);
        Assert.Equal(expected, actual);
    }
}
