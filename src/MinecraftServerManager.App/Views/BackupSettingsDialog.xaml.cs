using Microsoft.UI.Xaml.Controls;
using MinecraftServerManager.App.Services;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.App.Views;

/// <summary>伺服器備份設定對話方塊</summary>
public sealed partial class BackupSettingsDialog : ContentDialog, IBindingTrackingDialog
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(BackupSettingsDialog));

    public BackupSettingsDialog(BackupSettingsViewModel viewModel)
    {
        ArgumentNullException.ThrowIfNull(viewModel);
        ViewModel = viewModel;
        InitializeComponent();
    }

    public void StopBindingTracking() => Bindings.StopTracking();

    public BackupSettingsViewModel ViewModel { get; }

    private async void OnPrimaryButtonClicked(ContentDialog sender, ContentDialogButtonClickEventArgs args) =>
        await ModalWindowHost.SaveOnPrimaryClickAsync(args, ViewModel.SaveAsync, Logger, "儲存備份設定");
}
