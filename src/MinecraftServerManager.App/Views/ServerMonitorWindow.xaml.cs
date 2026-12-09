using System.ComponentModel;
using Microsoft.UI.Input;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using MinecraftServerManager.App.Controls;
using MinecraftServerManager.App.Services;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.Services;
using MinecraftServerManager.Presentation.ViewModels;
using Windows.System;

namespace MinecraftServerManager.App.Views;

/// <summary>伺服器監控與主控台即時視窗</summary>
public sealed partial class ServerMonitorWindow : Window, IDisposable
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ServerMonitorWindow));

    private readonly ServerMonitorViewModel _viewModel;
    private readonly IUiDispatcher _dispatcher;
    private readonly LogListAutoScroller<ConsoleLogEntry> _autoScroller;
    private bool _disposed;

    public ServerMonitorWindow(ServerMonitorViewModel viewModel, IUiDispatcher dispatcher, ElementTheme theme)
    {
        ArgumentNullException.ThrowIfNull(viewModel);
        ArgumentNullException.ThrowIfNull(dispatcher);
        _viewModel = viewModel;
        _dispatcher = dispatcher;

        InitializeComponent();

        WindowIconHelper.SetIcon(AppWindow);
        Title = _viewModel.WindowTitle;

        WindowLayoutHelper.ResizeToDip(this, 1050, 680);
        WindowLayoutHelper.SetMinimumSizeDip(this, 720, 480);
        WindowChromeService.Apply(this, AppTitleBar);
        RegisterLogZoomAccelerators();

        if (WindowLayoutHelper.GetOverlappedPresenter(AppWindow) is { } presenter)
        {
            presenter.IsMinimizable = true;
            presenter.IsMaximizable = true;
            presenter.IsResizable = true;
        }

        RootGrid.RequestedTheme = theme;
        WindowChromeService.ApplyTheme(AppWindow, theme);

        _autoScroller = new LogListAutoScroller<ConsoleLogEntry>(LogListView, _viewModel.Logs, _dispatcher, () => _viewModel.IsAutoScrollEnabled);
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
        _autoScroller.Dispose();
        _viewModel.PropertyChanged -= OnViewModelPropertyChanged;
        Activated -= OnServerMonitorWindowActivated;
        AppWindow.Changed -= OnAppWindowChanged;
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
        bool isMinimized = WindowLayoutHelper.GetOverlappedPresenter(AppWindow) is { State: OverlappedPresenterState.Minimized };
        _viewModel.SetWindowMinimized(isMinimized);
        _viewModel.SetWindowActive(!isDeactivated && !isMinimized);
    }

    private void OnAppWindowChanged(AppWindow sender, AppWindowChangedEventArgs args)
    {
        if (!args.DidPresenterChange)
        {
            return;
        }

        bool isMinimized = WindowLayoutHelper.GetOverlappedPresenter(sender) is { State: OverlappedPresenterState.Minimized };
        _viewModel.SetWindowMinimized(isMinimized);
        if (isMinimized)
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
        Closed -= OnServerMonitorWindowClosed;
        Dispose();
        Bindings.StopTracking();
        Logger.Information("伺服器監控視窗已關閉");
    }

    private void RegisterLogZoomAccelerators()
    {
        AddCtrlAccelerator((VirtualKey)187, () => _viewModel.ZoomInLogsCommand.TryExecute());
        AddCtrlAccelerator((VirtualKey)189, () => _viewModel.ZoomOutLogsCommand.TryExecute());
        AddCtrlAccelerator(VirtualKey.Number0, () => _viewModel.ResetLogsZoomCommand.TryExecute());
        AddCtrlAccelerator(VirtualKey.NumberPad0, () => _viewModel.ResetLogsZoomCommand.TryExecute());

        void AddCtrlAccelerator(VirtualKey key, Action action)
        {
            var accelerator = new KeyboardAccelerator
            {
                Modifiers = VirtualKeyModifiers.Control,
                Key = key,
            };
            accelerator.Invoked += (_, args) =>
            {
                action();
                args.Handled = true;
            };
            RootGrid.KeyboardAccelerators.Add(accelerator);
        }
    }
}
