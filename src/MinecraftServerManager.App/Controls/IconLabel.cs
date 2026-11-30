using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace MinecraftServerManager.App.Controls;

/// <summary>圖示加文字的水平標籤；視覺樹以程式碼建立，免逐一解析 XAML</summary>
public sealed partial class IconLabel : UserControl
{
    public static readonly DependencyProperty IconProperty =
        DependencyProperty.Register(nameof(Icon), typeof(string), typeof(IconLabel), new PropertyMetadata(string.Empty, OnIconChanged));

    public static readonly DependencyProperty TextProperty =
        DependencyProperty.Register(nameof(Text), typeof(string), typeof(IconLabel), new PropertyMetadata(string.Empty, OnTextChanged));

    public static readonly DependencyProperty IconSizeProperty =
        DependencyProperty.Register(nameof(IconSize), typeof(double), typeof(IconLabel), new PropertyMetadata(14d, OnIconSizeChanged));

    public static readonly DependencyProperty SpacingProperty =
        DependencyProperty.Register(nameof(Spacing), typeof(double), typeof(IconLabel), new PropertyMetadata(6d, OnSpacingChanged));

    // 與 WinUI 的 SymbolThemeFontFamily 相同；NativeAOT 下自資源字典取出的 FontFamily 無法轉型
    private static readonly FontFamily SymbolFontFamily = new("Segoe Fluent Icons,Segoe MDL2 Assets");

    private readonly StackPanel _panel;
    private readonly FontIcon _icon;
    private readonly TextBlock _text;

    public IconLabel()
    {
        VerticalAlignment = VerticalAlignment.Center;
        _icon = new FontIcon
        {
            FontFamily = SymbolFontFamily,
            FontSize = 14d,
            VerticalAlignment = VerticalAlignment.Center,
        };
        AutomationProperties.SetAccessibilityView(_icon, AccessibilityView.Raw);
        _text = new TextBlock
        {
            VerticalAlignment = VerticalAlignment.Center,
            TextTrimming = TextTrimming.CharacterEllipsis,
        };
        _panel = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = 6d,
            Children = { _icon, _text },
        };
        Content = _panel;
    }

    /// <summary>Segoe Fluent Icons 字碼（見 Resources/Glyphs.xaml）</summary>
    public string Icon
    {
        get => (string)GetValue(IconProperty);
        set => SetValue(IconProperty, value);
    }

    public string Text
    {
        get => (string)GetValue(TextProperty);
        set => SetValue(TextProperty, value);
    }

    /// <summary>圖示邊長</summary>
    public double IconSize
    {
        get => (double)GetValue(IconSizeProperty);
        set => SetValue(IconSizeProperty, value);
    }

    /// <summary>圖示與文字間距</summary>
    public double Spacing
    {
        get => (double)GetValue(SpacingProperty);
        set => SetValue(SpacingProperty, value);
    }

    private static void OnIconChanged(DependencyObject d, DependencyPropertyChangedEventArgs e) =>
        ((IconLabel)d)._icon.Glyph = (string?)e.NewValue ?? string.Empty;

    private static void OnTextChanged(DependencyObject d, DependencyPropertyChangedEventArgs e) =>
        ((IconLabel)d)._text.Text = (string?)e.NewValue ?? string.Empty;

    private static void OnIconSizeChanged(DependencyObject d, DependencyPropertyChangedEventArgs e) =>
        ((IconLabel)d)._icon.FontSize = (double)e.NewValue;

    private static void OnSpacingChanged(DependencyObject d, DependencyPropertyChangedEventArgs e) =>
        ((IconLabel)d)._panel.Spacing = (double)e.NewValue;
}
