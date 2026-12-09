using Microsoft.UI.Xaml.Controls;
using MinecraftServerManager.App.Services;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.App.Views;

/// <summary>伺服器記憶體設定對話方塊</summary>
public sealed partial class ServerMemoryDialog : ContentDialog, IBindingTrackingDialog
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(ServerMemoryDialog));

    public ServerMemoryDialog(ServerMemoryViewModel viewModel)
    {
        ArgumentNullException.ThrowIfNull(viewModel);
        ViewModel = viewModel;
        InitializeComponent();
    }

    public void StopBindingTracking() => Bindings.StopTracking();

    public ServerMemoryViewModel ViewModel { get; }

    /// <summary>儲存完成才關閉；失敗時保留對話框並顯示資訊列</summary>
    private async void OnPrimaryButtonClicked(ContentDialog sender, ContentDialogButtonClickEventArgs args) =>
        await ModalWindowHost.SaveOnPrimaryClickAsync(args, ViewModel.SaveAsync, Logger, "儲存伺服器記憶體設定");
}
