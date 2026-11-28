using MinecraftServerManager.Infrastructure.Logging;
using Windows.UI;

namespace MinecraftServerManager.Presentation.Services;

/// <summary>強調色色階：主色、滑鼠停留、按下與停用</summary>
public readonly record struct AccentPalette(Color Accent, Color Hover, Color Pressed, Color Disabled);

/// <summary>主題強調文字色：一般、滑鼠停留與按下</summary>
public readonly record struct AccentTextColors(Color Text, Color PointerOver, Color Pressed);

/// <summary>依自訂色或系統色決定強調色色階，系統讀取失敗時改用預設或計算值</summary>
public static class AccentPaletteResolver
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(AccentPaletteResolver));

    /// <summary>無法讀取系統強調色時的預設值</summary>
    public static readonly Color DefaultSystemAccent = Color.FromArgb(255, 79, 111, 216);

    // 文字對比基準：取各主題卡片與頁面中對比最差的底色
    private static readonly Color LightTextBackground = Color.FromArgb(255, 0xF3, 0xF3, 0xF3);
    private static readonly Color DarkTextBackground = Color.FromArgb(255, 0x2C, 0x2C, 0x2C);

    /// <summary>讀取系統強調色，失敗時回傳預設值</summary>
    public static Color GetSystemAccentOrDefault(Func<Color> readAccent)
    {
        ArgumentNullException.ThrowIfNull(readAccent);
        try
        {
            return readAccent();
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "取得 Windows 系統強調色失敗，使用預設值");
            return DefaultSystemAccent;
        }
    }

    /// <summary>自訂色有效時以計算色階為準，否則使用系統原生色階</summary>
    public static AccentPalette Resolve(string? customHex, Func<Color> readAccent, Func<(Color Light1, Color Dark1)> readShades)
    {
        ArgumentNullException.ThrowIfNull(readShades);
        if (AccentColorMath.ParseColor(customHex) is { } custom)
        {
            return Create(custom, AccentColorMath.CalculateHoverColor(custom), AccentColorMath.CalculatePressedColor(custom));
        }

        Color accent = GetSystemAccentOrDefault(readAccent);
        try
        {
            var (light1, dark1) = readShades();
            return Create(accent, light1, dark1);
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "取得 Windows 系統強調色階失敗，改用計算值");
            return Create(accent, AccentColorMath.CalculateHoverColor(accent), AccentColorMath.CalculatePressedColor(accent));
        }
    }

    /// <summary>強調色文字：深色主題取亮色階、淺色主題取暗色階，並確保與背景對比達 4.5:1</summary>
    public static AccentTextColors GetThemeTextColors(AccentPalette palette, bool lightTheme)
    {
        Color background = lightTheme ? LightTextBackground : DarkTextBackground;
        Color text = AccentColorMath.EnsureTextContrast(lightTheme ? palette.Pressed : palette.Hover, background);
        return new AccentTextColors(text, AccentColorMath.Blend(text, background, 0.15), AccentColorMath.Blend(text, background, 0.3));
    }

    private static AccentPalette Create(Color accent, Color hover, Color pressed) =>
        new(accent, hover, pressed, AccentColorMath.CalculateDisabledColor(accent));
}
