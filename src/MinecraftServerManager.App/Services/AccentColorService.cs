using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Media;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.Services;
using Windows.UI;
using Windows.UI.ViewManagement;

namespace MinecraftServerManager.App.Services;

/// <summary>應用程式強調色彩管理服務：支援 Windows 系統強調色與自訂色彩動態覆蓋</summary>
public sealed partial class AccentColorService : IAccentColorService, IDisposable
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(AccentColorService));

    private static readonly string[] SelectionAccentBases =
    [
        "CheckBoxCheckBackgroundFillChecked", "CheckBoxCheckBackgroundStrokeChecked", "CheckBoxCheckBackgroundFillIndeterminate",
        "RadioButtonOuterEllipseCheckedFill", "RadioButtonOuterEllipseCheckedStroke",
        "ToggleSwitchFillOn", "ToggleSwitchStrokeOn",
    ];

    // 選取狀態前景：一般、滑鼠停留與按下各依對應底色獨立計算可讀色
    private static readonly string[] SelectionGlyphBases =
    [
        "CheckBoxCheckGlyphForegroundChecked", "CheckBoxCheckGlyphForegroundIndeterminate", "RadioButtonCheckGlyphFill", "ToggleSwitchKnobFillOn",
    ];

    private readonly UISettings _uiSettings = new();
    private readonly Action<Action> _postToUi;
    private volatile string? _currentCustomHex;
    private volatile bool _disposed;
    private bool _subscribed;

    /// <summary>建立服務並監聽系統色彩變更</summary>
    /// <param name="postToUi">派送至 UI 執行緒之委派（UISettings 事件於背景執行緒觸發）</param>
    public AccentColorService(Action<Action> postToUi)
    {
        ArgumentNullException.ThrowIfNull(postToUi);
        _postToUi = postToUi;
        try
        {
            _uiSettings.ColorValuesChanged += OnSystemColorValuesChanged;
            _subscribed = true;
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "註冊系統色彩變更事件失敗");
        }
    }

    public event Action? AccentColorChanged;

    public void Dispose()
    {
        _disposed = true;
        if (!_subscribed)
        {
            return;
        }

        _subscribed = false;
        _uiSettings.ColorValuesChanged -= OnSystemColorValuesChanged;
    }

    private void OnSystemColorValuesChanged(UISettings sender, object args)
    {
        // 資源字典僅能於 UI 執行緒更新；自訂色彩或已處置時不執行
        if (!_disposed && string.IsNullOrEmpty(_currentCustomHex))
        {
            _postToUi(() =>
            {
                if (_disposed)
                {
                    return;
                }

                ApplyAccentColor(null);
            });
        }
    }

    public Color GetSystemAccentColor() =>
        AccentPaletteResolver.GetSystemAccentOrDefault(() => _uiSettings.GetColorValue(UIColorType.Accent));

    public void ApplyAccentColor(string? customHex)
    {
        try
        {
            _currentCustomHex = customHex;
            var (color, hoverColor, pressedColor, disabledColor) = AccentPaletteResolver.Resolve(
                customHex,
                () => _uiSettings.GetColorValue(UIColorType.Accent),
                () => (_uiSettings.GetColorValue(UIColorType.AccentLight1), _uiSettings.GetColorValue(UIColorType.AccentDark1)));

            if (Application.Current?.Resources is ResourceDictionary appResources)
            {
                UpdateAccentResources(appResources, color, hoverColor, pressedColor, disabledColor);

                if (appResources.ThemeDictionaries != null)
                {
                    // Light 字典查無鍵時會回退取得 Default 的筆刷；先處理 Light 使其建立自有筆刷，避免改到深色主題
                    foreach (object? key in appResources.ThemeDictionaries.Keys.OrderBy(static k => Equals(k, "Light") ? 0 : 1))
                    {
                        if (appResources.ThemeDictionaries[key] is ResourceDictionary themeDict)
                        {
                            UpdateAccentResources(themeDict, color, hoverColor, pressedColor, disabledColor);

                            var text = AccentPaletteResolver.GetThemeTextColors(new AccentPalette(color, hoverColor, pressedColor, disabledColor), Equals(key, "Light"));
                            UpdateBrush(themeDict, "AccentTextFillColorPrimaryBrush", text.Text);
                            UpdateBrush(themeDict, "AccentTextBrush", text.Text);
                            UpdateBrush(themeDict, "HyperlinkButtonForeground", text.Text);
                            UpdateBrush(themeDict, "HyperlinkButtonForegroundPointerOver", text.PointerOver);
                            UpdateBrush(themeDict, "HyperlinkButtonForegroundPressed", text.Pressed);
                        }
                    }
                }
            }

            Logger.Information("套用強調色彩：{Hex}（RGB：{R},{G},{B}）", customHex ?? "系統預設", color.R, color.G, color.B);
            AccentColorChanged?.Invoke();
        }
        catch (System.Runtime.InteropServices.COMException ex)
        {
            // 單元測試或無 WinUI 3 Application 執行個體環境下略過
            Logger.Warning(ex, "套用強調色彩略過（WinUI 資源不可用）");
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "套用強調色彩失敗");
        }
    }

    private static void UpdateAccentResources(
        ResourceDictionary dict,
        Color color,
        Color hoverColor,
        Color pressedColor,
        Color disabledColor)
    {
        dict["SystemAccentColor"] = color;
        UpdateBrush(dict, "AccentBrush", color);
        UpdateBrush(dict, "AccentForegroundBrush", AccentColorMath.GetReadableForeground(color));
        UpdateBrush(dict, "AccentFillColorDefaultBrush", color);
        UpdateBrush(dict, "AccentFillColorSecondaryBrush", hoverColor);
        UpdateBrush(dict, "AccentFillColorTertiaryBrush", pressedColor);
        UpdateBrush(dict, "AccentFillColorDisabledBrush", disabledColor);
        UpdateBrush(dict, "AccentButtonForeground", AccentColorMath.GetReadableForeground(color));
        UpdateBrush(dict, "AccentButtonForegroundPointerOver", AccentColorMath.GetReadableForeground(hoverColor));
        UpdateBrush(dict, "AccentButtonForegroundPressed", AccentColorMath.GetReadableForeground(pressedColor));

        // 輕量樣式鍵：核取方塊、選項按鈕與切換開關的選取狀態跟隨強調色
        (string Suffix, Color Accent, Color Glyph)[] states =
        [
            (string.Empty, color, AccentColorMath.GetReadableForeground(color)),
            ("PointerOver", hoverColor, AccentColorMath.GetReadableForeground(hoverColor)),
            ("Pressed", pressedColor, AccentColorMath.GetReadableForeground(pressedColor)),
        ];

        foreach (var (suffix, accentVal, glyphVal) in states)
        {
            foreach (string baseKey in SelectionAccentBases)
            {
                UpdateBrush(dict, baseKey + suffix, accentVal);
            }

            foreach (string baseKey in SelectionGlyphBases)
            {
                UpdateBrush(dict, baseKey + suffix, glyphVal);
            }
        }
    }

    private static void UpdateBrush(ResourceDictionary dict, string key, Color color)
    {
        if (dict.TryGetValue(key, out object? resource) && resource is SolidColorBrush brush)
        {
            brush.Color = color;
        }
        else
        {
            dict[key] = new SolidColorBrush(color);
        }
    }
}
