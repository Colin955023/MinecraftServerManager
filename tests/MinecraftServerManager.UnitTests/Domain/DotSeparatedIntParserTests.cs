using MinecraftServerManager.Domain.ValueObjects;

namespace MinecraftServerManager.UnitTests.Domain;

public sealed class DotSeparatedIntParserTests
{
    [Theory]
    [InlineData("1.21.4", new[] { 1, 21, 4 })]
    [InlineData("26.1", new[] { 26, 1 })]
    [InlineData("0", new[] { 0 })]
    public void TryParse_ValidVersions_ParsesAllSegments(string input, int[] expected)
    {
        Span<int> buffer = stackalloc int[4];
        bool ok = DotSeparatedIntParser.TryParse(input, buffer, out int count);

        Assert.True(ok);
        Assert.Equal(expected, buffer[..count].ToArray());
    }

    [Theory]
    [InlineData("")]
    [InlineData("1.")]
    [InlineData(".1")]
    [InlineData("1.-2")]
    [InlineData("1.a.2")]
    [InlineData("1.2.3.4.5")]
    public void TryParse_InvalidOrOverflow_ReturnsFalse(string input)
    {
        Span<int> buffer = stackalloc int[4];
        Assert.False(DotSeparatedIntParser.TryParse(input, buffer, out _));
    }

    [Theory]
    [InlineData("1.21.4", 2, 3, true)]
    [InlineData("1.21", 2, 3, true)]
    [InlineData("1", 2, 3, false)]
    [InlineData("1.2.3.4", 2, 3, false)]
    [InlineData("1.2a", 2, 3, false)]
    public void IsDotSeparatedNumeric_RespectsSegmentBounds(string input, int min, int max, bool expected) =>
        Assert.Equal(expected, DotSeparatedIntParser.IsDotSeparatedNumeric(input, min, max));
}
