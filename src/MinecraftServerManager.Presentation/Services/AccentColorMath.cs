using System.Globalization;
using Windows.UI;

namespace MinecraftServerManager.Presentation.Services;

/// <summary>強調色彩純數學計算：十六進位剖析、色階推算與 WCAG 2.1 對比度保障</summary>
public static class AccentColorMath
{
    /// <summary>依 WCAG 相對亮度取得對比較高的前景色（黑或白）</summary>
    public static Color GetReadableForeground(Color background)
    {
        double luminance = RelativeLuminance(background);
        return (luminance + 0.05) / 0.05 >= 1.05 / (luminance + 0.05)
            ? Color.FromArgb(255, 0, 0, 0)
            : Color.FromArgb(255, 255, 255, 255);
    }

    /// <summary>將文字色逐步混向白或黑，直到與背景對比達 4.5:1</summary>
    public static Color EnsureTextContrast(Color text, Color background)
    {
        Color target = RelativeLuminance(background) < 0.5 ? Color.FromArgb(255, 255, 255, 255) : Color.FromArgb(255, 0, 0, 0);
        Color result = text;
        for (int step = 1; step <= 20 && ContrastRatio(result, background) < 4.5; step++)
        {
            result = Blend(text, target, step / 20d);
        }

        return result;
    }

    public static Color Blend(Color from, Color to, double amount) =>
        Color.FromArgb(
            255,
            (byte)Math.Round(from.R + ((to.R - from.R) * amount)),
            (byte)Math.Round(from.G + ((to.G - from.G) * amount)),
            (byte)Math.Round(from.B + ((to.B - from.B) * amount)));

    public static Color CalculateHoverColor(Color baseColor) =>
        Color.FromArgb(
            baseColor.A,
            (byte)Math.Min(255, baseColor.R + 25),
            (byte)Math.Min(255, baseColor.G + 25),
            (byte)Math.Min(255, baseColor.B + 25));

    public static Color CalculatePressedColor(Color baseColor) =>
        Color.FromArgb(
            baseColor.A,
            (byte)Math.Max(0, baseColor.R - 25),
            (byte)Math.Max(0, baseColor.G - 25),
            (byte)Math.Max(0, baseColor.B - 25));

    public static Color CalculateDisabledColor(Color baseColor) =>
        Color.FromArgb(100, baseColor.R, baseColor.G, baseColor.B);

    public static string ToHex(Color color) => $"#{color.R:X2}{color.G:X2}{color.B:X2}";

    public static Color? ParseColor(string? hex)
    {
        if (string.IsNullOrWhiteSpace(hex))
        {
            return null;
        }

        ReadOnlySpan<char> span = hex.AsSpan().Trim().TrimStart('#');
        if (span.Length == 6 && uint.TryParse(span, NumberStyles.HexNumber, CultureInfo.InvariantCulture, out uint rgb))
        {
            return Color.FromArgb(255, (byte)(rgb >> 16), (byte)(rgb >> 8), (byte)rgb);
        }

        return null;
    }

    private static double ContrastRatio(Color a, Color b)
    {
        double la = RelativeLuminance(a);
        double lb = RelativeLuminance(b);
        return (Math.Max(la, lb) + 0.05) / (Math.Min(la, lb) + 0.05);
    }

    private static double RelativeLuminance(Color color) =>
        (0.2126 * ToLinear(color.R)) + (0.7152 * ToLinear(color.G)) + (0.0722 * ToLinear(color.B));

    private static double ToLinear(byte channel)
    {
        double value = channel / 255d;
        // WCAG 2.1 sRGB 線性化門檻
        return value <= 0.04045 ? value / 12.92 : Math.Pow((value + 0.055) / 1.055, 2.4);
    }
}
