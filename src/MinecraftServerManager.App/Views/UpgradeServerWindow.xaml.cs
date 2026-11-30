using Microsoft.UI.Xaml;
using MinecraftServerManager.App.Services;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.App.Views;

/// <summary>同載入器核心一鍵升級視窗</summary>
public sealed partial class UpgradeServerWindow : Window
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(UpgradeServerWindow));

    public UpgradeServerWindow(UpgradeServerViewModel viewModel)
    {
        ArgumentNullException.ThrowIfNull(viewModel);
        ViewModel = viewModel;
        InitializeComponent();
        // 升級中不可由 Escape 或關閉鈕中斷；關閉鈕改為要求取消升級
        ModalWindowHost.AttachDialog(this, "升級伺服器核心", 540, 440, Bindings.StopTracking, ViewModel, closeOnEscape: false);
        ModalWindowHost.RunOnLoadedOnce(this, ViewModel.InitializeAsync, Logger, "載入核心升級版本清單");

        var appWindow = AppWindow;
        appWindow.Closing += OnWindowClosing;
        Closed += (_, _) => appWindow.Closing -= OnWindowClosing;
    }

    public UpgradeServerViewModel ViewModel { get; }

    private void OnWindowClosing(Microsoft.UI.Windowing.AppWindow sender, Microsoft.UI.Windowing.AppWindowClosingEventArgs args)
    {
        if (!ViewModel.IsUpgrading)
        {
            return;
        }

        args.Cancel = true;
        ViewModel.Cancel();
    }
}
