using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class AccentColorServiceTests
{
    private static double Luminance(Windows.UI.Color c)
    {
        static double Linear(byte v)
        {
            double x = v / 255d;
            return x <= 0.04045 ? x / 12.92 : Math.Pow((x + 0.055) / 1.055, 2.4);
        }

        return (0.2126 * Linear(c.R)) + (0.7152 * Linear(c.G)) + (0.0722 * Linear(c.B));
    }

    private static double Contrast(Windows.UI.Color a, Windows.UI.Color b)
    {
        double la = Luminance(a);
        double lb = Luminance(b);
        return (Math.Max(la, lb) + 0.05) / (Math.Min(la, lb) + 0.05);
    }

    [Fact]
    public void ParseColor_ValidHex_RoundTripsThroughToHex()
    {
        var parsed = AccentColorMath.ParseColor("#3A7BD5");

        Assert.NotNull(parsed);
        Assert.Equal(255, parsed.Value.A);
        Assert.Equal(0x3A, parsed.Value.R);
        Assert.Equal(0x7B, parsed.Value.G);
        Assert.Equal(0xD5, parsed.Value.B);
        Assert.Equal("#3A7BD5", AccentColorMath.ToHex(parsed.Value));
    }

    [Theory]
    [InlineData("  #3a7bd5  ", "#3A7BD5")]
    [InlineData("3A7BD5", "#3A7BD5")]
    public void ParseColor_LenientInput_Normalizes(string input, string expected) =>
        Assert.Equal(expected, AccentColorMath.ToHex(AccentColorMath.ParseColor(input)!.Value));

    [Theory]
    [InlineData(null)]
    [InlineData("")]
    [InlineData("   ")]
    [InlineData("#ZZZZZZ")]
    [InlineData("#FFF")]
    [InlineData("#FF112233")]
    public void ParseColor_InvalidInput_ReturnsNull(string? input) =>
        Assert.Null(AccentColorMath.ParseColor(input));

    [Theory]
    [InlineData("#FFB900", "#000000")]
    [InlineData("#FFFFFF", "#000000")]
    [InlineData("#0F2A5C", "#FFFFFF")]
    [InlineData("#000000", "#FFFFFF")]
    public void GetReadableForeground_Background_PicksHigherContrast(string background, string expected)
    {
        var color = AccentColorMath.ParseColor(background);
        Assert.NotNull(color);
        Assert.Equal(expected, AccentColorMath.ToHex(AccentColorMath.GetReadableForeground(color.Value)));
    }

    [Theory]
    [InlineData("#284375", "#2C2C2C", "#8998B3")]
    [InlineData("#FFB900", "#F3F3F3", "#8C6600")]
    [InlineData("#0F2A5C", "#F3F3F3", "#0F2A5C")]
    [InlineData("#4CC2FF", "#2C2C2C", "#4CC2FF")]
    public void EnsureTextContrast_LowContrastText_BlendsToExpected(string text, string background, string expected)
    {
        var textColor = AccentColorMath.ParseColor(text);
        var backgroundColor = AccentColorMath.ParseColor(background);
        Assert.NotNull(textColor);
        Assert.NotNull(backgroundColor);
        Assert.Equal(expected, AccentColorMath.ToHex(AccentColorMath.EnsureTextContrast(textColor.Value, backgroundColor.Value)));
    }

    [Theory]
    [InlineData("#808080", "#F3F3F3")]
    [InlineData("#808080", "#2C2C2C")]
    [InlineData("#FFFF00", "#FFFFFF")]
    [InlineData("#000080", "#000000")]
    public void EnsureTextContrast_AnyInput_ReachesWcagAA(string text, string background)
    {
        var bg = AccentColorMath.ParseColor(background)!.Value;

        var result = AccentColorMath.EnsureTextContrast(AccentColorMath.ParseColor(text)!.Value, bg);

        Assert.True(Contrast(result, bg) >= 4.5, $"{AccentColorMath.ToHex(result)} 對 {background} 對比不足");
    }

    [Fact]
    public void ShadeCalculations_BaseColor_AdjustsRgbAndAlphaWithinBounds()
    {
        var baseColor = AccentColorMath.ParseColor("#3A7BD5")!.Value;
        var hover = AccentColorMath.CalculateHoverColor(baseColor);
        var pressed = AccentColorMath.CalculatePressedColor(baseColor);
        var disabled = AccentColorMath.CalculateDisabledColor(baseColor);

        Assert.Equal(baseColor.R + 25, hover.R);
        Assert.Equal(baseColor.R - 25, pressed.R);
        Assert.Equal(100, disabled.A);
    }

    [Fact]
    public void Resolve_CustomHex_UsesCalculatedShadesWithoutReadingSystem()
    {
        var palette = AccentPaletteResolver.Resolve(
            "#3A7BD5",
            static () => throw new InvalidOperationException("不應讀取系統強調色"),
            static () => throw new InvalidOperationException("不應讀取系統色階"));

        var custom = AccentColorMath.ParseColor("#3A7BD5")!.Value;
        Assert.Equal(custom, palette.Accent);
        Assert.Equal(AccentColorMath.CalculateHoverColor(custom), palette.Hover);
        Assert.Equal(AccentColorMath.CalculatePressedColor(custom), palette.Pressed);
        Assert.Equal(AccentColorMath.CalculateDisabledColor(custom), palette.Disabled);
    }

    [Fact]
    public void Resolve_NoCustom_UsesSystemNativeShades()
    {
        var accent = Windows.UI.Color.FromArgb(255, 0, 120, 212);
        var light1 = Windows.UI.Color.FromArgb(255, 30, 150, 230);
        var dark1 = Windows.UI.Color.FromArgb(255, 0, 90, 160);

        var palette = AccentPaletteResolver.Resolve("not-a-color", () => accent, () => (light1, dark1));

        Assert.Equal(new AccentPalette(accent, light1, dark1, AccentColorMath.CalculateDisabledColor(accent)), palette);
    }

    [Fact]
    public void Resolve_SystemReadsFail_FallsBackToOpaqueDefaultAndCalculatedShades()
    {
        var palette = AccentPaletteResolver.Resolve(
            null,
            static () => throw new InvalidOperationException("無 UISettings"),
            static () => throw new InvalidOperationException("無 UISettings"));

        Assert.Equal(255, palette.Accent.A);
        Assert.Equal(AccentPaletteResolver.DefaultSystemAccent, palette.Accent);
        Assert.Equal(AccentColorMath.CalculateHoverColor(palette.Accent), palette.Hover);
        Assert.Equal(AccentColorMath.CalculatePressedColor(palette.Accent), palette.Pressed);
        Assert.Equal(AccentPaletteResolver.DefaultSystemAccent, AccentPaletteResolver.GetSystemAccentOrDefault(static () => throw new InvalidOperationException()));
    }

    [Theory]
    [InlineData(true, "#F3F3F3")]
    [InlineData(false, "#2C2C2C")]
    public void GetThemeTextColors_Theme_ReachesWcagAAAndBlendsHoverStates(bool lightTheme, string background)
    {
        var bg = AccentColorMath.ParseColor(background)!.Value;
        var palette = AccentPaletteResolver.Resolve("#FFD700", static () => default, static () => default);

        var text = AccentPaletteResolver.GetThemeTextColors(palette, lightTheme);

        Assert.True(Contrast(text.Text, bg) >= 4.5);
        Assert.Equal(AccentColorMath.Blend(text.Text, bg, 0.15), text.PointerOver);
        Assert.Equal(AccentColorMath.Blend(text.Text, bg, 0.3), text.Pressed);
    }
}
