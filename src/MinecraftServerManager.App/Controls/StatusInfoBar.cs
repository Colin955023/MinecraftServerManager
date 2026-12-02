using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;

namespace MinecraftServerManager.App.Controls;

/// <summary>統一狀態／錯誤資訊列：內建 <see cref="InfoBarThemeRefresh"/>、無障礙播報與依文字自動開合</summary>
public sealed partial class StatusInfoBar : UserControl
{
    public static readonly DependencyProperty MessageTextProperty =
        DependencyProperty.Register(nameof(MessageText), typeof(string), typeof(StatusInfoBar), new PropertyMetadata(string.Empty, OnMessageTextChanged));

    public static readonly DependencyProperty SeverityProperty =
        DependencyProperty.Register(nameof(Severity), typeof(InfoBarSeverity), typeof(StatusInfoBar), new PropertyMetadata(InfoBarSeverity.Error, OnSeverityChanged));

    private readonly InfoBar _infoBar;

    public StatusInfoBar()
    {
        _infoBar = new InfoBar
        {
            Severity = InfoBarSeverity.Error,
            IsClosable = false,
            IsOpen = false,
        };
        InfoBarThemeRefresh.SetIsEnabled(_infoBar, true);
        AutomationProperties.SetLiveSetting(_infoBar, AutomationLiveSetting.Assertive);
        Content = _infoBar;
    }

    public string MessageText
    {
        get => (string)GetValue(MessageTextProperty);
        set => SetValue(MessageTextProperty, value);
    }

    public InfoBarSeverity Severity
    {
        get => (InfoBarSeverity)GetValue(SeverityProperty);
        set => SetValue(SeverityProperty, value);
    }

    private static void OnMessageTextChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        var control = (StatusInfoBar)d;
        string text = (string?)e.NewValue ?? string.Empty;
        control._infoBar.Message = text;
        control._infoBar.IsOpen = !string.IsNullOrWhiteSpace(text);
    }

    private static void OnSeverityChanged(DependencyObject d, DependencyPropertyChangedEventArgs e) =>
        ((StatusInfoBar)d)._infoBar.Severity = (InfoBarSeverity)e.NewValue;
}
