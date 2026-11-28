using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using MinecraftServerManager.Presentation.Formatting;

namespace MinecraftServerManager.App.Controls;

/// <summary>表格文字儲存格：右側分隔線、單行截斷並附 ToolTip；視覺樹以程式碼建立，免逐一解析 XAML</summary>
public sealed partial class TableCell : UserControl
{
    public static readonly DependencyProperty TextProperty =
        DependencyProperty.Register(nameof(Text), typeof(string), typeof(TableCell), new PropertyMetadata(string.Empty, OnTextChanged));

    public static readonly DependencyProperty ToolTipTextProperty =
        DependencyProperty.Register(nameof(ToolTipText), typeof(string), typeof(TableCell), new PropertyMetadata(null, OnToolTipTextChanged));

    public static readonly DependencyProperty ShowRightBorderProperty =
        DependencyProperty.Register(nameof(ShowRightBorder), typeof(bool), typeof(TableCell), new PropertyMetadata(true, OnShowRightBorderChanged));

    public static readonly DependencyProperty ForegroundKeyProperty =
        DependencyProperty.Register(nameof(ForegroundKey), typeof(string), typeof(TableCell), new PropertyMetadata(null, OnForegroundKeyChanged));

    public static readonly DependencyProperty TextFontWeightProperty =
        DependencyProperty.Register(nameof(TextFontWeight), typeof(Windows.UI.Text.FontWeight), typeof(TableCell), new PropertyMetadata(Microsoft.UI.Text.FontWeights.Normal, OnTextFontWeightChanged));

    public static readonly DependencyProperty DotBrushKeyProperty =
        DependencyProperty.Register(nameof(DotBrushKey), typeof(string), typeof(TableCell), new PropertyMetadata(null, OnDotBrushKeyChanged));

    private readonly Border _border;
    private readonly TextBlock _textBlock;
    private Border? _dot;

    public TableCell()
    {
        _textBlock = new TextBlock
        {
            TextTrimming = TextTrimming.CharacterEllipsis,
            VerticalAlignment = VerticalAlignment.Center,
        };

        // 多數儲存格沒有圓點：預設只建立 Border＋TextBlock，需要時才建立 Grid 與圓點
        _border = new Border
        {
            Style = (Style)Application.Current.Resources["TableCellBorderStyle"],
            BorderThickness = ToBorderThickness(showRightBorder: true),
            Padding = new Thickness(8, 6, 8, 6),
            Child = _textBlock,
        };
        Content = _border;
    }

    /// <summary>顯示文字，同時作為 ToolTip</summary>
    public string Text
    {
        get => (string)GetValue(TextProperty);
        set => SetValue(TextProperty, value);
    }

    /// <summary>ToolTip 文字；未指定時用 Text</summary>
    public string? ToolTipText
    {
        get => (string?)GetValue(ToolTipTextProperty);
        set => SetValue(ToolTipTextProperty, value);
    }

    /// <summary>是否顯示右側分隔線；最後一欄設為 false</summary>
    public bool ShowRightBorder
    {
        get => (bool)GetValue(ShowRightBorderProperty);
        set => SetValue(ShowRightBorderProperty, value);
    }

    /// <summary>文字主題色彩資源鍵</summary>
    public string? ForegroundKey
    {
        get => (string?)GetValue(ForegroundKeyProperty);
        set => SetValue(ForegroundKeyProperty, value);
    }

    /// <summary>文字字型粗細</summary>
    public Windows.UI.Text.FontWeight TextFontWeight
    {
        get => (Windows.UI.Text.FontWeight)GetValue(TextFontWeightProperty);
        set => SetValue(TextFontWeightProperty, value);
    }

    /// <summary>左側狀態圓點主題色彩資源鍵；為 null 或空白時隱藏圓點</summary>
    public string? DotBrushKey
    {
        get => (string?)GetValue(DotBrushKeyProperty);
        set => SetValue(DotBrushKeyProperty, value);
    }

    /// <summary>是否應顯示狀態圓點</summary>
    public static bool ShouldShowDot(string? dotBrushKey) => TablePresentationMath.ShouldShowDot(dotBrushKey);

    /// <summary>取得實際顯示的 ToolTip；空白時回傳 null 以免顯示空白提示</summary>
    public static string? PickToolTip(string? toolTipText, string? text) => TablePresentationMath.PickToolTip(toolTipText, text);

    public static Thickness ToBorderThickness(bool showRightBorder) => new(0, 0, TablePresentationMath.RightBorderWidth(showRightBorder), 0);

    private void UpdateToolTip() => ToolTipService.SetToolTip(_textBlock, PickToolTip(ToolTipText, Text));

    private static void OnTextChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        var cell = (TableCell)d;
        cell._textBlock.Text = (string?)e.NewValue ?? string.Empty;
        cell.UpdateToolTip();
    }

    private static void OnToolTipTextChanged(DependencyObject d, DependencyPropertyChangedEventArgs e) => ((TableCell)d).UpdateToolTip();

    private static void OnShowRightBorderChanged(DependencyObject d, DependencyPropertyChangedEventArgs e) =>
        ((TableCell)d)._border.BorderThickness = ToBorderThickness((bool)e.NewValue);

    private static void OnForegroundKeyChanged(DependencyObject d, DependencyPropertyChangedEventArgs e) =>
        ThemeBrush.SetForegroundKey(((TableCell)d)._textBlock, (string?)e.NewValue);

    private static void OnTextFontWeightChanged(DependencyObject d, DependencyPropertyChangedEventArgs e) =>
        ((TableCell)d)._textBlock.FontWeight = (Windows.UI.Text.FontWeight)e.NewValue;

    private static void OnDotBrushKeyChanged(DependencyObject d, DependencyPropertyChangedEventArgs e) =>
        ((TableCell)d).UpdateDot((string?)e.NewValue);

    private void UpdateDot(string? brushKey)
    {
        if (!ShouldShowDot(brushKey))
        {
            if (_dot is not null)
            {
                _dot.Visibility = Visibility.Collapsed;
                _dot.ClearValue(Border.BackgroundProperty);
            }

            return;
        }

        Border dot = _dot ?? CreateDot();
        dot.Visibility = Visibility.Visible;
        ApplyDotBrush(dot, brushKey!);
    }

    private Border CreateDot()
    {
        var dot = new Border
        {
            Width = 8,
            Height = 8,
            CornerRadius = new CornerRadius(4),
            VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(0, 0, 6, 0),
        };
        dot.ActualThemeChanged += OnDotActualThemeChanged;
        dot.Loaded += OnDotLoaded;

        var contentGrid = new Grid();
        contentGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        contentGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        _border.Child = contentGrid;
        Grid.SetColumn(dot, 0);
        Grid.SetColumn(_textBlock, 1);
        contentGrid.Children.Add(dot);
        contentGrid.Children.Add(_textBlock);
        _dot = dot;
        return dot;
    }

    private void OnDotActualThemeChanged(FrameworkElement sender, object args) => RefreshDotBrush();

    private void OnDotLoaded(object sender, RoutedEventArgs e) => RefreshDotBrush();

    private void RefreshDotBrush()
    {
        if (_dot is not null && DotBrushKey is { Length: > 0 } key && ShouldShowDot(key))
        {
            ApplyDotBrush(_dot, key);
        }
    }

    private static void ApplyDotBrush(Border dot, string key)
    {
        if (ThemeBrush.ResolveBrush(key, dot.ActualTheme) is { } brush)
        {
            dot.Background = brush;
        }
        else
        {
            dot.ClearValue(Border.BackgroundProperty);
        }
    }
}
