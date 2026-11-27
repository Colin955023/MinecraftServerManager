using System.Collections.Specialized;
using System.ComponentModel;
using Microsoft.UI.Input;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using MinecraftServerManager.App.Controls;
using MinecraftServerManager.App.Services;
using MinecraftServerManager.App.ViewModels;
using MinecraftServerManager.Infrastructure.Logging;
using Windows.System;

namespace MinecraftServerManager.App.Views;

/// <summary>伺服器監控與主控台即時視窗</summary>
public sealed partial class ServerMonitorWindow : Window, IDisposable
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ServerMonitorWindow));

    private readonly ServerMonitorViewModel _viewModel;
    private readonly IUiService _ui;
    private ScrollViewer? _logScrollViewer;
    private bool _scrollQueued;
    private bool _disposed;

    public ServerMonitorWindow(ServerMonitorViewModel viewModel, IUiService ui, ElementTheme theme)
    {
        ArgumentNullException.ThrowIfNull(viewModel);
        ArgumentNullException.ThrowIfNull(ui);
        _viewModel = viewModel;
        _ui = ui;

        InitializeComponent();

        WindowIconHelper.SetIcon(AppWindow);
        Title = _viewModel.WindowTitle;

        WindowLayoutHelper.ResizeToDip(this, 1050, 680);
        WindowLayoutHelper.SetMinimumSizeDip(this, 720, 480);
        WindowChromeService.Apply(this, AppTitleBar);

        if (AppWindow.Presenter is OverlappedPresenter presenter)
        {
            presenter.IsMinimizable = true;
            presenter.IsMaximizable = true;
            presenter.IsResizable = true;
        }

        RootGrid.RequestedTheme = theme;
        WindowChromeService.ApplyTheme(AppWindow, theme);

        _viewModel.Logs.CollectionChanged += OnLogsCollectionChanged;
        _viewModel.PropertyChanged += OnViewModelPropertyChanged;
        Activated += OnServerMonitorWindowActivated;
        AppWindow.Changed += OnAppWindowChanged;
        Closed += OnServerMonitorWindowClosed;
    }

    public ServerMonitorViewModel ViewModel => _viewModel;

    /// <summary>解除日誌自動捲動與視窗狀態訂閱</summary>
    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;
        _logScrollViewer = null;
        _viewModel.Logs.CollectionChanged -= OnLogsCollectionChanged;
        _viewModel.PropertyChanged -= OnViewModelPropertyChanged;
        Activated -= OnServerMonitorWindowActivated;
        AppWindow.Changed -= OnAppWindowChanged;
    }

    private void OnLogsCollectionChanged(object? sender, NotifyCollectionChangedEventArgs e)
    {
        if (_scrollQueued || !_viewModel.IsAutoScrollEnabled || _viewModel.Logs.Count == 0 ||
            e.Action is not (NotifyCollectionChangedAction.Add or NotifyCollectionChangedAction.Reset))
        {
            return;
        }

        _scrollQueued = true;
        _ui.PostToUi(ScrollLogsToEnd, afterLayout: true);
    }

    private void ScrollLogsToEnd()
    {
        _scrollQueued = false;
        if (_disposed || !_viewModel.IsAutoScrollEnabled || _viewModel.Logs.Count == 0)
        {
            return;
        }

        try
        {
            _logScrollViewer ??= LogListView.FindDescendant<ScrollViewer>();
            if (_logScrollViewer is not null)
            {
                _logScrollViewer.ChangeView(null, _logScrollViewer.ScrollableHeight, null, disableAnimation: true);
            }
            else
            {
                LogListView.ScrollIntoView(_viewModel.Logs[^1]);
            }
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "日誌自動捲動失敗");
        }
    }

    private void OnViewModelPropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName is nameof(ServerMonitorViewModel.LogFontSize))
        {
            ApplyFontSizeToRealizedLogItems();
        }
    }

    private void OnLogListContainerContentChanging(ListViewBase sender, ContainerContentChangingEventArgs args)
    {
        if (!args.InRecycleQueue && args.ItemContainer.ContentTemplateRoot is TextBlock textBlock)
        {
            textBlock.FontSize = _viewModel.LogFontSize;
        }
    }

    private void ApplyFontSizeToRealizedLogItems()
    {
        if (LogListView.ItemsPanelRoot is not Panel panel)
        {
            return;
        }

        double fontSize = _viewModel.LogFontSize;
        foreach (UIElement child in panel.Children)
        {
            if (child is ListViewItem { ContentTemplateRoot: TextBlock textBlock })
            {
                textBlock.FontSize = fontSize;
            }
        }
    }

    private void OnLogListPointerWheelChanged(object sender, PointerRoutedEventArgs e)
    {
        if (!InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Control).HasFlag(Windows.UI.Core.CoreVirtualKeyStates.Down))
        {
            return;
        }

        int delta = e.GetCurrentPoint(LogListView).Properties.MouseWheelDelta;
        if (delta != 0)
        {
            _viewModel.AdjustLogFontSize(delta > 0 ? 1 : -1);
            e.Handled = true;
        }
    }

    private void OnServerMonitorWindowActivated(object sender, WindowActivatedEventArgs args)
    {
        bool isDeactivated = args.WindowActivationState == WindowActivationState.Deactivated;
        bool isMinimized = AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized };
        _viewModel.SetWindowActive(!isDeactivated && !isMinimized);
    }

    private void OnAppWindowChanged(AppWindow sender, AppWindowChangedEventArgs args)
    {
        if (args.DidPresenterChange && sender.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized })
        {
            _viewModel.SetWindowActive(false);
        }
    }

    /// <summary>方向鍵瀏覽歷史指令（TextBox 會自行處理方向鍵，故用 PreviewKeyDown）</summary>
    private void OnCommandInputBoxPreviewKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key is not (VirtualKey.Up or VirtualKey.Down) || sender is not TextBox box)
        {
            return;
        }

        if (_viewModel.NavigateHistory(previous: e.Key == VirtualKey.Up) is { } text)
        {
            box.Text = text;
            box.SelectionStart = text.Length;
            e.Handled = true;
        }
    }

    private void OnPlayerItemClicked(object sender, ItemClickEventArgs e)
    {
        if (e.ClickedItem is string playerName)
        {
            _viewModel.CopyPlayerNameCommand.Execute(playerName);
        }
    }

    private void OnServerMonitorWindowClosed(object sender, WindowEventArgs args)
    {
        Dispose();
        Bindings.StopTracking();
        Logger.Information("伺服器監控視窗已關閉");
    }
}
