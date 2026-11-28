using System.Windows.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;

namespace MinecraftServerManager.App.Controls;

/// <summary>對話視窗底部共用列：左側狀態訊息與右側「主要／取消」按鈕列；視覺樹以程式碼建立</summary>
public sealed partial class DialogFooterBar : UserControl
{
    public static readonly DependencyProperty StatusTextProperty =
        DependencyProperty.Register(nameof(StatusText), typeof(string), typeof(DialogFooterBar), new PropertyMetadata(null, OnStatusTextChanged));

    public static readonly DependencyProperty PrimaryTextProperty =
        DependencyProperty.Register(nameof(PrimaryText), typeof(string), typeof(DialogFooterBar), new PropertyMetadata("確定", OnPrimaryTextChanged));

    public static readonly DependencyProperty PrimaryCommandProperty =
        DependencyProperty.Register(nameof(PrimaryCommand), typeof(ICommand), typeof(DialogFooterBar), new PropertyMetadata(null, OnPrimaryCommandChanged));

    public static readonly DependencyProperty CancelTextProperty =
        DependencyProperty.Register(nameof(CancelText), typeof(string), typeof(DialogFooterBar), new PropertyMetadata("取消", OnCancelTextChanged));

    public static readonly DependencyProperty CancelCommandProperty =
        DependencyProperty.Register(nameof(CancelCommand), typeof(ICommand), typeof(DialogFooterBar), new PropertyMetadata(null, OnCancelCommandChanged));

    private readonly Grid _grid;
    private readonly Button _primaryButton;
    private TextBlock? _statusText;
    private readonly Button _cancelButton;

    public DialogFooterBar()
    {
        _primaryButton = new Button
        {
            Style = (Style)Application.Current.Resources["PrimaryButtonStyle"],
            MinWidth = 100d,
            Content = "確定",
        };
        _cancelButton = new Button
        {
            MinWidth = 80d,
            Content = "取消",
        };

        var buttons = new StackPanel
        {
            HorizontalAlignment = HorizontalAlignment.Right,
            Orientation = Orientation.Horizontal,
            Spacing = 10d,
            Children = { _primaryButton, _cancelButton },
        };

        _grid = new Grid();
        _grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        _grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        Grid.SetColumn(buttons, 1);
        _grid.Children.Add(buttons);
        Content = _grid;
    }

    /// <summary>狀態訊息；未繫結時不建立狀態文字，避免多出空白 UI Automation 節點</summary>
    public string? StatusText
    {
        get => (string?)GetValue(StatusTextProperty);
        set => SetValue(StatusTextProperty, value);
    }

    public string PrimaryText
    {
        get => (string)GetValue(PrimaryTextProperty);
        set => SetValue(PrimaryTextProperty, value);
    }

    public ICommand? PrimaryCommand
    {
        get => (ICommand?)GetValue(PrimaryCommandProperty);
        set => SetValue(PrimaryCommandProperty, value);
    }

    public string CancelText
    {
        get => (string)GetValue(CancelTextProperty);
        set => SetValue(CancelTextProperty, value);
    }

    public ICommand? CancelCommand
    {
        get => (ICommand?)GetValue(CancelCommandProperty);
        set => SetValue(CancelCommandProperty, value);
    }

    private static void OnStatusTextChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        var control = (DialogFooterBar)d;
        if (control._statusText is null)
        {
            control._statusText = new TextBlock
            {
                Style = (Style)Application.Current.Resources["SecondaryCaptionTextStyle"],
                VerticalAlignment = VerticalAlignment.Center,
                TextTrimming = TextTrimming.CharacterEllipsis,
            };
            AutomationProperties.SetLiveSetting(control._statusText, AutomationLiveSetting.Polite);
            control._grid.Children.Insert(0, control._statusText);
        }

        control._statusText.Text = (string?)e.NewValue ?? string.Empty;
    }

    private static void OnPrimaryTextChanged(DependencyObject d, DependencyPropertyChangedEventArgs e) =>
        ((DialogFooterBar)d)._primaryButton.Content = (string?)e.NewValue ?? string.Empty;

    private static void OnPrimaryCommandChanged(DependencyObject d, DependencyPropertyChangedEventArgs e) =>
        ((DialogFooterBar)d)._primaryButton.Command = (ICommand?)e.NewValue;

    private static void OnCancelTextChanged(DependencyObject d, DependencyPropertyChangedEventArgs e) =>
        ((DialogFooterBar)d)._cancelButton.Content = (string?)e.NewValue ?? string.Empty;

    private static void OnCancelCommandChanged(DependencyObject d, DependencyPropertyChangedEventArgs e) =>
        ((DialogFooterBar)d)._cancelButton.Command = (ICommand?)e.NewValue;
}
