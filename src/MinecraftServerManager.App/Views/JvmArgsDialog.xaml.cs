using Microsoft.UI.Xaml.Controls;
using MinecraftServerManager.App.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.App.Views;

/// <summary>JVM 啟動參數設定對話方塊</summary>
public sealed partial class JvmArgsDialog : ContentDialog, IBindingTrackingDialog
{
    public JvmArgsDialog(JvmArgsViewModel viewModel)
    {
        ArgumentNullException.ThrowIfNull(viewModel);
        ViewModel = viewModel;
        InitializeComponent();
    }

    public void StopBindingTracking() => Bindings.StopTracking();

    public JvmArgsViewModel ViewModel { get; }
}
