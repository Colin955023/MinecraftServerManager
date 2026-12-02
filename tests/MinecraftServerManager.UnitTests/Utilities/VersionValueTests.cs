using MinecraftServerManager.Core.Utilities;

namespace MinecraftServerManager.UnitTests.Utilities;

public sealed class VersionValueTests
{
    [Theory]
    [InlineData("1.2.3", 1, 2, 3, 0, "", "")]
    [InlineData("v2.0", 2, 0, 0, 0, "", "")]
    [InlineData("V3", 3, 0, 0, 0, "", "")]
    [InlineData("1.20.4.15", 1, 20, 4, 15, "", "")]
    [InlineData("1.2.3-alpha.1", 1, 2, 3, 0, "alpha.1", "")]
    [InlineData("1.2.3_rc.2", 1, 2, 3, 0, "rc.2", "")]
    [InlineData("1.2.3-beta.1+build.42", 1, 2, 3, 0, "beta.1", "build.42")]
    [InlineData("1.2.3+20261124", 1, 2, 3, 0, "", "20261124")]
    public void TryParse_ValidFormats_ExtractsAllComponents(
        string input,
        int major,
        int minor,
        int patch,
        int revision,
        string preRelease,
        string buildMetadata)
    {
        Assert.True(VersionValue.TryParse(input, out VersionValue actual));
        Assert.Equal(major, actual.Major);
        Assert.Equal(minor, actual.Minor);
        Assert.Equal(patch, actual.Patch);
        Assert.Equal(revision, actual.Revision);
        Assert.Equal(preRelease, actual.PreRelease);
        Assert.Equal(buildMetadata, actual.BuildMetadata);
    }

    [Theory]
    [InlineData(null)]
    [InlineData("")]
    [InlineData("   ")]
    [InlineData("v")]
    [InlineData("1.2.3.4.5")]
    [InlineData("1.2.3-")]
    [InlineData("1.2.3+")]
    [InlineData("1.2.3-alpha$1")]
    [InlineData("1.2.3+build@1")]
    [InlineData("-1.2.3")]
    [InlineData("1..2")]
    public void TryParse_InvalidFormats_ReturnsFalseAndParseOrZeroReturnsZero(string? input)
    {
        Assert.False(VersionValue.TryParse(input, out VersionValue parsed));
        Assert.Equal(default, parsed);
        Assert.Equal(VersionValue.Zero, VersionValue.ParseOrZero(input));
    }

    [Theory]
    [InlineData("1.21.1-rc.1", "1.21.1")]
    [InlineData("1.0.0-alpha.2", "1.0.0-alpha.10")]
    [InlineData("1.0.0-alpha.02", "1.0.0-alpha.10")]
    [InlineData("1.0.0-1", "1.0.0-alpha")]
    [InlineData("1.0.0-alpha", "1.0.0-alpha.1")]
    [InlineData("1.0.0-alpha.1", "1.0.0-beta")]
    [InlineData("1.0.0.1", "1.0.0.2")]
    public void CompareTo_AndOperators_OrderSemVerCorrectly(string smallerRaw, string largerRaw)
    {
        var smaller = VersionValue.ParseOrZero(smallerRaw);
        var larger = VersionValue.ParseOrZero(largerRaw);

        Assert.True(smaller.CompareTo(larger) < 0);
        Assert.True(larger.CompareTo(smaller) > 0);
        Assert.True(smaller < larger);
        Assert.True(smaller <= larger);
        Assert.True(larger > smaller);
        Assert.True(larger >= smaller);
        Assert.False(smaller.Equals(larger));
    }

    [Theory]
    [InlineData("1.2.3-01+build1", "1.2.3-1+build2")]
    [InlineData("1.2.3-Alpha+b1", "1.2.3-alpha+b2")]
    [InlineData("2.0.0+meta1", "2.0.0+meta2")]
    public void Equals_AndGetHashCode_IgnoreBuildMetadataAndLeadingZeros(string leftRaw, string rightRaw)
    {
        var left = VersionValue.ParseOrZero(leftRaw);
        var right = VersionValue.ParseOrZero(rightRaw);

        Assert.Equal(0, left.CompareTo(right));
        Assert.True(left.Equals(right));
        Assert.True(left == right);
        Assert.True(left <= right);
        Assert.True(left >= right);
        Assert.Equal(left.GetHashCode(), right.GetHashCode());
    }

    [Theory]
    [InlineData(1, 2, 3, 0, "", "", "1.2.3")]
    [InlineData(1, 2, 3, 4, "", "", "1.2.3.4")]
    [InlineData(1, 2, 3, 0, "rc.1", "", "1.2.3-rc.1")]
    [InlineData(1, 2, 3, 4, "rc.1", "build9", "1.2.3.4-rc.1+build9")]
    [InlineData(1, 2, 3, 0, "", "build9", "1.2.3+build9")]
    public void ToString_VariousComponents_FormatsExpectedString(
        int major,
        int minor,
        int patch,
        int revision,
        string preRelease,
        string buildMetadata,
        string expected)
    {
        var version = new VersionValue(major, minor, patch, revision, preRelease, buildMetadata);

        Assert.Equal(expected, version.ToString());
    }

    [Fact]
    public void DefaultInstance_PreReleaseAndBuildMetadata_ReturnEmptyStrings()
    {
        VersionValue empty = default;

        Assert.Equal(string.Empty, empty.PreRelease);
        Assert.Equal(string.Empty, empty.BuildMetadata);
        Assert.Equal("0.0.0", empty.ToString());
    }
}
