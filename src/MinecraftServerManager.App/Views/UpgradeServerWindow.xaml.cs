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
        ModalWindowHost.AttachDialog(this, "升級伺服器核心", 540, 440, Bindings.StopTracking, ViewModel);
        ModalWindowHost.RunOnLoadedOnce(this, ViewModel.InitializeAsync, Logger, "載入核心升級版本清單");
    }

    public UpgradeServerViewModel ViewModel { get; }
}
