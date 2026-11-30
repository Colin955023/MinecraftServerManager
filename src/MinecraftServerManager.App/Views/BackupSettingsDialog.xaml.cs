using Microsoft.UI.Xaml.Controls;
using MinecraftServerManager.App.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.App.Views;

/// <summary>伺服器備份設定對話方塊</summary>
public sealed partial class BackupSettingsDialog : ContentDialog, IBindingTrackingDialog
{
    public BackupSettingsDialog(BackupSettingsViewModel viewModel)
    {
        ArgumentNullException.ThrowIfNull(viewModel);
        ViewModel = viewModel;
        InitializeComponent();
    }

    public void StopBindingTracking() => Bindings.StopTracking();

    public BackupSettingsViewModel ViewModel { get; }

    private async void OnPrimaryButtonClicked(ContentDialog sender, ContentDialogButtonClickEventArgs args)
    {
        ContentDialogButtonClickDeferral deferral = args.GetDeferral();
        try
        {
            args.Cancel = !await ViewModel.SaveAsync();
        }
        finally
        {
            deferral.Complete();
        }
    }
}
